//! Controller-side validation. Only the authenticated local agent can produce a frame.
use crate::{
    backend::{BackendKind, Id, SessionKey},
    frames::{Frame, fresh},
    session_agent::{Failure, Reply, Request, Target, TargetInfo},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    ImageFormat, RgbImage,
    io::{Limits, Reader as ImageReader},
};
use serde_json::{Value, json};
use std::{
    io::Cursor,
    time::{SystemTime, UNIX_EPOCH},
};

fn valid_pin(pin: &SessionKey) -> Result<()> {
    ensure!(
        pin.backend == BackendKind::Native
            && matches!(pin.session_id, Id::Number(id) if (1..u64::from(u32::MAX)).contains(&id))
            && matches!(&pin.session_generation, Id::Token(g) if g.len() == 32 && g.bytes().all(|b| b.is_ascii_hexdigit())),
        "expected an explicit native session and agent generation"
    );
    Ok(())
}

fn check_name(name: &str) -> Result<()> {
    crate::local_paths::validate_exe_name(name)?;
    ensure!(
        (5..=260).contains(&name.len())
            && name.trim() == name
            && !name.contains(['*', '?', '"', '<', '>', '|'])
            && !name.chars().any(char::is_control)
            && name
                .rsplit_once('.')
                .is_some_and(|(stem, _)| !stem.trim_matches([' ', '.']).is_empty()),
        "expected a process_exe basename"
    );
    Ok(())
}

pub(super) fn address(args: &Value) -> Result<(SessionKey, &str)> {
    let pin: SessionKey = serde_json::from_value(args["session"].clone())?;
    valid_pin(&pin)?;
    ensure!(
        args.get("backend").is_none_or(|v| v == "native")
            && args
                .get("transport")
                .is_none_or(|v| v == "d3d11" || v == "auto")
            && [
                "channel",
                "channel_id",
                "target",
                "pid",
                "hwnd",
                "window_ref",
                "control_token"
            ]
            .iter()
            .all(|k| args.get(*k).is_none()),
        "conflicting native target"
    );
    let exe = args["process_exe"]
        .as_str()
        .context("process_exe required")?;
    check_name(exe)?;
    Ok((pin, exe))
}

fn inventory(reply: Reply) -> Result<Vec<TargetInfo>> {
    let Reply::Targets(rows) = reply else {
        anyhow::bail!("expected window inventory")
    };
    // The ticket layer checks the entire list (including handle uniqueness)
    // before accepting the receipt. Never deduplicate or filter a malformed row.
    for row in &rows {
        check_name(&row.process_exe)?;
    }
    Ok(rows)
}

pub(super) fn select(rows: &[TargetInfo], exe: &str) -> Result<Target> {
    let mut matches = rows
        .iter()
        .filter(|row| row.process_exe.eq_ignore_ascii_case(exe));
    let target = &matches.next().context("native window not found")?.target;
    ensure!(matches.next().is_none(), "ambiguous native window");
    dimensions(target.size)?;
    Ok(target.clone())
}

fn dimensions([w, h]: [u32; 2]) -> Result<()> {
    ensure!(
        (1..=8192).contains(&w) && (1..=8192).contains(&h) && w * h <= 10_000_000,
        "native capture exceeds pixel budget"
    );
    Ok(())
}

pub(super) fn pixels(size: [u32; 2], encoded: &str) -> Result<RgbImage> {
    dimensions(size)?;
    ensure!(
        encoded.len() <= 16 * 1024 * 1024 - 4096,
        "oversized native PNG"
    );
    let bytes = STANDARD.decode(encoded)?;
    // The child encodes only 8-bit RGB. Check IHDR before allocating output.
    ensure!(
        bytes.len() >= 33
            && &bytes[12..16] == b"IHDR"
            && bytes[16..20] == size[0].to_be_bytes()
            && bytes[20..24] == size[1].to_be_bytes()
            && bytes[24..26] == [8, 2],
        "unexpected native PNG layout"
    );
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(size[0]);
    limits.max_image_height = Some(size[1]);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let rgb = reader.decode()?.into_rgb8();
    ensure!(rgb.dimensions() == size.into(), "native frame resized");
    Ok(rgb)
}

pub(super) fn decode(
    target: &Target,
    reply: Reply,
    begin: u64,
    now: u64,
) -> Result<(u64, RgbImage)> {
    let Reply::Frame {
        target: found,
        sequence,
        png_base64,
    } = reply
    else {
        anyhow::bail!("ordinary native frame required")
    };
    ensure!(
        found == *target
            && sequence > begin
            && now
                .checked_sub(sequence)
                .is_some_and(|age| age < 50_000_000),
        "stale native frame or changed target"
    );
    Ok((sequence, pixels(target.size, &png_base64)?))
}

// WGC and both processes share the same machine's QPC (100 ns units).
#[cfg(windows)]
fn qpc() -> Result<u64> {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let (mut ticks, mut hz) = (0, 0);
    unsafe {
        QueryPerformanceFrequency(&mut hz)?;
        QueryPerformanceCounter(&mut ticks)?;
    }
    ensure!(ticks > 0 && hz > 0, "invalid capture clock");
    Ok(u64::try_from(
        i128::from(ticks) * 10_000_000 / i128::from(hz),
    )?)
}

pub(super) fn read_checked(
    pin: &SessionKey,
    exe: &str,
    target: &Target,
    mut send: impl FnMut(&SessionKey, Request) -> Result<Reply, Failure>,
    mut clock: impl FnMut() -> Result<u64>,
) -> Result<Frame> {
    let begin = clock()?;
    let reply = send(
        pin,
        Request::Frame {
            target: target.clone(),
        },
    )?;
    let (sequence, pixels) = decode(target, reply, begin, clock()?)?;
    let after = inventory(send(pin, Request::TargetList)?)?;
    ensure!(
        select(&after, exe)? == *target,
        "native target changed during capture"
    );
    let age = clock()?
        .checked_sub(sequence)
        .context("invalid native timestamp")?;
    ensure!(age < 50_000_000, "stale native frame");
    let captured = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .checked_sub(u128::from(age.div_ceil(10_000)))
        .context("invalid capture time")?;
    let meta = json!({"session":pin,"target":target,"process_exe":exe,"access":"observe","forInput":false,
        "transport":"d3d11","width":target.size[0],"height":target.size[1],"sourceSeq":sequence,"capturedAtMs":captured});
    fresh(&meta)?;
    Ok(Frame { meta, pixels })
}

#[cfg(windows)]
pub(crate) fn targets(pin: &SessionKey) -> Result<Vec<TargetInfo>> {
    valid_pin(pin)?;
    inventory(crate::native_session::agent_request(
        pin,
        Request::TargetList,
    )?)
}

#[cfg(windows)]
pub(crate) fn frame(pin: &SessionKey, process_exe: &str) -> Result<Frame> {
    check_name(process_exe)?;
    let target = select(&super::targets(pin)?, process_exe)?;
    next(pin, process_exe, &target)
}

#[cfg(windows)]
pub(super) fn next(pin: &SessionKey, exe: &str, target: &Target) -> Result<Frame> {
    read_checked(pin, exe, target, crate::native_session::agent_request, qpc)
}

//! Pinned native child frames and legacy Yomori v1/v2 frame sources.
#[cfg(windows)]
use crate::yomori::Backend;
use crate::yomori::Local;
mod contract;
pub(crate) mod native;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
pub(crate) use contract::{Frame, Target, fresh};
use image::RgbImage;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default, PartialEq, Eq, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    #[default]
    Auto,
    D3d11,
    Png,
}

fn effective_transport(requested: Transport, strict: bool) -> Result<Transport> {
    if !strict {
        return Ok(requested);
    }
    ensure!(requested != Transport::Png, "D3D11 required by host");
    Ok(Transport::D3d11)
}

enum SourceMode<'a> {
    PngV1,
    ScreenshotV2 {
        prefer_window: bool,
        exclude_cursor: bool,
    },
    #[cfg(windows)]
    D3d11(Stream<'a>),
    #[cfg(not(windows))]
    _Phantom(std::marker::PhantomData<&'a ()>),
}

pub struct Source<'a> {
    api: &'a Local,
    target: &'a Target,
    live: bool,
    #[cfg(windows)]
    fallback_screenshot_v2: bool,
    #[cfg(windows)]
    exclude_cursor_screenshot: bool,
    area: [u32; 4],
    previous: Option<Value>,
    mode: SourceMode<'a>,
}

#[cfg(any(windows, test))]
fn should_fallback_to_screenshot_v2(
    live: bool,
    fallback_screenshot_v2: bool,
    v2_open: bool,
) -> bool {
    !live && fallback_screenshot_v2 && v2_open
}

// Only a confirmed retirement can create this one-use capability.
#[cfg(windows)]
pub(crate) struct Retired<'s, 'a> {
    stream: &'s mut Stream<'a>,
    old: Value,
    target: &'a Target,
    live: bool,
}

#[cfg(windows)]
impl Retired<'_, '_> {
    pub(crate) fn binding(&self) -> (&Local, &Target) {
        (self.stream.api, self.target)
    }

    pub(crate) fn reopen(self, window_ref: Option<String>) -> Result<()> {
        let api = self.stream.api;
        let req = open_request(
            self.target,
            self.live,
            window_ref.as_deref(),
            self.stream.exclude_cursor,
        );
        let next = api.call("yomori_frames", req)?;
        self.stream.open = Some(accept_reopen(&self.old, next, |id| close_stream(api, id))?);
        Ok(())
    }
}

impl Source<'_> {
    pub fn transport_name(&self) -> &'static str {
        match &self.mode {
            SourceMode::PngV1 => "png_v1",
            SourceMode::ScreenshotV2 { .. } => "screenshot_v2",
            #[cfg(windows)]
            SourceMode::D3d11(_) => "d3d11",
            #[cfg(not(windows))]
            SourceMode::_Phantom(_) => unreachable!(),
        }
    }
}

#[cfg(windows)]
impl<'a> Source<'a> {
    pub(crate) fn retire_after_input(&mut self) -> Result<Option<Retired<'_, 'a>>> {
        if let SourceMode::D3d11(stream) = &mut self.mode
            && stream.v2_open
        {
            self.previous = None;
            let old = stream.retire()?;
            return Ok(Some(Retired {
                stream,
                old,
                target: self.target,
                live: self.live,
            }));
        }
        Ok(None)
    }
}

impl Source<'_> {
    pub fn set_area(&mut self, area: [u32; 4]) -> Result<()> {
        let [x, y, w, h] = area;
        ensure!(
            w > 0
                && h > 0
                && x.saturating_add(w) <= self.target.size[0]
                && y.saturating_add(h) <= self.target.size[1],
            "invalid capture area"
        );
        if self.area == area {
            return Ok(());
        }
        #[cfg(windows)]
        if let SourceMode::D3d11(stream) = &mut self.mode {
            stream.set_area(area)?;
        }
        self.area = area;
        Ok(())
    }

    pub fn next(&mut self) -> Result<Frame> {
        self.next_with_lease(None, None)
    }

    pub fn next_with_lease(&mut self, lease: Option<&str>, after: Option<u64>) -> Result<Frame> {
        crate::exploration_evidence::check()?;
        let frame = self.read_frame(lease, after)?;
        if crate::exploration_evidence::active() {
            ensure!(
                self.transport_name() == "d3d11",
                "exploration requires D3D11"
            );
            crate::exploration_evidence::frame(&frame.meta, &frame.pixels, self.area)?;
        }
        Ok(frame)
    }
    fn read_frame(&mut self, lease: Option<&str>, after: Option<u64>) -> Result<Frame> {
        ensure!(
            after.is_none() || lease.is_some(),
            "input fence requires lease"
        );
        ensure!(self.live || lease.is_none(), "lease on observe stream");
        let t = self.target;
        match &mut self.mode {
            SourceMode::PngV1 => {
                let exe = t
                    .process_exe
                    .as_deref()
                    .context("process_exe required for legacy window screenshot")?;
                let luid = t
                    .adapter_luid
                    .as_deref()
                    .context("adapter_luid required for legacy window screenshot")?;
                let access = if self.live { "control" } else { "observe" };
                let mut args = json!({
                    "channel_id": t.channel_id,
                    "process_exe": exe,
                    "adapter_luid": luid,
                    "access": access
                });
                if let Some(key) = lease {
                    args["lease_id"] = json!(key);
                }
                if let Some(seq) = after {
                    args["after_input_sequence"] = json!(seq);
                }
                let r = self.api.capture(args)?;
                let m = &r["structuredContent"];
                ensure!(
                    m["access"] == access
                        && m["forInput"] == self.live
                        && m["width"] == t.size[0]
                        && m["height"] == t.size[1],
                    "invalid window frame"
                );
                let png =
                    STANDARD.decode(r["content"][0]["data"].as_str().context("missing image")?)?;
                let decoder = image::io::Reader::with_format(
                    std::io::Cursor::new(&png),
                    image::ImageFormat::Png,
                );
                ensure!(
                    decoder.into_dimensions()? == t.size.into(),
                    "image dimensions changed"
                );
                let [x, y, w, h] = self.area;
                let pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?
                    .crop_imm(x, y, w, h)
                    .into_rgb8();
                self.validate_v1_meta(m)?;
                Ok(Frame {
                    meta: m.clone(),
                    pixels,
                })
            }
            SourceMode::ScreenshotV2 {
                prefer_window,
                exclude_cursor,
            } => {
                let mut attempt = 0u8;
                loop {
                    let (mut meta, pixels) =
                        capture_v2_once(self.api, t, self.area, prefer_window, *exclude_cursor)?;
                    fresh(&meta)?;
                    ensure!(
                        meta["channelId"] == t.channel_id,
                        "screenshot channel mismatch"
                    );
                    if let Some(prev) = &self.previous {
                        let prev_seq = prev["frameSeq"].as_u64().unwrap_or(0);
                        let next_seq = meta["frameSeq"].as_u64().unwrap_or(0);
                        let prev_ts = prev["capturedAtMs"].as_u64().unwrap_or(0);
                        let next_ts = meta["capturedAtMs"].as_u64().unwrap_or(0);
                        let advanced =
                            next_seq > prev_seq || (next_seq == prev_seq && next_ts > prev_ts);
                        if !advanced {
                            if attempt < 3 {
                                attempt += 1;
                                std::thread::sleep(std::time::Duration::from_millis(25));
                                continue;
                            }
                            bail!("window changed or reused frame");
                        }
                    }
                    meta["clientOrigin"] = json!(t.client_origin);
                    self.previous = Some(meta.clone());
                    return Ok(Frame { meta, pixels });
                }
            }
            #[cfg(windows)]
            SourceMode::D3d11(stream) => {
                ensure!(stream.open.is_some(), "inactive frame stream");
                let (meta, pixels) = match stream.read(after) {
                    Ok(pair) => pair,
                    Err(_err)
                        if should_fallback_to_screenshot_v2(
                            self.live,
                            self.fallback_screenshot_v2,
                            stream.v2_open,
                        ) =>
                    {
                        let _ = stream.close();
                        // Reset previous sequence baseline when transitioning from D3D11
                        // QPC sourceSeq to screenshot_v2 so mid-stream fallback on static
                        // read-only screens does not trip monotonic sequence comparison.
                        self.previous = None;
                        self.mode = SourceMode::ScreenshotV2 {
                            prefer_window: t.process_exe.is_some(),
                            exclude_cursor: self.exclude_cursor_screenshot,
                        };
                        return self.next_with_lease(lease, after);
                    }
                    Err(err) => return Err(err),
                };
                if stream.v2_open {
                    fresh(&meta)?;
                    ensure!(meta["channelId"] == t.channel_id, "invalid frame identity");
                    if let Some(p) = &self.previous {
                        let prev_seq = p["sourceSeq"]
                            .as_u64()
                            .or_else(|| p["frameSeq"].as_u64())
                            .unwrap_or(0);
                        let next_seq = meta["sourceSeq"]
                            .as_u64()
                            .or_else(|| meta["frameSeq"].as_u64())
                            .unwrap_or(0);
                        ensure!(next_seq > prev_seq, "window changed or reused frame");
                    }
                    self.previous = Some(meta.clone());
                } else {
                    self.validate_v1_meta(&meta)?;
                }
                Ok(Frame { meta, pixels })
            }
            #[cfg(not(windows))]
            SourceMode::_Phantom(_) => unreachable!(),
        }
    }

    fn validate_v1_meta(&mut self, meta: &Value) -> Result<()> {
        fresh(meta)?;
        ensure!(
            meta["channelId"] == self.target.channel_id
                && meta["frameSeq"].as_u64().is_some_and(|s| s > 0)
                && ["windowBinding", "sessionGeneration"]
                    .iter()
                    .all(|k| meta[*k].as_str().is_some_and(|s| !s.is_empty())),
            "invalid frame identity"
        );
        if let Some(p) = &self.previous {
            ensure!(
                p["sessionGeneration"] == meta["sessionGeneration"]
                    && p["windowBinding"] == meta["windowBinding"]
                    && p["frameSeq"].as_u64() < meta["frameSeq"].as_u64(),
                "window changed or reused frame"
            );
        }
        self.previous = Some(meta.clone());
        Ok(())
    }
}

fn capture_v2_once(
    api: &Local,
    t: &Target,
    area: [u32; 4],
    prefer_window: &mut bool,
    exclude_cursor: bool,
) -> Result<(Value, RgbImage)> {
    let [ax, ay, aw, ah] = area;
    if *prefer_window && let Some(exe) = t.process_exe.as_deref() {
        let mut req = json!({
            "channel": t.channel_id,
            "process_exe": exe
        });
        if exclude_cursor {
            req["exclude_cursor"] = json!(true);
        }
        match api.screenshot(req) {
            Ok((meta, b64)) => {
                let png = STANDARD.decode(b64)?;
                let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?;
                if img.width() == t.size[0] && img.height() == t.size[1] {
                    let pixels = if area == [0, 0, t.size[0], t.size[1]] {
                        img.into_rgb8()
                    } else {
                        img.crop_imm(ax, ay, aw, ah).into_rgb8()
                    };
                    return Ok((meta, pixels));
                }
                *prefer_window = false;
            }
            Err(_) => {
                *prefer_window = false;
            }
        }
    }
    let crop = [
        t.client_origin[0].saturating_add(ax),
        t.client_origin[1].saturating_add(ay),
        aw,
        ah,
    ];
    let mut req = json!({
        "channel": t.channel_id,
        "xywh": crop
    });
    if exclude_cursor {
        req["exclude_cursor"] = json!(true);
    }
    let (meta, b64) = api.screenshot(req)?;
    let png = STANDARD.decode(b64)?;
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?;
    ensure!(
        img.width() == aw && img.height() == ah,
        "screenshot dimensions changed ({}x{} != {}x{})",
        img.width(),
        img.height(),
        aw,
        ah
    );
    Ok((meta, img.into_rgb8()))
}

pub fn with_source(
    api: &Local,
    t: &Target,
    live: bool,
    area: [u32; 4],
    work: impl FnOnce(&mut Source) -> Result<Value>,
) -> Result<Value> {
    with_source_opts(api, t, live, area, false, work)
}

pub fn with_source_opts(
    api: &Local,
    t: &Target,
    live: bool,
    area: [u32; 4],
    exclude_cursor: bool,
    work: impl FnOnce(&mut Source) -> Result<Value>,
) -> Result<Value> {
    let [x, y, w, h] = area;
    ensure!(
        w > 0 && h > 0 && x.saturating_add(w) <= t.size[0] && y.saturating_add(h) <= t.size[1],
        "invalid capture area"
    );
    let proto = api.protocol()?;
    let exclude_cursor_screenshot = exclude_cursor && proto.screenshot_exclude_cursor;
    #[cfg(windows)]
    let exclude_cursor_frames = exclude_cursor && proto.frames_exclude_cursor;
    let strict = crate::exploration_evidence::active()
        || std::env::var("SML_REQUIRE_D3D11").as_deref() == Ok("1");
    let transport = effective_transport(t.transport, strict)?;
    let mode = match transport {
        Transport::Auto => {
            #[cfg(windows)]
            {
                if proto.frames_open_v2 && proto.frames {
                    match Stream::open(api, t, live, area, true, exclude_cursor_frames) {
                        Ok(stream) => SourceMode::D3d11(stream),
                        Err(err)
                            if !live && proto.screenshot_v2 && !err.is::<GpuStartupFailure>() =>
                        {
                            SourceMode::ScreenshotV2 {
                                prefer_window: t.process_exe.is_some(),
                                exclude_cursor: exclude_cursor_screenshot,
                            }
                        }
                        Err(err) => return Err(err),
                    }
                } else if proto.screenshot_v2 {
                    SourceMode::ScreenshotV2 {
                        prefer_window: t.process_exe.is_some(),
                        exclude_cursor: exclude_cursor_screenshot,
                    }
                } else if proto.window_frames_open_v1
                    && proto.frames
                    && t.adapter_luid.is_some()
                    && t.process_exe.is_some()
                {
                    SourceMode::D3d11(Stream::open(api, t, live, area, false, false)?)
                } else if proto.window_screenshot_v1 {
                    SourceMode::PngV1
                } else {
                    bail!("no supported Yomori capture tool available");
                }
            }
            #[cfg(not(windows))]
            {
                if proto.screenshot_v2 {
                    SourceMode::ScreenshotV2 {
                        prefer_window: t.process_exe.is_some(),
                        exclude_cursor: exclude_cursor_screenshot,
                    }
                } else if proto.window_screenshot_v1 {
                    SourceMode::PngV1
                } else {
                    bail!("no supported Yomori capture tool available");
                }
            }
        }
        Transport::Png => {
            if proto.window_screenshot_v1 {
                SourceMode::PngV1
            } else if proto.screenshot_v2 {
                SourceMode::ScreenshotV2 {
                    prefer_window: t.process_exe.is_some(),
                    exclude_cursor: exclude_cursor_screenshot,
                }
            } else {
                bail!("Yomori screenshot tool unavailable");
            }
        }
        Transport::D3d11 => {
            #[cfg(windows)]
            {
                if proto.window_frames_open_v1 && proto.frames && t.adapter_luid.is_some() {
                    SourceMode::D3d11(Stream::open(api, t, live, area, false, false)?)
                } else if proto.frames_open_v2 && proto.frames {
                    SourceMode::D3d11(Stream::open(
                        api,
                        t,
                        live,
                        area,
                        true,
                        exclude_cursor_frames,
                    )?)
                } else {
                    bail!("Yomori D3D11 frame stream unavailable");
                }
            }
            #[cfg(not(windows))]
            {
                bail!("D3D11 requires Windows");
            }
        }
    };
    let mut source = Source {
        api,
        target: t,
        live,
        #[cfg(windows)]
        fallback_screenshot_v2: !live
            && matches!(transport, Transport::Auto)
            && proto.screenshot_v2,
        #[cfg(windows)]
        exclude_cursor_screenshot,
        area,
        previous: None,
        mode,
    };
    let result = work(&mut source);
    #[cfg(windows)]
    if let SourceMode::D3d11(stream) = &mut source.mode
        && let Err(close) = stream.close()
    {
        if let Err(work) = result {
            bail!("{work}; frame stream close unconfirmed: {close}");
        }
        return Err(close.context("frame stream close unconfirmed"));
    }
    result
}

#[cfg(any(windows, test))]
pub fn check_frame<'a>(
    open: &Value,
    f: &'a Value,
    last: u64,
    pinned: Option<&str>,
) -> Result<&'a str> {
    ensure!(
        [
            "channelId",
            "sessionGeneration",
            "stream",
            "adapterLuid",
            "width",
            "height",
            "format"
        ]
        .iter()
        .all(|k| open[*k] == f[*k])
            && f["slotGeneration"] == open["stream"]
            && f["sourceSeq"].as_u64().is_some_and(|n| n > last)
            && f["acquireKey"] == 1
            && f["releaseKey"] == 0,
        "changed GPU slot or stale source"
    );
    let name = f["resource"].as_str().context("missing resource")?;
    ensure!(
        name.strip_prefix(r"Local\YomoriRead_")
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            && pinned.is_none_or(|s| s == name),
        "unexpected GPU resource"
    );
    Ok(name)
}
#[cfg(any(windows, test))]
pub fn check_ack(frame: &Value, ack: &Value) -> Result<()> {
    ensure!(
        [
            "stream",
            "channelId",
            "sessionGeneration",
            "sourceSeq",
            "capturedAtMs"
        ]
        .iter()
        .all(|k| ack[*k] == frame[*k]),
        "unconfirmed frame delivery"
    );
    Ok(())
}

#[cfg(any(windows, test))]
fn check_close(open: &Value, ack: &Value) -> Result<()> {
    ensure!(
        open["stream"]
            .as_str()
            .is_some_and(|id| !id.trim().is_empty())
            && ack["stream"] == open["stream"]
            && ack["closed"] == true,
        "unconfirmed close"
    );
    Ok(())
}

#[cfg(any(windows, test))]
fn retire_stream(
    active: &mut Option<Value>,
    close: impl FnOnce(&str) -> Result<Value>,
) -> Result<Value> {
    // Never read or close this descriptor again, even if the RPC outcome is unknown.
    let old = active.take().context("inactive frame stream")?;
    let id = old["stream"]
        .as_str()
        .filter(|id| !id.trim().is_empty())
        .context("no stream id")?;
    let ack = close(id)?;
    check_close(&old, &ack)?;
    Ok(old)
}

#[cfg(any(windows, test))]
fn check_reopen(old: &Value, next: &Value) -> Result<()> {
    // The initial open already verified these fields against the immutable target.
    ensure!(
        next["stream"]
            .as_str()
            .is_some_and(|id| !id.trim().is_empty())
            && [
                "channelId",
                "sessionGeneration",
                "width",
                "height",
                "adapterLuid",
                "format",
                "forInput"
            ]
            .iter()
            .all(|key| !old[*key].is_null() && next[*key] == old[*key]),
        "window stream identity mismatch after input"
    );
    Ok(())
}

#[cfg(any(windows, test))]
fn accept_reopen(
    old: &Value,
    next: Value,
    close: impl FnOnce(&str) -> Result<Value>,
) -> Result<Value> {
    if let Err(error) = check_reopen(old, &next) {
        let mut rejected = Some(next);
        if let Err(cleanup) = retire_stream(&mut rejected, close) {
            bail!("{error}; rejected stream close unconfirmed: {cleanup}");
        }
        return Err(error);
    }
    Ok(next)
}

#[cfg(windows)]
fn close_stream(api: &Local, id: &str) -> Result<Value> {
    api.call("yomori_frames", json!({"action":"close","stream":id}))
}

#[cfg(windows)]
fn open_request(t: &Target, live: bool, window_ref: Option<&str>, exclude_cursor: bool) -> Value {
    let mut req = json!({
        "action": "open",
        "channel_id": t.channel_id,
        "scope": if t.process_exe.is_some() { "window" } else { "channel" },
        "format": "d3d11",
        "access": if live { "control" } else { "observe" }
    });
    if let Some(exe) = t.process_exe.as_deref() {
        req["process_exe"] = json!(exe);
    }
    if let Some(luid) = t.adapter_luid.as_deref() {
        req["adapter_luid"] = json!(luid);
    }
    if let Some(wref) = window_ref {
        req["window_ref"] = json!(wref);
    }
    if exclude_cursor {
        req["exclude_cursor"] = json!(true);
    }
    req
}

// A refused GPU opening must not silently become a screenshot, even for auto clients.
#[cfg(any(windows, test))]
#[derive(Debug)]
struct GpuStartupFailure(String);

#[cfg(any(windows, test))]
impl std::fmt::Display for GpuStartupFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(any(windows, test))]
fn initial_open(
    live: bool,
    mut open: impl FnMut() -> Result<Value>,
    mut before_retry: impl FnMut(u64) -> Result<()>,
) -> Result<Value> {
    use crate::yomori::GpuSourceNotReady;
    let mut error = match open() {
        Err(e) if !live && e.is::<GpuSourceNotReady>() => e,
        other => return other,
    };
    for ms in [200, 400, 800] {
        match before_retry(ms).and_then(|()| open()) {
            Ok(reply) => return Ok(reply),
            Err(e) if e.is::<GpuSourceNotReady>() => error = e,
            Err(e) => {
                let detail = GpuStartupFailure(format!("D3D11_OPEN_INTERRUPTED: {e}"));
                return Err(e.context(detail));
            }
        }
    }
    let detail = GpuStartupFailure(format!(
        "D3D11_SOURCE_NOT_READY: {error}。通道连接不代表显存已就绪。请核对直连模式并让副会话预览可见，出现画面后再用 game_view 验证；不要重复派发任务。"
    ));
    Err(error.context(detail))
}

#[cfg(windows)]
fn wait_for_gpu_retry(api: &Local, target: &Target, ms: u64) -> Result<()> {
    let stop = crate::local_paths::home()?.join("STOP");
    let mut remaining = ms;
    while remaining > 0 {
        ensure!(!stop.try_exists()?, "STOP");
        let slice = remaining.min(100);
        std::thread::sleep(std::time::Duration::from_millis(slice));
        remaining -= slice;
    }
    ensure!(!stop.try_exists()?, "STOP");
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    check_gpu_channel(&status, &target.channel_id)?;
    ensure!(!stop.try_exists()?, "STOP");
    Ok(())
}

pub(crate) fn check_gpu_channel(status: &Value, id: &str) -> Result<()> {
    let rows = status["channels"].as_array().context("missing channels")?;
    let mut rows = rows.iter().filter(|row| row["id"] == id);
    let row = rows.next().context("missing channel")?;
    ensure!(
        rows.next().is_none()
            && row["state"] == "Connected"
            && row["agentOnline"] == true
            && row["mcpReady"] == true
            && row["clientMode"] == "direct_gpu",
        "target not ready"
    );
    Ok(())
}

#[cfg(windows)]
struct Stream<'a> {
    api: &'a Local,
    open: Option<Value>,
    reader: Option<crate::gpu::Reader>,
    last: u64,
    pinned: Option<String>,
    v2_open: bool,
    exclude_cursor: bool,
}
#[cfg(windows)]
impl<'a> Stream<'a> {
    fn open(
        api: &'a Local,
        t: &Target,
        live: bool,
        area: [u32; 4],
        v2_open: bool,
        exclude_cursor: bool,
    ) -> Result<Self> {
        let open = if v2_open {
            let req = open_request(t, live, t.window_ref.as_deref(), exclude_cursor);
            initial_open(
                live,
                || api.call("yomori_frames", req.clone()),
                |ms| wait_for_gpu_retry(api, t, ms),
            )?
        } else {
            let exe = t
                .process_exe
                .as_deref()
                .context("process_exe required for legacy D3D11 window stream")?;
            let luid = t
                .adapter_luid
                .as_deref()
                .context("adapter_luid required for legacy D3D11 window stream")?;
            api.call(
                "yomori_window_frames_open",
                json!({
                    "channel_id": t.channel_id,
                    "process_exe": exe,
                    "adapter_luid": luid,
                    "format": "d3d11",
                    "access": if live { "control" } else { "observe" }
                }),
            )?
        };
        ensure!(
            open["stream"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty()),
            "no stream id"
        );
        struct CloseOnDrop<'a> {
            api: &'a Local,
            stream: Option<String>,
        }
        impl Drop for CloseOnDrop<'_> {
            fn drop(&mut self) {
                if let Some(stream) = self.stream.take() {
                    let _ = self
                        .api
                        .call("yomori_frames", json!({"action":"close","stream":stream}));
                }
            }
        }
        let mut close_guard = CloseOnDrop {
            api,
            stream: open["stream"].as_str().map(str::to_owned),
        };
        let luid_str = open["adapterLuid"]
            .as_str()
            .or(t.adapter_luid.as_deref())
            .context("missing GPU adapterLuid from stream open")?;
        let luid: i64 = luid_str.parse().context("invalid adapterLuid")?;
        let width = u32::try_from(open["width"].as_u64().context("missing stream width")?)
            .context("stream width out of range")?;
        let height = u32::try_from(open["height"].as_u64().context("missing stream height")?)
            .context("stream height out of range")?;
        ensure!(
            open["channelId"] == t.channel_id
                && open["sessionGeneration"]
                    .as_str()
                    .is_some_and(|g| !g.is_empty())
                && open["format"] == "d3d11"
                && open["forInput"] == live
                && width == t.size[0]
                && height == t.size[1]
                && t.adapter_luid
                    .as_deref()
                    .is_none_or(|a| open["adapterLuid"] == a),
            "window stream identity mismatch"
        );
        if !v2_open {
            ensure!(open["scope"] == "window", "window stream identity mismatch");
        }
        let reader = crate::gpu::Reader::new(luid, [width, height], area)?;
        close_guard.stream = None;
        Ok(Self {
            api,
            open: Some(open),
            reader: Some(reader),
            last: 0,
            pinned: None,
            v2_open,
            exclude_cursor,
        })
    }
    fn retire(&mut self) -> Result<Value> {
        if let Some(reader) = self.reader.as_mut() {
            reader.reset_source();
        }
        self.last = 0;
        self.pinned = None;
        let api = self.api;
        retire_stream(&mut self.open, |id| close_stream(api, id))
    }

    fn set_area(&mut self, area: [u32; 4]) -> Result<()> {
        ensure!(self.open.is_some(), "inactive frame stream");
        self.reader
            .as_mut()
            .context("closed reader")?
            .set_area(area)
    }
    fn read(&mut self, after: Option<u64>) -> Result<(Value, RgbImage)> {
        let open = self.open.as_ref().context("inactive frame stream")?;
        let mut args = json!({"action":"acquire","stream":open["stream"],"after_seq":self.last,"timeout_ms":2000});
        if let Some(seq) = after {
            args["after_input_sequence"] = json!(seq);
        }
        let stream = &open["stream"];
        let f = self.api.call("yomori_frames", args)?;
        let name = check_frame(open, &f, self.last, self.pinned.as_deref())?;
        fresh(&f)?;
        let pixels = self.reader.as_mut().context("closed reader")?.read(name)?;
        let ack = self.api.call(
            "yomori_frames",
            json!({"action":"release","stream":stream,"source_seq":f["sourceSeq"]}),
        )?;
        check_ack(&f, &ack)?;
        self.last = f["sourceSeq"].as_u64().context("invalid sequence")?;
        self.pinned = Some(name.to_owned());
        Ok((ack, pixels))
    }
    fn close(&mut self) -> Result<()> {
        self.reader.take();
        if self.open.is_some() {
            self.retire()?;
        }
        Ok(())
    }
}
#[cfg(windows)]
impl Drop for Stream<'_> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::{Transport, effective_transport, should_fallback_to_screenshot_v2};

    #[test]
    fn retry_requires_the_same_unique_connected_gpu_channel() {
        use super::check_gpu_channel;
        use serde_json::json;
        let row = json!({"id":"one","state":"Connected","agentOnline":true,"mcpReady":true,"clientMode":"direct_gpu"});
        let status = json!({"channels":[row]});
        assert!(check_gpu_channel(&status, "one").is_ok());
        assert!(check_gpu_channel(&status, "other").is_err());
        assert!(check_gpu_channel(&json!({"channels":[row,row]}), "one").is_err());
        for field in ["state", "agentOnline", "mcpReady", "clientMode"] {
            let mut changed = status.clone();
            changed["channels"][0][field] = json!(null);
            assert!(check_gpu_channel(&changed, "one").is_err());
        }
    }

    #[test]
    fn only_initial_observation_retries_an_explicit_gpu_refusal() {
        use super::initial_open;
        use crate::yomori::GpuSourceNotReady;
        use serde_json::json;

        let mut calls = 0;
        let mut waits = vec![];
        let result = initial_open(
            false,
            || {
                calls += 1;
                if calls < 3 {
                    return Err(GpuSourceNotReady.into());
                }
                Ok(json!({"stream":"first"}))
            },
            |ms| {
                waits.push(ms);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(result["stream"], "first");
        assert_eq!(waits, [200, 400]);
        assert_eq!(calls, 3);

        let mut calls = 0;
        let err = initial_open(
            false,
            || {
                calls += 1;
                Err(GpuSourceNotReady.into())
            },
            |_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(calls, 4);
        assert!(err.is::<super::GpuStartupFailure>());
        assert!(err.to_string().contains("D3D11_SOURCE_NOT_READY"));
        assert!(err.to_string().contains("-32603"));
        assert!(
            initial_open(
                true,
                || Err(GpuSourceNotReady.into()),
                |_| panic!("control retried")
            )
            .is_err()
        );
        let err = initial_open(
            false,
            || Err(anyhow::anyhow!("{GpuSourceNotReady}")),
            |_| panic!("untyped error retried"),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), GpuSourceNotReady.to_string());
    }

    #[test]
    fn stop_or_an_uncertain_reply_ends_the_open_sequence() {
        use super::initial_open;
        use crate::yomori::GpuSourceNotReady;
        let mut calls = 0;
        let err = initial_open(
            false,
            || {
                calls += 1;
                Err(GpuSourceNotReady.into())
            },
            |_| anyhow::bail!("STOP"),
        )
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(err.to_string().contains("STOP"));
        let err = initial_open(
            false,
            || {
                calls += 1;
                if calls == 2 {
                    return Err(GpuSourceNotReady.into());
                }
                anyhow::bail!("lost reply")
            },
            |_| Ok(()),
        )
        .unwrap_err();
        assert_eq!(calls, 3);
        assert!(err.to_string().contains("lost reply"));
    }

    #[test]
    fn retired_stream_needs_matching_close_and_reopen_identity() {
        use super::{check_close, check_reopen, retire_stream};
        use serde_json::{Value, json};

        let old = json!({"stream":"old", "channelId":"ch", "sessionGeneration":"g",
            "width":800, "height":600, "adapterLuid":"7", "format":"d3d11", "forInput":true});
        let mut active = Some(old.clone());
        let retired =
            retire_stream(&mut active, |id| Ok(json!({"stream":id, "closed":true}))).unwrap();
        assert!(active.is_none());
        assert_eq!(retired, old);
        for ack in [
            json!({}),
            json!({"stream":"other","closed":true}),
            json!({"stream":"old","closed":false}),
            json!({"stream":"old","closed":"true"}),
        ] {
            assert!(check_close(&old, &ack).is_err());
        }
        let mut next = old.clone();
        next["stream"] = json!("new");
        assert!(check_reopen(&old, &next).is_ok());
        for key in [
            "channelId",
            "sessionGeneration",
            "width",
            "height",
            "adapterLuid",
            "format",
            "forInput",
            "stream",
        ] {
            let mut bad = next.clone();
            bad[key] = Value::Null;
            assert!(check_reopen(&old, &bad).is_err(), "{key}");
        }
        for (key, changed) in [
            ("channelId", json!("other")),
            ("sessionGeneration", json!("g2")),
            ("adapterLuid", json!("8")),
            ("width", json!(801)),
            ("height", json!(601)),
            ("format", json!("png")),
            ("forInput", json!(false)),
            ("stream", json!("")),
        ] {
            let mut bad = next.clone();
            bad[key] = changed;
            assert!(check_reopen(&old, &bad).is_err(), "{key}");
        }
    }

    #[test]
    fn failed_retirement_disarms_the_stream_before_cleanup() {
        use super::retire_stream;
        use serde_json::json;

        for response in [
            Err(anyhow::anyhow!("offline")),
            Ok(json!({"stream":"other","closed":true})),
        ] {
            let mut active = Some(json!({"stream":"old"}));
            assert!(
                retire_stream(&mut active, |id| {
                    assert_eq!(id, "old");
                    response
                })
                .is_err()
            );
            assert!(active.is_none());
            assert!(retire_stream(&mut active, |_| panic!("duplicate close")).is_err());
        }
    }

    #[test]
    fn rejected_reopen_closes_only_the_identified_new_stream() {
        use super::accept_reopen;
        use serde_json::json;

        let old = json!({"stream":"old", "channelId":"ch", "sessionGeneration":"g",
            "width":800, "height":600, "adapterLuid":"7", "format":"d3d11", "forInput":true});
        let mut next = old.clone();
        next["stream"] = json!("new");
        assert!(accept_reopen(&old, next.clone(), |_| panic!("closed valid stream")).is_ok());
        next.as_object_mut().unwrap().remove("width");
        let mut closed = false;
        let error = accept_reopen(&old, next.clone(), |id| {
            assert_eq!(id, "new");
            closed = true;
            Ok(json!({"stream":id,"closed":true}))
        })
        .unwrap_err();
        assert!(closed);
        assert_eq!(
            error.to_string(),
            "window stream identity mismatch after input"
        );
        let error =
            accept_reopen(&old, next, |_| Ok(json!({"stream":"old","closed":true}))).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("rejected stream close unconfirmed")
        );
        let error = accept_reopen(&old, json!({}), |_| panic!("unknown stream")).unwrap_err();
        assert!(error.to_string().contains("no stream id"));
    }

    #[test]
    fn strict_host_never_selects_auto_or_png() {
        use Transport::{Auto, D3d11, Png};
        assert_eq!(effective_transport(Auto, true).unwrap(), D3d11);
        assert_eq!(effective_transport(D3d11, true).unwrap(), D3d11);
        assert!(effective_transport(Png, true).is_err());
        assert_eq!(effective_transport(Auto, false).unwrap(), Auto);
        assert_eq!(effective_transport(Png, false).unwrap(), Png);
    }

    #[test]
    fn observe_auto_d3d11_fallback_policy() {
        // Read-only auto v2 streams allow both first-frame and mid-stream fallback
        // (e.g. static desktop or sleeping producer during game_wait / stop_watch).
        assert!(should_fallback_to_screenshot_v2(false, true, true));
        // Input-authorized live streams NEVER fall back from D3D11.
        assert!(!should_fallback_to_screenshot_v2(true, true, true));
        assert!(!should_fallback_to_screenshot_v2(false, false, true));
        assert!(!should_fallback_to_screenshot_v2(false, true, false));
    }
}

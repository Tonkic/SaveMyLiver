//! Agent-side, observation-only HWND capture. No wire types, input permits,
//! desktop fallback or background sampling. Register under cfg(any(windows, test)).
//! Keep one NativeCapture per child agent generation on its MTA worker. Bind
//! from the approved executable, not a request's handles. Retire on error.
use crate::backend::{BackendKind, Id, SessionKey};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ExtendedColorType, ImageEncoder, RgbImage, codecs::png::PngEncoder};
use std::{io, time::Instant};

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod d3d;
#[cfg(windows)]
mod identity;
#[cfg(windows)]
pub(crate) use capture::{NativeCapture, ReleasedFrame};
#[cfg(test)]
mod tests;

/// Borrow the authenticated callback for this request only. It must check
/// local revocation/expiry and the calling endpoint (e.g. Call::recheck).
pub(crate) struct Scope<'a> {
    pub session: &'a SessionKey,
    pub deadline: Instant,
    pub recheck: &'a dyn Fn() -> Result<()>,
}

impl Scope<'_> {
    fn check(&self, pinned: &SessionKey) -> Result<()> {
        ensure!(self.session == pinned, "capture generation changed");
        before(self.deadline)?;
        (self.recheck)()?;
        before(self.deadline)
    }
}

fn before(deadline: Instant) -> Result<()> {
    ensure!(Instant::now() < deadline, "capture expired");
    Ok(())
}

fn child(pin: &SessionKey, console: u32, frames: bool) -> Result<u32> {
    let Id::Number(id) = pin.session_id else {
        anyhow::bail!("not a native session")
    };
    let id = u32::try_from(id)?;
    ensure!(
        frames
            && pin.backend == BackendKind::Native
            && id != console
            && [id, console].iter().all(|n| (1..u32::MAX).contains(n))
            && matches!(&pin.session_generation, Id::Token(s) if s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())),
        "unauthorized child capture"
    );
    Ok(id)
}

fn station(name: &str) -> bool {
    name.split_once('#').is_some_and(|(prefix, suffix)| {
        prefix.len() >= 16
            && prefix.bytes().all(|b| b.is_ascii_hexdigit())
            && !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_digit())
    })
}

fn valid_name(name: &str) -> bool {
    (5..=260).contains(&name.len())
        && name.trim() == name
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !name.chars().any(char::is_control)
        && name.to_ascii_lowercase().ends_with(".exe")
}

fn unique<T>(mut candidates: Vec<T>) -> Result<T> {
    ensure!(candidates.len() <= 1, "ambiguous capture window");
    candidates.pop().context("missing capture window")
}

/// Local proof, not a deserializable selector. `created` is process creation
/// FILETIME. The live process handle and original WGC item stay in the agent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Window {
    pub pid: u32,
    pub hwnd: u64,
    pub size: [u32; 2],
    pub created: u64,
    pub thread: u32,
    pub(crate) class: u16,
}

impl Window {
    pub(crate) fn matches(&self, pid: u32, hwnd: u64, size: [u32; 2]) -> Result<()> {
        ensure!(
            (self.pid, self.hwnd, self.size) == (pid, hwnd, size),
            "capture target changed"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Layout {
    position: [i32; 2],
    outer: [u32; 2],
    origin: [u32; 2],
}

impl Layout {
    fn new(frame: [i32; 4], client: [i32; 4], size: [u32; 2]) -> Result<Self> {
        let mut outer = [0; 2];
        let mut origin = [0; 2];
        for i in 0..2 {
            let extent = i64::from(frame[i + 2]) - i64::from(frame[i]);
            ensure!(
                (1..=8192).contains(&extent)
                    && client[i] >= frame[i]
                    && client[i + 2] <= frame[i + 2]
                    && size[i] > 0
                    && i64::from(client[i + 2]) - i64::from(client[i]) == i64::from(size[i]),
                "invalid physical client crop"
            );
            outer[i] = extent as u32;
            origin[i] = (client[i] - frame[i]) as u32;
        }
        ensure!(outer[0] * outer[1] <= 10_000_000, "capture too large");
        Ok(Self {
            position: [frame[0], frame[1]],
            outer,
            origin,
        })
    }
}

// WGC SystemRelativeTime and QPC normalized to 100 ns; never count calls or
// hash pixels. Equal pixels on distinct, newly acquired frames are valid.
fn sequence(stamp: i64, begin: u64, last: u64, now: u64) -> Result<u64> {
    let stamp = u64::try_from(stamp)?;
    ensure!(
        stamp > begin.max(last) && stamp <= now,
        "stale capture time"
    );
    Ok(stamp)
}

/// Handler must retire the source and report unknown release, not retry.
#[derive(Debug)]
pub(crate) struct ReleaseUnconfirmed;

impl std::fmt::Display for ReleaseUnconfirmed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("native release unconfirmed")
    }
}

/// Close exactly once, including during unwind. A failed close must override
/// even a successful read. Nested guards close frame, session, then pool.
fn with_close<T, R, F: FnOnce(&T) -> Result<()>>(
    value: T,
    close: F,
    read: impl FnOnce(&T) -> Result<R>,
) -> Result<R> {
    struct Guard<T, F: FnOnce(&T) -> Result<()>>(T, Option<F>);
    impl<T, F: FnOnce(&T) -> Result<()>> Drop for Guard<T, F> {
        fn drop(&mut self) {
            if let Some(close) = self.1.take() {
                let _ = close(&self.0);
            }
        }
    }
    let mut guard = Guard(value, Some(close));
    let result = read(&guard.0);
    let close = guard.1.take().context("resource already closed")?;
    close(&guard.0).context(ReleaseUnconfirmed)?;
    result
}

fn convert_row(bgra: &[u8], rgb: &mut [u8]) {
    for (out, p) in rgb
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(bgra.as_chunks::<4>().0)
    {
        *out = [p[2], p[1], p[0]];
    }
}

// Base64 output must leave room for the complete authenticated JSON receipt.
const MAX_PNG: usize = (16 * 1024 * 1024 - 4096) / 4 * 3;

fn encode(pixels: &RgbImage, deadline: Instant) -> Result<String> {
    encode_limited(pixels, deadline, MAX_PNG)
}

fn encode_limited(pixels: &RgbImage, deadline: Instant, limit: usize) -> Result<String> {
    struct Limited {
        output: Vec<u8>,
        deadline: Instant,
        remaining: usize,
        failed: bool,
    }
    impl io::Write for Limited {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.failed || Instant::now() >= self.deadline || bytes.len() > self.remaining {
                self.failed = true;
                return Err(io::Error::other("capture encoding budget exceeded"));
            }
            self.remaining -= bytes.len();
            self.output.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    before(deadline)?;
    let mut png = Limited {
        output: Vec::new(),
        deadline,
        remaining: limit.min(MAX_PNG),
        failed: false,
    };
    PngEncoder::new(&mut png).write_image(
        pixels.as_raw(),
        pixels.width(),
        pixels.height(),
        ExtendedColorType::Rgb8,
    )?;
    before(deadline)?;
    // The PNG writer may emit IEND in Drop, which cannot propagate IO errors.
    ensure!(!png.failed, "incomplete capture PNG");
    let encoded = STANDARD.encode(png.output);
    before(deadline)?;
    Ok(encoded)
}

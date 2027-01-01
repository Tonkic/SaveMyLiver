//! Window-scoped message contract. This module has no knowledge of MCP,
//! session discovery, graphics, scripts or any concrete input provider.
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stroke {
    Left { x: i16, y: i16 },
    Key { vk: u8, hold_ms: u16 },
}
impl Stroke {
    pub(crate) fn click(x: u32, y: u32, [w, h]: [u32; 2]) -> Option<Self> {
        if x >= w || y >= h {
            return None;
        }
        Some(Self::Left {
            x: x.try_into().ok()?,
            y: y.try_into().ok()?,
        })
    }
    pub(crate) fn key(vk: u8, hold_ms: u16) -> Option<Self> {
        (matches!(vk,0x08 | 0x09 | 0x0d | 0x1b | 0x20 | 0x25..=0x28 | b'0'..=b'9' | b'A'..=b'Z')
            && (1..=2000).contains(&hold_ms))
        .then_some(Self::Key { vk, hold_ms })
    }
    pub(crate) fn hold_ms(self) -> u16 {
        match self {
            Self::Left { .. } => 60,
            Self::Key { hold_ms, .. } => hold_ms,
        }
    }
}

/// Minted locally from the live capture binding. Not a wire selector.
#[cfg(windows)]
#[derive(Clone)]
pub(crate) struct Binding {
    pub closed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub hwnd: u64,
    pub pid: u32,
    pub thread: u32,
    pub created: u64,
    pub class: u16,
    pub size: [u32; 2],
}
#[cfg(windows)]
pub(crate) type Prepare = fn(Binding, Stroke) -> Option<Box<dyn Pair>>;

/// A provider binds one immutable destination and both halves before press.
/// Release is cleanup, never a second decision to acquire a target.
pub(crate) trait Pair {
    fn ready(&mut self) -> bool;
    /// None: no transmission. Some(false): attempted but uncertain.
    fn press(&mut self) -> Option<bool>;
    fn release(&mut self) -> bool;
    fn settled(&mut self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Refused,
    Paired,
    Unknown,
}

struct Cleanup<'a>(Option<&'a mut dyn Pair>);
impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        if let Some(port) = self.0.take() {
            let _ = port.release();
        }
    }
}

/// A paired receipt covers the window protocol, not an application's game state.
pub(crate) fn deliver(
    port: &mut dyn Pair,
    authorize: impl FnOnce() -> bool,
    hold: impl FnOnce() -> bool,
) -> Outcome {
    if !port.ready() || !authorize() {
        return Outcome::Refused;
    }
    let mut cleanup = Cleanup(Some(port));
    let Some(down) = cleanup.0.as_deref_mut().unwrap().press() else {
        cleanup.0 = None;
        return Outcome::Refused;
    };
    let held = down && hold();
    let port = cleanup.0.take().unwrap();
    let up = port.release();
    if held && up && port.settled() {
        Outcome::Paired
    } else {
        Outcome::Unknown
    }
}

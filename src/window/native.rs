//! Native requests are explicit. Never construct a Yomori client or borrow a
//! registered alias, desktop fallback, input approval or lease from another lane.
#[cfg(any(windows, test))]
mod control;
#[cfg(any(windows, test))]
mod direction;
#[cfg(any(windows, test))]
mod entry;
#[cfg(any(windows, test))]
mod guided;
#[cfg(any(windows, test))]
mod preview;
#[cfg(windows)]
mod runtime;
#[cfg(test)]
mod tests;

#[cfg(windows)]
pub(crate) use control::Controls;
#[cfg(windows)]
pub(crate) use runtime::execute;

#[cfg(not(windows))]
pub(crate) fn execute(_: &str, _: &serde_json::Value) -> anyhow::Result<serde_json::Value> {
    anyhow::bail!("unsupported: 原生分身仅支持 Windows")
}

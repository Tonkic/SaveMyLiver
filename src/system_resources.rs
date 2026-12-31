//! Fresh host-wide readings, never process attribution or permission to close a window.
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Guard {
    min_available_mb: u64,
    min_commit_mb: u64,
}

impl Default for Guard {
    fn default() -> Self {
        Self {
            min_available_mb: 2048,
            min_commit_mb: 4096,
        }
    }
}

impl Guard {
    pub(crate) fn parse(raw: Option<&Value>) -> Result<Self> {
        let g: Self = raw
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        ensure!(
            (2048..=1_048_576).contains(&g.min_available_mb)
                && (4096..=1_048_576).contains(&g.min_commit_mb),
            "invalid memory limits (minimum physical/commit: 2048/4096 MiB)"
        );
        Ok(g)
    }

    pub(crate) fn raised(self, other: Self) -> Self {
        Self {
            min_available_mb: self.min_available_mb.max(other.min_available_mb),
            min_commit_mb: self.min_commit_mb.max(other.min_commit_mb),
        }
    }

    fn assess(self, sample: Option<(u64, u64)>) -> Value {
        let reason = match sample {
            None => "resource_sample_unavailable",
            Some((_, commit)) if commit < self.min_commit_mb => "insufficient_commit",
            Some((ram, _)) if ram < self.min_available_mb => "insufficient_available_memory",
            _ => "ok",
        };
        json!({"guard_ok":reason=="ok", "reason":reason,"available":sample.is_some(),
            "available_mb":sample.map(|s|s.0),"available_commit_mb":sample.map(|s|s.1),
            "min_available_mb":self.min_available_mb,"min_commit_mb":self.min_commit_mb})
    }

    pub(crate) fn check(self) -> Value {
        self.assess(snapshot())
    }
}

#[cfg(windows)]
fn snapshot() -> Option<(u64, u64)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: initialized length and exclusive output buffer for this call.
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };
    // ullAvailPageFile is commit headroom available to the calling process,
    // not free space on a disk. A process limit can lower this estimate.
    Some((status.ullAvailPhys >> 20, status.ullAvailPageFile >> 20))
}

#[cfg(not(windows))]
fn snapshot() -> Option<(u64, u64)> {
    None
}

#[test]
fn both_limits_are_required_and_cannot_be_lowered() -> Result<()> {
    let g = Guard::parse(None)?;
    assert_eq!(g.assess(None)["guard_ok"], false);
    assert_eq!(
        g.assess(Some((2047, 8192)))["reason"],
        "insufficient_available_memory"
    );
    assert_eq!(g.assess(Some((4096, 5)))["reason"], "insufficient_commit");
    assert_eq!(g.assess(Some((2048, 4096)))["guard_ok"], true);
    for raw in [
        json!({"min_available_mb":1}),
        json!({"min_commit_mb":4095}),
        json!({"bogus":true}),
        Value::Null,
    ] {
        assert!(Guard::parse(Some(&raw)).is_err());
    }
    let strict = Guard::parse(Some(&json!({"min_commit_mb":16384})))?;
    assert_eq!(
        strict.raised(g).assess(Some((4096, 10000)))["guard_ok"],
        false
    );
    Ok(())
}

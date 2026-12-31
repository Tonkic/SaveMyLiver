//! Read-only host resource checks used before handing a script queue to Yomori.
//! This module never attributes a reading to a channel and never changes the host.

use anyhow::{Result, ensure};
use serde_json::{Value, json};

pub(crate) const DEFAULT_MIN_AVAILABLE_MB: u64 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub available_mb: u64,
    pub memory_load_percent: u8,
}

impl Snapshot {
    pub(crate) fn json(self) -> Value {
        json!({
            "available_mb": self.available_mb,
            "memory_load_percent": self.memory_load_percent,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Guard {
    pub min_available_mb: u64,
}

impl Guard {
    pub(crate) fn from_args(raw: Option<&Value>) -> Result<Self> {
        let min = raw.and_then(|v| v.get("min_available_mb")).map_or(
            Ok(DEFAULT_MIN_AVAILABLE_MB),
            |v| {
                v.as_u64().ok_or_else(|| {
                    anyhow::anyhow!("resource_guard.min_available_mb must be an integer")
                })
            },
        )?;
        ensure!(
            (DEFAULT_MIN_AVAILABLE_MB..=1_048_576).contains(&min),
            "resource_guard.min_available_mb must be 2048..=1048576"
        );
        if let Some(v) = raw {
            ensure!(
                v.as_object()
                    .is_some_and(|o| { o.keys().all(|k| k == "min_available_mb") }),
                "resource_guard only supports min_available_mb"
            );
        }
        Ok(Self {
            min_available_mb: min,
        })
    }

    pub(crate) fn check(self, snapshot: Option<Snapshot>) -> Result<Value> {
        let Some(snapshot) = snapshot else {
            return Ok(
                json!({"available":false,"guard_ok":false,"reason":"resource_sample_unavailable"}),
            );
        };
        let ok = snapshot.available_mb >= self.min_available_mb;
        Ok(json!({
            "available": true,
            "guard_ok": ok,
            "reason": if ok { "ok" } else { "insufficient_available_memory" },
            "snapshot": snapshot.json(),
            "min_available_mb": self.min_available_mb,
        }))
    }
}

#[cfg(windows)]
fn read_snapshot() -> Option<Snapshot> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is fully initialized with its required size and is
    // exclusively owned for the duration of the call.
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };
    Some(Snapshot {
        available_mb: status.ullAvailPhys / (1024 * 1024),
        memory_load_percent: status.dwMemoryLoad as u8,
    })
}

#[cfg(not(windows))]
fn read_snapshot() -> Option<Snapshot> {
    None
}

pub(crate) fn snapshot() -> Option<Snapshot> {
    read_snapshot()
}

pub(crate) fn check_default() -> Result<Value> {
    Guard {
        min_available_mb: DEFAULT_MIN_AVAILABLE_MB,
    }
    .check(snapshot())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_rejects_low_available_memory() {
        let guard = Guard {
            min_available_mb: 2048,
        };
        let low = guard
            .check(Some(Snapshot {
                available_mb: 2047,
                memory_load_percent: 90,
            }))
            .unwrap();
        assert_eq!(low["guard_ok"], false);
        assert_eq!(low["reason"], "insufficient_available_memory");
        let high = guard
            .check(Some(Snapshot {
                available_mb: 2048,
                memory_load_percent: 90,
            }))
            .unwrap();
        assert_eq!(high["guard_ok"], true);
    }

    #[test]
    fn guard_cannot_be_lowered_below_safe_default() {
        assert!(Guard::from_args(Some(&json!({"min_available_mb": 1024}))).is_err());
        assert!(Guard::from_args(Some(&json!({"min_available_mb": 4096}))).is_ok());
        assert!(Guard::from_args(Some(&json!({"unexpected": 1}))).is_err());
    }
}

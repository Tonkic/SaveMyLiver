//! One-way projection from the local executor. A run is not an MCP agent: only the
//! native UI can request a stop, and a card update can never target a file.
use crate::state::{
    now_epoch_ms, sanitize_single_line, AgentCard, AgentStatus, SharedState, UiNotifier,
};
use serde::Deserialize;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

pub const SOURCE: &str = "本机活动";
const STALE_MS: u64 = 15_000;
const RETAIN_MS: u64 = 300_000;
const MAX_BYTES: u64 = 4096;
const MAX_SNAPSHOTS: usize = 32;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Preparing,
    Running,
    Stopping,
    WaitingUser,
    Succeeded,
    Failed,
    Cancelled,
}

impl Phase {
    fn active(self) -> bool {
        matches!(self, Self::Preparing | Self::Running | Self::Stopping)
    }
}

#[derive(Deserialize)]
struct Snapshot {
    schema_version: u8,
    run_id: String,
    event_id: String,
    game: String,
    status: Phase,
    step: String,
    progress: Option<f64>,
    started_at_ms: u64,
    updated_at_ms: u64,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    // Use the ID as a value in the click hit map, not a mutable "current" pointer.
    pub id: u128,
    pub card: AgentCard,
    pub label: &'static str,
    pub live: bool,
    pub can_stop: bool,
}

pub fn directory() -> Option<PathBuf> {
    crate::state::data_home().map(|root| root.join("runs/status"))
}

fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        } // FILE_ATTRIBUTE_REPARSE_POINT
    }
    !meta.is_symlink()
}

fn safe_dir(dir: &Path) -> bool {
    dir.ancestors()
        .take(3)
        .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && regular(&m)))
}

fn parse_id(id: &str) -> Option<u128> {
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    u128::from_str_radix(id, 16).ok()
}

fn read_one(dir: &Path, id: u128, now: u64) -> Option<Observed> {
    let stem = format!("{id:032x}");
    let path = dir.join(format!("{stem}.json"));
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || !regular(&meta) || meta.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let s: Snapshot = serde_json::from_slice(&bytes).ok()?;
    if s.schema_version != 1
        || s.run_id != stem
        || s.started_at_ms == 0
        || s.started_at_ms > s.updated_at_ms
        || now.saturating_sub(s.updated_at_ms) > RETAIN_MS
        || s.progress.is_some_and(|v| !(0.0..=100.0).contains(&v))
        || s.event_id.trim().is_empty()
        || s.game.trim().is_empty()
    {
        return None;
    }
    let stale = s.status.active()
        && (now.saturating_sub(s.updated_at_ms) > STALE_MS
            || s.updated_at_ms.saturating_sub(now) > STALE_MS);
    let live = s.status.active() && !stale;
    let pending = live
        && (s.status == Phase::Stopping
            || fs::symlink_metadata(dir.join(format!("{stem}.stop"))).is_ok());
    let (status, label) = match s.status {
        _ if stale => (AgentStatus::Waiting, "已失联"),
        _ if pending => (AgentStatus::Waiting, "停止中"),
        Phase::Preparing => (AgentStatus::Thinking, "准备中"),
        Phase::Running => (AgentStatus::Running, "运行中"),
        Phase::WaitingUser => (AgentStatus::Waiting, "待接管"),
        Phase::Succeeded => (AgentStatus::Done, "已完成"),
        Phase::Failed => (AgentStatus::Error, "失败"),
        Phase::Cancelled => (AgentStatus::Idle, "已停止"),
        Phase::Stopping => (AgentStatus::Waiting, "停止中"),
    };
    let event = s
        .event_id
        .strip_prefix(&format!("{}.", s.game))
        .unwrap_or(&s.event_id);
    let detail = if stale {
        "执行器已超过 15 秒未更新，请检查状态。".into()
    } else if pending {
        "已请求停止，等待执行器确认。".into()
    } else if !s.status.active() && !s.reason.is_empty() {
        sanitize_single_line(&s.reason, 120)
    } else {
        sanitize_single_line(&s.step, 120)
    };
    Some(Observed {
        id,
        live,
        can_stop: live && !pending,
        label,
        card: AgentCard {
            agent: SOURCE.into(),
            title: sanitize_single_line(&format!("{} · {}", s.game, event), 80),
            thought: if detail.is_empty() {
                label.into()
            } else {
                format!("{label} · {detail}")
            },
            next_action: String::new(),
            status,
            progress: if stale {
                None
            } else {
                s.progress.map(|v| v as u8)
            },
            started_at_ms: s.started_at_ms,
            updated_at_ms: s.updated_at_ms,
        },
    })
}

// Directory contains receipts, not a history database. Ignore old files by timestamp
// before opening anything; only parse a bounded set of the most recent snapshots.
fn latest(dir: &Path, now: u64) -> Option<Observed> {
    if !safe_dir(dir) {
        return None;
    }
    let mut candidates = BinaryHeap::new();
    for e in fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_suffix(".json"))
            .and_then(parse_id)
        else {
            continue;
        };
        let Ok(modified) = e.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        let Ok(time) = modified.duration_since(UNIX_EPOCH) else {
            continue;
        };
        if now.saturating_sub(time.as_millis() as u64) <= RETAIN_MS {
            candidates.push(Reverse((time, id)));
            if candidates.len() > MAX_SNAPSHOTS {
                candidates.pop();
            }
        }
    }
    candidates
        .into_iter()
        .filter_map(|Reverse((_, id))| read_one(dir, id, now))
        .max_by_key(|r| {
            (
                r.live,
                r.live && !r.can_stop,
                r.card.started_at_ms,
                r.card.updated_at_ms,
                r.id,
            )
        })
}

// No truncate, no arbitrary filesystem path, no assumption that a request is an acknowledgement.
#[cfg(any(windows, test))]
pub fn request_stop(dir: &Path, id: u128, now: u64) -> io::Result<()> {
    if !safe_dir(dir) || !read_one(dir, id, now).is_some_and(|r| r.can_stop) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "活动已结束、失联或正在停止",
        ));
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(format!("{id:032x}.stop")))?;
    Ok(())
}

pub fn watch(
    dir: PathBuf,
    state: SharedState,
    notify: UiNotifier,
) -> io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("run-feed".into())
        .spawn(move || loop {
            let visible = match state.lock() {
                Ok(s) => s.visible,
                Err(_) => return,
            };
            let mut delay = 2;
            if visible {
                let next = latest(&dir, now_epoch_ms());
                if next.as_ref().is_some_and(|r| r.live) {
                    delay = 1;
                }
                let changed = {
                    let Ok(mut s) = state.lock() else { return };
                    if s.observed == next {
                        false
                    } else {
                        let changed_run =
                            s.observed.as_ref().map(|x| x.id) != next.as_ref().map(|x| x.id);
                        if changed_run && next.as_ref().is_some_and(|r| r.live) {
                            s.selected_agent = Some(SOURCE.into());
                            s.dialog_open = true;
                        } else if next.is_none() && s.selected_agent.as_deref() == Some(SOURCE) {
                            s.selected_agent = None;
                        }
                        s.observed = next;
                        true
                    }
                };
                if changed {
                    notify();
                }
            }
            thread::sleep(Duration::from_secs(delay));
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::env;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = env::temp_dir().join(format!(
                "sml-feed-{}-{}-{}",
                std::process::id(),
                now_epoch_ms(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn put(&self, id: u128, data: Value) {
            fs::write(self.0.join(format!("{id:032x}.json")), data.to_string()).unwrap();
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn snapshot(id: u128, now: u64, status: &str) -> Value {
        json!({"schema_version":1, "run_id":format!("{id:032x}"), "event_id":"demo.daily",
            "game":"demo","step":"checkpoint 1","status":status, "progress":null,
            "started_at_ms":now-100,"updated_at_ms":now,"reason":""})
    }

    #[test]
    fn stop_targets_only_the_displayed_run_and_waits_for_ack() {
        let dir = Fixture::new();
        let now = now_epoch_ms();
        dir.put(1, snapshot(1, now - 100, "running"));
        let selected = latest(&dir.0, now).unwrap();
        assert!(selected.can_stop);
        dir.put(2, snapshot(2, now, "preparing"));
        assert_eq!(latest(&dir.0, now).unwrap().id, 2);
        request_stop(&dir.0, selected.id, now).unwrap();
        assert_eq!(
            fs::metadata(dir.0.join(format!("{:032x}.stop", 1)))
                .unwrap()
                .len(),
            0
        );
        assert!(!dir.0.join(format!("{:032x}.stop", 2)).exists());
        let pending = latest(&dir.0, now).unwrap();
        assert_eq!(pending.label, "停止中");
        assert!(!pending.can_stop);
        assert!(request_stop(&dir.0, 1, now).is_err());
        dir.put(1, snapshot(1, now, "cancelled"));
        assert_eq!(read_one(&dir.0, 1, now).unwrap().label, "已停止");
        assert!(request_stop(&dir.0, 1, now).is_err());
        assert_eq!(latest(&dir.0, now).unwrap().id, 2);
    }

    #[test]
    fn never_fakes_progress_or_treats_handoff_or_stale_as_success() {
        let dir = Fixture::new();
        let now = now_epoch_ms();
        for (status, label) in [
            ("waiting_user", "待接管"),
            ("failed", "失败"),
            ("succeeded", "已完成"),
            ("cancelled", "已停止"),
        ] {
            dir.put(7, snapshot(7, now, status));
            let card = latest(&dir.0, now).unwrap();
            assert_eq!(card.label, label);
            assert_eq!(card.card.progress, None);
            assert!(!card.live && !card.can_stop);
        }
        let mut s = snapshot(7, now, "running");
        s["progress"] = json!(31.8);
        dir.put(7, s);
        assert_eq!(latest(&dir.0, now).unwrap().card.progress, Some(31));
        // Both readers use a symmetric grace interval while the clock is rebasing.
        assert!(latest(&dir.0, now - STALE_MS).unwrap().live);
        let future = latest(&dir.0, now - STALE_MS - 1).unwrap();
        assert_eq!(future.label, "已失联");
        assert!(!future.can_stop);
        let stale = latest(&dir.0, now + STALE_MS + 1).unwrap();
        assert_eq!(stale.label, "已失联");
        assert_eq!(stale.card.progress, None);
        assert!(request_stop(&dir.0, 7, now + STALE_MS + 1).is_err());
        assert!(latest(&dir.0, now + RETAIN_MS + 1).is_none());
    }

    #[test]
    fn rejects_invalid_payloads_and_reserved_card_name() {
        let dir = Fixture::new();
        let now = now_epoch_ms();
        for id in ["../outside", "foo", "AA000000000000000000000000000001"] {
            assert_eq!(parse_id(id), None);
        }
        for (key, value) in [
            ("schema_version", json!(2)),
            ("status", json!("unknown")),
            ("run_id", json!(format!("{:032x}", 99))),
            ("progress", json!(101)),
            ("step", json!("x".repeat(4097))),
        ] {
            let mut s = snapshot(12, now, "running");
            s[key] = value;
            dir.put(12, s);
            assert!(latest(&dir.0, now).is_none());
            assert!(request_stop(&dir.0, 12, now).is_err());
        }
        let mut state = crate::state::HudState::new("local".to_owned(), None, true, false);
        assert!(state
            .upsert_card(Some(SOURCE), None, None, None, None, None)
            .is_err());
        dir.put(12, snapshot(12, now, "running"));
        state.observed = latest(&dir.0, now);
        state.clear_cards(None).unwrap();
        let snap = state.snapshot();
        assert_eq!(snap.cards[0].agent, SOURCE);
        assert_eq!(snap.cards[0].started_at_ms, now - 100);
        assert!(snap.cards[0].thought.contains("checkpoint 1"));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_snapshots_and_existing_markers_are_not_overwritten() {
        let dir = Fixture::new();
        let now = now_epoch_ms();
        let path = dir.0.join(format!("{:032x}.json", 42));
        let other = dir.0.join("target");
        fs::write(&other, snapshot(42, now, "running").to_string()).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert!(latest(&dir.0, now).is_none());
        assert!(request_stop(&dir.0, 42, now).is_err());
        fs::remove_file(&path).unwrap();
        dir.put(42, snapshot(42, now, "running"));
        let marker = path.with_extension("stop");
        fs::write(&marker, b"existing").unwrap();
        assert!(request_stop(&dir.0, 42, now).is_err());
        assert_eq!(fs::read(&marker).unwrap(), b"existing");
    }
}

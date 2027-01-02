mod state;
pub(crate) use state::{Access, QueueState};

use anyhow::{Context, Result};
use serde_json::Value;

pub fn token(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub fn digest(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn id(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| token(s))
        .context("invalid identifier")
}

pub(crate) fn batch_id(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| {
            s.len() == 32
                && s.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
        .context("invalid native batch ID")
}

pub(crate) fn reviewed_items(value: &Value) -> Result<()> {
    let items = value.as_array().context("native queue requires items")?;
    anyhow::ensure!(
        (1..=16).contains(&items.len()),
        "expected 1..=16 approved tasks"
    );
    let mut seen = std::collections::BTreeSet::new();
    for item in items {
        let task = id(&item["task_id"])?;
        anyhow::ensure!(
            item.as_object().is_some_and(|m| m.len() == 2)
                && task.len() <= 64
                && task.starts_with(|c: char| c.is_ascii_lowercase())
                && !task.bytes().any(|b| b.is_ascii_uppercase())
                && seen.insert(task)
                && digest(&item["digest"])
                && item["digest"]
                    .as_str()
                    .is_some_and(|d| !d.bytes().any(|b| b.is_ascii_uppercase())),
            "invalid or duplicate native task"
        );
    }
    Ok(())
}

pub(crate) fn queue_state(q: &Value) -> QueueState {
    let state = QueueState::classify(q["isRunning"].as_bool(), q["hasAbnormal"].as_bool());
    if state != QueueState::Abnormal
        && ["channelId", "currentTaskId"].iter().any(|&key| {
            !q[key].is_null()
                && q[key]
                    .as_str()
                    .is_none_or(|id| !id.is_empty() && !token(id))
        })
    {
        return QueueState::Unknown;
    }
    state
}

pub(crate) fn channel_queue(status: &Value, ch: &str) -> Option<QueueState> {
    let Some(rows) = status["channels"].as_array() else {
        return Some(QueueState::Unknown);
    };
    let mut matches = rows.iter().filter(|row| row["id"] == ch);
    let Some(row) = matches.next() else {
        return Some(QueueState::Unknown);
    };
    let q = &row["queue"];
    let owner = &q["channelId"];
    if matches.next().is_some() || (!owner.is_null() && owner != "" && owner != ch) {
        return Some(QueueState::Unknown);
    }
    if q.is_null() {
        return None;
    }
    let state = queue_state(q);
    let global = &status["queue"];
    let global_owner = &global["channelId"];
    let task_id = |id: &Value| !id.is_null() && id != "";
    if state != QueueState::Abnormal
        && (global_owner.is_null() || global_owner == "" || global_owner == ch)
        && task_id(&q["currentTaskId"])
        && task_id(&global["currentTaskId"])
        && q["currentTaskId"] != global["currentTaskId"]
    {
        return Some(QueueState::Unknown);
    }
    Some(state)
}

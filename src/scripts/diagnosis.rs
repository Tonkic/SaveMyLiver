//! Bounded, opt-in diagnostics. Never return log text or treat it as a receipt.
use super::*;
use crate::plugins;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Failure {
    Script,
    Business,
    Recognition,
    WindowLost,
    GameCrash,
    Memory,
    Sensitive,
}

pub(super) fn classify(line: &str) -> Option<Failure> {
    let has = |words: &[&str]| words.iter().any(|word| line.contains(word));
    Some(
        if has(&["captcha required", "需要验证码", "需要登录验证", "支付确认"]) {
            Failure::Sensitive
        } else if has(&[
            "outofmemory",
            "insufficient memory",
            "memoryerror",
            "out of memory",
            "failed to allocate",
            "内存不足",
            "资源耗尽",
        ]) {
            Failure::Memory
        } else if has(&["game crashed", "游戏崩溃", "游戏进程异常退出"]) {
            Failure::GameCrash
        } else if has(&[
            "invalid window handle",
            "无效的窗口句柄",
            "window_ref_invalid",
        ]) {
            Failure::WindowLost
        } else if has(&[
            "无法识别当前游戏界面",
            "未能识别到",
            "请先进入游戏世界",
            "please start in game world",
        ]) {
            Failure::Recognition
        } else if has(&["任务执行失败", "任务失败标记", "task failed:"]) {
            Failure::Business
        } else if has(&[
            "exception stopped",
            "unhandled exception",
            "traceback (most recent call last)",
            "[fatal]",
            "任务异常停止",
            "脚本执行失败",
        ]) {
            Failure::Script
        } else {
            return None;
        },
    )
}

fn path(root: &Path, ch: &str) -> PathBuf {
    root.join("runs/rust-daily")
        .join(format!("diagnosis-{}.json", plugins::hash(ch.as_bytes())))
}

fn prefix(f: &mut File, offset: u64) -> Result<String> {
    let count = offset.min(512);
    f.seek(SeekFrom::Start(offset - count))?;
    let mut tail = vec![0; count as usize];
    f.read_exact(&mut tail)?;
    ensure!(tail.is_empty() || tail.ends_with(b"\n"), "partial log line");
    Ok(plugins::hash(&tail))
}

pub(super) fn baseline(root: &Path, ch: &str, ids: &[&str]) -> Value {
    let mut pins = json!({});
    for &id in ids {
        if let Ok(Some((mut file, mapping))) = patrol::mapped_log(root, ch, id)
            && let Ok(meta) = file.metadata()
            && let Ok(hash) = prefix(&mut file, meta.len())
        {
            pins[id] = json!({"offset":meta.len(),"prefix":hash,"mapping":mapping});
        }
    }
    pins
}

pub(super) fn save(root: &Path, ch: &str, reply: &Value, pins: Value) {
    // Diagnostic persistence must not turn a confirmed submission into an error.
    if reply["batchId"]
        .as_str()
        .is_some_and(crate::yomori::runs::batch_id)
        && pins.as_object().is_some_and(|m| !m.is_empty())
    {
        let record = json!({"batch":reply["batchId"],"pins":pins});
        let _ = plugins::atomic(&path(root, ch), record.to_string().as_bytes());
    }
}

fn read_new(mut file: File, pin: &Value) -> Result<Option<Failure>> {
    let offset = pin["offset"].as_u64().context("missing offset")?;
    let n = file
        .metadata()?
        .len()
        .checked_sub(offset)
        .context("truncated log")?;
    ensure!(
        n <= 2 * 1024 * 1024 && pin["prefix"] == prefix(&mut file, offset)?,
        "log gap"
    );
    let mut bytes = vec![0; n as usize];
    file.read_exact(&mut bytes)?;
    let end = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    Ok(std::str::from_utf8(&bytes[..end])?
        .lines()
        .filter_map(|l| classify(&l.to_ascii_lowercase()))
        .max())
}

pub(super) fn annotate(root: &Path, r: &mut Value) {
    if r["terminal"] == true {
        r["next_check"] = json!("verify_claimed_tiers_in_game");
    }
    let Some(ch) = r["channelId"].as_str() else {
        return;
    };
    let p = path(root, ch);
    if r["gap"] != false || !packs::plain(&p).is_ok_and(|m| m.is_file() && m.len() < 16384) {
        return;
    }
    let Some(record) = fs::read(p)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    else {
        return;
    };
    if record["batch"] != r["batchId"] {
        return;
    }
    let mut results = json!({});
    for (id, pin) in record["pins"].as_object().into_iter().flatten() {
        if r["currentTaskId"] != *id
            && !r["tasks"].as_array().is_some_and(|rows| {
                rows.iter()
                    .any(|t| t["taskId"] == *id && t["startedAt"].is_string())
            })
        {
            continue;
        }
        let result = patrol::mapped_log(root, ch, id).and_then(|entry| {
            let (file, mapping) = entry.context("log removed")?;
            ensure!(pin["mapping"] == mapping, "log mapping changed");
            read_new(file, pin)
        });
        results[id] = match result {
            Ok(class) => json!({"failure_class":class,"next":match class {
                Some(Failure::Sensitive)=>"stop_and_review",
                Some(Failure::Memory)=>"check_memory_and_previous_window",
                Some(Failure::WindowLost|Failure::GameCrash)=>"verify_window_and_release",
                Some(_)=>"inspect_screen_and_skipped_rewards",
                None=>"verify_in_game",
            }}),
            Err(_) => json!({"log_gap":true,"next":"inspect_screen"}),
        };
    }
    r["diagnosis"] = results;
}

#[test]
fn classify_only_complete_new_lines_and_prioritize_memory() -> Result<()> {
    use std::io::Write;
    let mut f = tempfile::tempfile()?;
    writeln!(f, "需要验证码")?;
    let n = f.metadata()?.len();
    let pin = json!({"offset":n,"prefix":prefix(&mut f,n)?});
    write!(
        f,
        "Insufficient memory\nPlease start in game world\n需要验证码"
    )?;
    assert_eq!(read_new(f.try_clone()?, &pin)?, Some(Failure::Memory));
    f.set_len(0)?;
    assert!(read_new(f, &pin).is_err());
    assert_eq!(classify("无效的窗口句柄"), Some(Failure::WindowLost));
    assert_eq!(classify("任务执行失败"), Some(Failure::Business));
    assert_eq!(classify("未能识别到区域"), Some(Failure::Recognition));
    assert_eq!(classify("game crashed"), Some(Failure::GameCrash));
    assert_eq!(classify("日常奖励领取完成"), None);
    Ok(())
}

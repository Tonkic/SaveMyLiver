//! Immutable, per-call records. Do not persist arguments, OCR, images or errors.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

fn folder(id: &str) -> Result<PathBuf> {
    Ok(crate::packs::home()?
        .join("runs/usage")
        .join(format!("{:x}", Sha256::digest(id.as_bytes()))))
}

pub(super) fn measure(
    name: &str,
    mut args: Value,
    run: impl FnOnce(Value) -> Result<Value>,
) -> Result<Value> {
    let fields = args.as_object_mut().context("expected object")?;
    let tokens = fields.remove("host_tokens");
    let group = fields.remove("activity_id").or_else(|| match name {
        "event_execute" | "event_watch" => fields.get("pack").cloned(),
        _ => None,
    });
    let id = group.as_ref().map(crate::queue::id).transpose()?;
    ensure!(
        id.is_some() || tokens.is_none(),
        "host_tokens needs activity_id"
    );
    ensure!(
        tokens.as_ref().is_none_or(Value::is_u64),
        "invalid host_tokens"
    );
    let start_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let log = crate::journal::Call::new(name, &args, id, start_ms);
    let mut elapsed = 0;
    let work = || {
        let start = Instant::now();
        let result = crate::exploration::capture(&super::adapters::Runtime, name, id, args, run);
        elapsed = start.elapsed().as_micros();
        result
    };
    let mut result = match log {
        Some(call) => call.capture(crate::local_paths::home().ok().as_deref(), work),
        None => work(),
    };
    let Some(id) = id else { return result };
    let value = result.as_ref().ok().unwrap_or(&Value::Null);
    let failed = result.is_err() || value["reason"] == "post_input_capture_failed";
    let row = json!({"tool":name,"start_ms":start_ms,"elapsed_us":elapsed,"error":failed,"host_tokens":tokens,
        "frames":value["frames"].as_u64(),"event_actions":event_actions(name, value),
        "ocr_search":value.get("ocr_engine_used").is_some(),"handoff":value["handoff"] == true});
    if folder(id).and_then(|dir| save(&dir, &row)).is_err() {
        if let Ok(v) = &mut result
            && v.is_object()
        {
            v["metrics_saved"] = json!(false);
        }
        eprintln!("activity metrics unavailable; check the original operation result");
    }
    result
}

fn event_actions(name: &str, value: &Value) -> Option<u64> {
    if let Some(trace) = value["trace"].as_array() {
        return Some(trace.len() as u64);
    }
    // Slow handoffs may lack a trace. The actions array is only a diagnostic tail.
    if matches!(name, "event_execute" | "event_watch") && value["route"] == "slow" {
        return value["action_count"].as_u64();
    }
    None
}

fn save(dir: &Path, row: &Value) -> Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    fs::write(&tmp, serde_json::to_vec(row)?)?;
    fs::rename(&tmp, tmp.with_extension("json"))?;
    Ok(())
}

pub(super) fn report(id: &str) -> Result<Value> {
    let mut summary = summarize(&folder(id)?)?;
    summary["activity_id"] = json!(id);
    Ok(summary)
}

fn summarize(dir: &Path) -> Result<Value> {
    let mut by_tool = BTreeMap::<String, u64>::new();
    let (mut first, mut last) = (u64::MAX, 0u64);
    let (mut calls, mut covered, mut tokens, mut elapsed) = (0u64, 0u64, 0u64, 0u64);
    let mut counts = json!({"error":0,"handoff":0,"frames":0,"event_actions":0,"ocr_search":0});
    if dir.try_exists()? {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() || entry.path().extension().is_none_or(|s| s != "json")
            {
                continue;
            }
            let row: Value = serde_json::from_slice(&fs::read(entry.path())?)?;
            let start = row["start_ms"].as_u64().context("missing timestamp")?;
            let us = row["elapsed_us"].as_u64().context("missing duration")?;
            first = first.min(start);
            last = last.max(start.saturating_add(us.div_ceil(1000)));
            elapsed = elapsed.saturating_add(us);
            calls += 1;
            *by_tool
                .entry(row["tool"].as_str().context("missing tool")?.to_owned())
                .or_default() += 1;
            if let Some(n) = row["host_tokens"].as_u64() {
                covered += 1;
                tokens = tokens.checked_add(n).context("token count overflow")?;
            }
            for (key, total) in counts.as_object_mut().unwrap() {
                let v = &row[key.as_str()];
                let n = v.as_u64().unwrap_or_else(|| u64::from(v == true));
                *total = json!(total.as_u64().unwrap().saturating_add(n));
            }
        }
    }
    Ok(
        json!({"calls":calls,"by_tool":by_tool,"wall_span_ms":last.saturating_sub(first),"tool_us":elapsed,"reported":counts,
        "host_tokens":(covered > 0).then_some(tokens),"token_calls":covered,"tokens_complete":calls > 0 && calls == covered}),
    )
}

#[test]
fn usage_counts_partial_coverage_without_double_counting_time() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    assert!(summarize(dir)?["host_tokens"].is_null());
    for tokens in [Some(7), None] {
        save(
            dir,
            &json!({"tool":"event_watch","start_ms":100,"elapsed_us":2000,"host_tokens":tokens,"frames":2}),
        )?;
    }
    let v = summarize(dir)?;
    assert_eq!(v["calls"], 2);
    assert_eq!(v["wall_span_ms"], 2);
    assert_eq!(v["tool_us"], 4000);
    assert_eq!(v["reported"]["frames"], 4);
    assert_eq!(v["host_tokens"], 7);
    assert_eq!(v["tokens_complete"], false);
    Ok(())
}

#[test]
fn counts_each_action_source_only_once() {
    let mut v = json!({"route":"slow","action_count":7,"actions":[1,2,3,4,5]});
    assert_eq!(event_actions("event_execute", &v), Some(7));
    assert_eq!(event_actions("event_watch", &v), Some(7));
    assert_eq!(event_actions("event_handoff", &json!({"run":v})), None);
    assert_eq!(
        event_actions("event_execute", &json!({"actions":[1]})),
        None
    );
    v["trace"] = json!(["a", "b"]);
    assert_eq!(event_actions("event_execute", &v), Some(2));
    assert_eq!(event_actions("event_run", &v), Some(2));
}

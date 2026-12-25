//! Read-only name search is discovery, never authority to start a script.
use super::*;
use sha2::{Digest, Sha256};

pub(super) fn fingerprint(row: &Value) -> String {
    // Pin all controller-supplied configuration, including fields unknown to SML.
    let mut stable = row.clone();
    if let Some(fields) = stable.as_object_mut() {
        fields.remove("badge");
        fields.remove("index");
    }
    format!("{:x}", Sha256::digest(stable.to_string().as_bytes()))
}

pub(super) fn inventory(reply: &Value) -> Result<&[Value]> {
    ensure!(
        reply["nextCursor"].is_null() && reply.get("hasMore").is_none_or(|v| v == false),
        "partial script inventory"
    );
    let rows = reply["tasks"].as_array().context("missing tasks")?;
    let mut ids = std::collections::HashSet::new();
    for row in rows {
        queue::id(&row["channelId"])?;
        ensure!(
            ids.insert(queue::id(&row["taskId"])?),
            "duplicate script ID"
        );
    }
    Ok(rows)
}

pub(super) fn candidates(rows: &[Value], args: &Value, channel: Option<&str>) -> Result<Value> {
    let term = |key: &str| -> Result<String> {
        Ok(args[key]
            .as_str()
            .map(str::trim)
            .filter(|s| (1..=128).contains(&s.len()))
            .context("provide game_name and capability search terms")?
            .to_lowercase())
    };
    let game = term("game_name")?;
    let skill = term("capability")?;
    let mut tasks = Vec::new();
    for row in rows {
        let name = row["name"].as_str().unwrap_or_default().to_lowercase();
        if row["kind"] != "script"
            || !name.contains(&game)
            || !name.contains(&skill)
            || channel.is_some_and(|ch| row["channelId"] != ch)
            || (args["enabled_only"] == true && row["enabled"] != true)
        {
            continue;
        }
        queue::id(&row["taskId"])?;
        queue::id(&row["channelId"])?;
        let mut item = summarize_task(row);
        item["task_digest"] = json!(fingerprint(row));
        tasks.push(item);
    }
    Ok(json!({"tasks":tasks,"count":tasks.len(),"input_authorized":false}))
}

pub(super) fn validate(args: &Value, script_only_supported: bool) -> Result<()> {
    queue::id(&args["task"])?;
    queue::id(&args["channel_id"])?;
    ensure!(
        args.get("action").is_none_or(|a| a == "start")
            && args["confirm_input"] == true
            && args.get("tasks").is_none()
            && args.get("channel").is_none()
            && queue::digest(&args["task_digest"]),
        "task_digest requires confirmed start with one task ID and channel_id"
    );
    let entry = &args["pre_check"]["require"];
    let exit = &args["stop_watch"];
    ensure!(
        entry["process_exe"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
            && entry["process_exe"] == exit["process_exe"]
            && entry.get("target").is_none()
            && exit.get("target").is_none()
            && args
                .get("process_exe")
                .is_none_or(|p| *p == entry["process_exe"]),
        "pre_check.require and stop_watch must specify the same process_exe"
    );
    ensure!(
        script_only_supported
            && args["stop_script_only"] == true
            && args["wait"] != false
            && args["stop_on_timeout"] != false
            && exit["stop_on_match"] != false
            && (args.get("stall_timeout_secs").is_none() || args["stop_on_stall"] == true),
        "monitored start requires script-only stop on match, timeout and configured stall"
    );
    Ok(())
}

pub(super) fn verify(rows: &[Value], args: &Value, channel: &str) -> Result<ResolvedTask> {
    let mut matches = rows.iter().filter(|r| r["taskId"] == args["task"]);
    let row = matches.next().context("reviewed script task missing")?;
    ensure!(
        matches.next().is_none()
            && args["channel_id"] == channel
            && row["channelId"] == channel
            && row["kind"] == "script"
            && args["task_digest"] == fingerprint(row),
        "ambiguous or changed script task; review again"
    );
    parse_task_row(row).context("invalid reviewed script task")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> Value {
        json!({"channelId":"a","taskId":"one","kind":"script","enabled":false,
            "name":"Helper · Game Battle","path":"private.exe","args":"private-options","index":2})
    }
    fn request() -> Value {
        json!({"channel_id":"a","task":"one","task_digest":fingerprint(&task()),
            "confirm_input":true,"stop_script_only":true,
            "pre_check":{"require":{"process_exe":"game.exe"}},"stop_watch":{"process_exe":"game.exe"}})
    }
    #[test]
    fn partial_or_duplicate_script_inventory_is_not_reviewable() {
        assert!(inventory(&json!({"tasks":[task()],"hasMore":true})).is_err());
        assert!(inventory(&json!({"tasks":[task()],"nextCursor":"next"})).is_err());
        assert!(inventory(&json!({"tasks":[task(),task()]})).is_err());
    }

    #[test]
    fn search_does_not_enable_or_expose_configuration() -> Result<()> {
        let filter = json!({"game_name":"Game","capability":"Battle"});
        let output = candidates(
            &[task(), json!({"name":"Game Daily","kind":"script"})],
            &filter,
            None,
        )?;
        assert_eq!(output["count"], 1);
        assert_eq!(output["tasks"][0]["enabled"], false);
        assert!(!output.to_string().contains("private"));
        assert_eq!(candidates(&[task()], &filter, Some("b"))?["count"], 0);
        assert!(candidates(&[task()], &json!({"capability":" "}), None).is_err());
        Ok(())
    }
    #[test]
    fn pinned_start_never_falls_back_to_name_or_position() -> Result<()> {
        let args = request();
        verify(&[task()], &args, "a")?;
        assert!(verify(&[task(), task()], &args, "a").is_err());
        assert!(verify(&[task()], &args, "b").is_err());
        for field in ["taskId", "channelId", "args", "path", "kind", "name"] {
            let mut row = task();
            row[field] = json!("different");
            assert!(verify(&[row], &args, "a").is_err());
        }
        Ok(())
    }
    #[test]
    fn assist_requires_monitored_script_only_exit() -> Result<()> {
        validate(&request(), true)?;
        assert!(validate(&request(), false).is_err());
        for (key, value) in [
            ("channel", json!("a")),
            ("tasks", json!(["one"])),
            ("wait", json!(false)),
            ("action", json!("stop")),
            ("stop_on_timeout", json!(false)),
            ("confirm_input", json!(false)),
            ("pre_check", json!({})),
            ("stop_script_only", json!(false)),
            ("stop_watch", json!({"process_exe":"other.exe"})),
            (
                "stop_watch",
                json!({"process_exe":"game.exe","stop_on_match":false}),
            ),
        ] {
            let mut bad = request();
            bad[key] = value;
            assert!(validate(&bad, true).is_err(), "{key}");
        }
        Ok(())
    }
}

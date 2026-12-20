//! Generic Yomori script catalog discovery, automated download/import, and task binding.
use crate::yomori::Backend;
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    thread,
    time::{Duration, Instant},
};

fn matches_query(project: &Value, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    ["projectId", "name", "game"]
        .iter()
        .filter_map(|k| project[*k].as_str())
        .any(|text| text.to_ascii_lowercase().contains(&q))
}

fn resolve_channel_id(api: &impl Backend, requested: Option<&str>) -> Result<Option<String>> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let rows = status["channels"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return Ok(None);
    }
    if let Some(req) = requested {
        ensure!(!req.is_empty(), "channel must not be empty");
        if let Some(row) = rows.iter().find(|r| r["id"].as_str() == Some(req)) {
            return Ok(row["id"].as_str().map(str::to_owned));
        }
        let matches: Vec<_> = rows
            .iter()
            .filter(|r| {
                r["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(req))
                    || r["user"]
                        .as_str()
                        .is_some_and(|u| u.eq_ignore_ascii_case(req))
            })
            .collect();
        ensure!(
            matches.len() == 1,
            if matches.is_empty() {
                "channel not found"
            } else {
                "ambiguous channel name; specify channel id"
            }
        );
        return Ok(matches[0]["id"].as_str().map(str::to_owned));
    }
    if rows.len() == 1 {
        return Ok(rows[0]["id"].as_str().map(str::to_owned));
    }
    let connected: Vec<_> = rows
        .iter()
        .filter(|r| r["state"] == "Connected" && r["mcpReady"] == true)
        .collect();
    if connected.len() == 1 {
        return Ok(connected[0]["id"].as_str().map(str::to_owned));
    }
    Ok(None)
}

fn is_terminal_download(reply: &Value) -> bool {
    if reply["done"] == true || reply["completed"] == true || reply["terminal"] == true {
        return true;
    }
    let state = reply["status"]
        .as_str()
        .or_else(|| reply["state"].as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        state.as_str(),
        "completed"
            | "succeeded"
            | "success"
            | "done"
            | "finished"
            | "installed"
            | "up_to_date"
            | "failed"
            | "error"
            | "cancelled"
            | "canceled"
    )
}

fn is_failed_download(reply: &Value) -> bool {
    let state = reply["status"]
        .as_str()
        .or_else(|| reply["state"].as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        state.as_str(),
        "failed" | "error" | "cancelled" | "canceled"
    )
}

fn default_preset(entry: &Value) -> Option<String> {
    let presets = entry["entry"]["presets"]
        .as_array()
        .or_else(|| entry["presets"].as_array())?;
    presets
        .iter()
        .find(|p| p["primary"] == true)
        .or_else(|| presets.first())
        .and_then(|p| p["presetId"].as_str())
        .map(str::to_owned)
}

pub fn catalog(api: &impl Backend, args: &Value) -> Result<Value> {
    let cat = api.call("yomori_scripts", json!({"action":"catalog"}))?;
    let inst = api
        .call("yomori_scripts", json!({"action":"installed"}))
        .unwrap_or_else(|_| json!({"entries":[],"tasks":[]}));
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(30)
        .clamp(1, 100) as usize;
    let only_installed = args["installed_only"] == true;

    let mut by_project: HashMap<&str, &Value> = HashMap::new();
    if let Some(entries) = inst["entries"].as_array() {
        for item in entries {
            if let Some(pid) = item["projectId"].as_str() {
                by_project.insert(pid, item);
            }
        }
    }

    let projects = cat["projects"].as_array().cloned().unwrap_or_default();
    let total = projects.len();
    let mut matched = vec![];
    for project in &projects {
        if !matches_query(project, query) {
            continue;
        }
        let pid = project["projectId"].as_str().unwrap_or_default();
        let installed_entry = by_project.get(pid).copied();
        let is_installed = installed_entry.is_some();
        if only_installed && !is_installed {
            continue;
        }
        matched.push(json!({
            "project_id": pid,
            "name": project["name"],
            "game": project["game"],
            "installed": is_installed,
            "entry_id": installed_entry.and_then(|e| e["entry"]["entryId"].as_str()),
            "path": installed_entry.and_then(|e| e["entry"]["path"].as_str()),
            "version": installed_entry.and_then(|e| e["entry"]["version"].as_str()),
            "upstream": project["upstream"],
            "mirror_available": project["mirrorAvailable"],
            "presets": project["presets"]
        }));
    }
    let matched_count = matched.len();
    matched.truncate(limit);
    Ok(json!({
        "total": total,
        "matched": matched_count,
        "returned": matched.len(),
        "installed_count": by_project.len(),
        "projects": matched,
        "tasks": inst["tasks"]
    }))
}

pub fn setup(api: &impl Backend, args: &Value) -> Result<Value> {
    let mut project_id = args
        .get("project_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let local_path = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let update = args["update"] == true;
    let bind_task = args.get("bind_task").is_none_or(|v| v == true);
    let wait_seconds = args
        .get("wait_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(120)
        .min(300);

    if project_id.is_none()
        && let Some(q) = query
    {
        let cat = api.call("yomori_scripts", json!({"action":"catalog"}))?;
        let projects = cat["projects"].as_array().cloned().unwrap_or_default();
        let exact = projects.iter().find(|p| {
            p["projectId"]
                .as_str()
                .is_some_and(|id| id.eq_ignore_ascii_case(q))
        });
        if let Some(p) = exact {
            project_id = p["projectId"].as_str().map(str::to_owned);
        } else {
            let candidates: Vec<_> = projects
                .iter()
                .filter(|p| matches_query(p, q))
                .map(|p| json!({"project_id":p["projectId"],"name":p["name"],"game":p["game"]}))
                .collect();
            if candidates.len() == 1 {
                project_id = candidates[0]["project_id"].as_str().map(str::to_owned);
            } else {
                return Ok(json!({
                    "installed": false,
                    "ambiguous": candidates.len() > 1,
                    "candidates": candidates,
                    "hint": if candidates.is_empty() {
                        "No script in Yomori catalog matched query."
                    } else {
                        "Multiple scripts matched query; re-run script_setup with exact project_id."
                    }
                }));
            }
        }
    }

    ensure!(
        project_id.is_some() || local_path.is_some(),
        "provide project_id, query, or path"
    );

    let mut installed = api.call("yomori_scripts", json!({"action":"installed"}))?;
    let mut import_reply = Value::Null;
    let mut download_reply = Value::Null;

    if let Some(path) = local_path {
        let mut req = json!({"action":"import","path":path});
        if let Some(pid) = project_id.as_deref() {
            req["projectId"] = json!(pid);
        }
        import_reply = api.call("yomori_scripts", req)?;
        if project_id.is_none() {
            project_id = import_reply["projectId"]
                .as_str()
                .or_else(|| import_reply["entry"]["projectId"].as_str())
                .map(str::to_owned);
        }
        installed = api.call("yomori_scripts", json!({"action":"installed"}))?;
    } else if let Some(pid) = project_id.as_deref() {
        let existing = installed["entries"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["projectId"].as_str() == Some(pid)));
        if existing.is_none() || update {
            let action = if existing.is_some() {
                "update"
            } else {
                "download"
            };
            let start_reply =
                api.call("yomori_scripts", json!({"action":action,"projectId":pid}))?;
            download_reply = start_reply.clone();
            if !is_terminal_download(&download_reply)
                && let Some(op_id) = start_reply["operationId"].as_str()
            {
                let start = Instant::now();
                let limit = Duration::from_secs(wait_seconds);
                while start.elapsed() < limit {
                    thread::sleep(Duration::from_secs(2));
                    let inspected = api.call(
                        "yomori_scripts",
                        json!({"action":"inspect","operationId":op_id}),
                    )?;
                    download_reply = inspected;
                    if is_terminal_download(&download_reply) {
                        break;
                    }
                }
            }
            if is_failed_download(&download_reply) {
                bail!(
                    "Yomori script {action} failed for {pid}: {}",
                    download_reply
                );
            }
            if !is_terminal_download(&download_reply) && download_reply["operationId"].is_string() {
                return Ok(json!({
                    "project_id": pid,
                    "installed": false,
                    "in_progress": true,
                    "download": download_reply,
                    "hint": "Download still in progress; poll yomori_scripts inspect or re-run script_setup."
                }));
            }
            installed = api.call("yomori_scripts", json!({"action":"installed"}))?;
        }
    }

    let entry = project_id.as_deref().and_then(|pid| {
        installed["entries"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["projectId"].as_str() == Some(pid)))
            .cloned()
    });
    let entry_id = entry
        .as_ref()
        .and_then(|e| e["entry"]["entryId"].as_str())
        .or_else(|| import_reply["entryId"].as_str())
        .or_else(|| import_reply["entry"]["entryId"].as_str())
        .map(str::to_owned);

    let mut task_reply = Value::Null;
    let requested_channel = args
        .get("channel")
        .or_else(|| args.get("channel_id"))
        .and_then(Value::as_str);
    let channel_id = if bind_task {
        resolve_channel_id(api, requested_channel)?
    } else {
        None
    };

    if bind_task {
        if let Some(ch) = channel_id.as_deref() {
            let existing_task = project_id.as_deref().and_then(|pid| {
                installed["tasks"].as_array().and_then(|rows| {
                    rows.iter().find(|t| {
                        t["channelId"].as_str() == Some(ch) && t["projectId"].as_str() == Some(pid)
                    })
                })
            });
            let preset_id = args
                .get("preset_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| entry.as_ref().and_then(default_preset));
            let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);

            let mut req = if let Some(task) = existing_task {
                let mut r = json!({
                    "action": "task_update",
                    "channelId": ch,
                    "taskId": task["taskId"]
                });
                if let Some(flag) = args.get("enabled").and_then(Value::as_bool) {
                    r["enabled"] = json!(flag);
                }
                r
            } else {
                json!({
                    "action": "task_create",
                    "channelId": ch,
                    "enabled": enabled
                })
            };
            if let Some(pid) = project_id.as_deref() {
                req["projectId"] = json!(pid);
            }
            if let Some(eid) = entry_id.as_deref() {
                req["entryId"] = json!(eid);
            }
            if let Some(path) = local_path {
                req["path"] = json!(path);
            }
            if let Some(preset) = preset_id.as_deref() {
                req["presetId"] = json!(preset);
            }
            if let Some(custom_args) = args.get("args").and_then(Value::as_str) {
                req["args"] = json!(custom_args);
            }
            if let Some(name) = args.get("name").and_then(Value::as_str) {
                req["name"] = json!(name);
            }
            task_reply = api.call("yomori_scripts", req)?;
        } else {
            return Ok(json!({
                "project_id": project_id,
                "installed": entry.is_some() || !import_reply.is_null(),
                "entry": entry,
                "import": import_reply,
                "download": download_reply,
                "task": null,
                "hint": "Script is installed, but no single Yomori channel was selected. Create a channel in Yomori (or pass channel) to bind the task."
            }));
        }
    }

    Ok(json!({
        "project_id": project_id,
        "channel_id": channel_id,
        "installed": entry.is_some() || !import_reply.is_null(),
        "entry": entry,
        "import": import_reply,
        "download": download_reply,
        "task": task_reply,
        "rewards_verified": false
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct ScriptMock {
        calls: RefCell<Vec<Value>>,
        installed_after_download: RefCell<bool>,
    }

    impl Backend for ScriptMock {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            self.calls
                .borrow_mut()
                .push(json!({"tool":name,"args":args}));
            if name == "yomori_status" {
                return Ok(json!({
                    "channels": [{"id":"ch1","name":"Gamer","state":"Connected","mcpReady":true}]
                }));
            }
            if name == "yomori_scripts" {
                match args["action"].as_str().unwrap_or_default() {
                    "catalog" => Ok(json!({
                        "projects": [
                            {"projectId":"okww","name":"鸣潮 ok-ww","game":"鸣潮","upstream":true,"mirrorAvailable":true,"presets":[{"presetId":"okww:task1-exit"}]},
                            {"projectId":"m7a","name":"三月七小助手","game":"崩坏：星穹铁道","upstream":true,"mirrorAvailable":true,"presets":[{"presetId":"m7a:main"}]}
                        ]
                    })),
                    "installed" => {
                        let entries = if *self.installed_after_download.borrow() {
                            json!([{
                                "projectId":"okww",
                                "entry":{"entryId":"E1","path":"C:\\ok-ww.exe","version":"1.0","presets":[{"presetId":"okww:task1-exit","primary":true}]}
                            }])
                        } else {
                            json!([])
                        };
                        Ok(json!({"entries": entries, "tasks": []}))
                    }
                    "download" => {
                        *self.installed_after_download.borrow_mut() = true;
                        Ok(json!({"status":"completed","operationId":"op1"}))
                    }
                    "task_create" => Ok(
                        json!({"status":"saved","taskId":"T1","channelId":args["channelId"],"presetId":args["presetId"]}),
                    ),
                    other => bail!("unexpected action {other}"),
                }
            } else {
                bail!("unexpected tool {name}");
            }
        }
    }

    #[test]
    fn script_catalog_filters_by_query() -> Result<()> {
        let mock = ScriptMock {
            calls: RefCell::new(vec![]),
            installed_after_download: RefCell::new(false),
        };
        let out = catalog(&mock, &json!({"query":"鸣潮"}))?;
        assert_eq!(out["matched"], 1);
        assert_eq!(out["projects"][0]["project_id"], "okww");
        Ok(())
    }

    #[test]
    fn script_setup_downloads_and_binds_task() -> Result<()> {
        let mock = ScriptMock {
            calls: RefCell::new(vec![]),
            installed_after_download: RefCell::new(false),
        };
        let out = setup(&mock, &json!({"query":"鸣潮","channel":"Gamer"}))?;
        assert_eq!(out["project_id"], "okww");
        assert_eq!(out["channel_id"], "ch1");
        assert_eq!(out["installed"], true);
        assert_eq!(out["task"]["taskId"], "T1");
        assert_eq!(out["task"]["presetId"], "okww:task1-exit");
        Ok(())
    }
}

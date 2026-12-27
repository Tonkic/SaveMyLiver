//! Reconcile a portable recipe against one inventory snapshot, without dispatching.
use crate::{plugins, queue};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    format: u8,
    project_id: String,
    preset_id: String,
}

fn preset(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_:-.".contains(&c))
}

pub(super) fn validate(value: &Value) -> Result<()> {
    let recipe: Recipe = serde_json::from_value(value.clone()).context("invalid daily recipe")?;
    ensure!(
        recipe.format == 1 && queue::token(&recipe.project_id) && preset(&recipe.preset_id),
        "invalid daily recipe identifiers or format"
    );
    Ok(())
}

fn rows<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    ensure!(
        v["nextCursor"].is_null() && v["hasMore"] != true,
        "partial inventory"
    );
    v[key].as_array().context("incomplete Yomori inventory")
}

fn tasks(inventory: &Value) -> Result<&Vec<Value>> {
    let list = rows(inventory, "tasks")?;
    let mut ids = HashSet::new();
    for t in list {
        queue::id(&t["channelId"])?;
        ensure!(ids.insert(queue::id(&t["taskId"])?), "duplicate task ID");
    }
    Ok(list)
}

fn entry<'a>(inventory: &'a Value, project: &Value) -> Result<Option<&'a Value>> {
    let mut found = None;
    for row in rows(inventory, "entries")? {
        queue::id(&row["projectId"])?;
        if row["projectId"] == *project {
            ensure!(found.is_none(), "multiple installed entries for project");
            ensure!(
                row["readiness"]["installed"] != false,
                "installation not confirmed"
            );
            queue::id(&row["entry"]["entryId"])?;
            found = Some(&row["entry"]);
        }
    }
    Ok(found)
}

fn presets(row: &Value) -> Vec<&str> {
    row["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["presetId"].as_str().filter(|id| preset(id)))
        .collect()
}

// Keep display hints separate from the portable IDs used to plan and approve changes.
fn display(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(512)
        .collect()
}

fn preset_details(row: &Value) -> Vec<Value> {
    row["presets"].as_array().into_iter().flatten()
        .filter(|item|item["presetId"].as_str().is_some_and(preset))
        .map(|item| json!({"preset_id":item["presetId"],"label":display(&item["label"]),"primary":item["primary"] == true}))
        .collect()
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone)]
pub(crate) struct GameSupport {
    pub(crate) name: String,
    pub(crate) preset: bool,
    pub(crate) enabled: Option<bool>,
    pub(crate) inventory_available: bool,
}

#[cfg(any(windows, test))]
pub(super) fn catalog_games(
    catalog: &Value,
    inventory: Option<&Value>,
) -> Result<Vec<GameSupport>> {
    let projects = rows(catalog, "projects")?;
    let bindings = inventory
        .filter(|v| rows(v, "entries").is_ok())
        .and_then(|v| tasks(v).ok().map(|items| (v, items)));
    let mut games = Vec::new();
    for project in projects {
        let Some(name) = project["game"].as_str() else {
            continue;
        };
        let id = &project["projectId"];
        let unique =
            queue::id(id).is_ok() && projects.iter().filter(|p| p["projectId"] == *id).count() == 1;
        let enabled = bindings.filter(|_| unique).and_then(|(v, items)| {
            items
                .iter()
                .filter(|t| t["projectId"] == *id && binding(v, t).is_some())
                .filter_map(|t| t["enabled"].as_bool())
                .max()
        });
        let preset = unique
            && (presets(project)
                .iter()
                .any(|p| check_preset(project, &json!(p)).is_ok())
                || inventory.is_some_and(|v| !installed_presets(v, id).is_empty()));
        games.push(GameSupport {
            name: name.to_owned(),
            preset,
            enabled,
            inventory_available: bindings.is_some(),
        });
    }
    Ok(games)
}

fn check_preset(row: &Value, id: &Value) -> Result<()> {
    ensure!(
        presets(row)
            .iter()
            .filter(|p| id.as_str() == Some(**p))
            .count()
            == 1,
        "preset missing or ambiguous; use discover"
    );
    Ok(())
}

pub(in crate::scripts) fn installed_presets<'a>(
    inventory: &'a Value,
    project: &Value,
) -> Vec<&'a Value> {
    let Ok(Some(item)) = entry(inventory, project) else {
        return vec![];
    };
    item["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| check_preset(item, &p["presetId"]).is_ok())
        .collect()
}

pub(in crate::scripts) fn binding(inventory: &Value, task: &Value) -> Option<Value> {
    let recipe = json!({"format":1,"project_id":task["projectId"],"preset_id":task["presetId"]});
    validate(&recipe).ok()?;
    let installed = entry(inventory, &task["projectId"]).ok()??;
    check_preset(installed, &task["presetId"]).ok()?;
    same_entry(installed, task).then_some(recipe)
}

// Only identifiers are portable. Neither a display name nor a projectHint is a binding.
pub(super) fn discover(
    status: &Value,
    inventory: &Value,
    catalog: Option<&Value>,
) -> Result<Value> {
    let channels: Vec<_> = rows(status, "channels")?
        .iter()
        .map(|c| {
            json!({"channel_id":c["id"],
        "connected":c["state"]=="Connected" && c["agentOnline"]==true && c["mcpReady"]==true})
        })
        .collect();
    let projects: Vec<_> = catalog
        .map(|c| rows(c, "projects"))
        .transpose()?
        .into_iter()
        .flatten()
        .map(|p| json!({"project_id":p["projectId"],"name":display(&p["name"]),"game":p["game"],"presets":presets(p),"preset_details":preset_details(p)}))
        .collect();
    let installed: Vec<_> = rows(inventory, "entries")?
        .iter()
        .map(|e| {
            let item = &e["entry"];
            json!({"project_id":e["projectId"],"version":item["version"],"managed":item["managed"],
            "needs_manual_setup":item["needsManualSetup"],"presets":presets(item),"preset_details":preset_details(item)})
        })
        .collect();
    let bindings: Vec<_> = tasks(inventory)?
        .iter()
        .map(|t| {
            json!({"task_id":t["taskId"],"channel_id":t["channelId"],"enabled":t["enabled"],
            "recipe":binding(inventory,t)})
        })
        .collect();
    let next = if channels.is_empty() {
        "create_channel_in_yomori"
    } else if channels.iter().any(|c| c["connected"] == true) {
        "preview"
    } else {
        "connect_channel_in_yomori"
    };
    Ok(json!({"next":next,
        "channels":channels,"catalog_available":catalog.is_some(),"projects":projects,
        "installed":installed,"tasks":bindings,"queue_kind":"legacy"}))
}

fn same_entry(e: &Value, task: &Value) -> bool {
    if !task["entryId"].is_null() {
        return task["entryId"] == e["entryId"];
    }
    matches!((e["path"].as_str(),task["path"].as_str()),(Some(a),Some(b)) if !a.is_empty() && a.eq_ignore_ascii_case(b))
}

pub(super) struct Plan {
    pub view: Value,
    pub request: Value,
}

pub(super) fn build(
    args: &Value,
    port: u16,
    inventory: &Value,
    catalog: Option<&Value>,
) -> Result<Plan> {
    let spec = &args["recipe"];
    validate(spec)?;
    let ch = queue::id(&args["channel_id"])?;
    let project = &spec["project_id"];
    let preset_id = &spec["preset_id"];
    let target = args.get("task_id").map(queue::id).transpose()?;
    let list = tasks(inventory)?;
    let mut matching = list.iter().filter(|t| {
        t["channelId"] == ch
            && t["projectId"] == *project
            && target.is_none_or(|id| t["taskId"] == id)
    });
    let existing = matching.next();
    ensure!(
        matching.next().is_none(),
        "ambiguous project; specify task_id"
    );
    ensure!(
        target.is_none() || existing.is_some(),
        "task does not match channel and project"
    );
    if existing.is_none() {
        ensure!(
            !list
                .iter()
                .any(|t| t["channelId"] == ch && t["projectHint"]["project_id"] == *project),
            "unverified project hint; review the existing task in Yomori"
        );
    }
    let current = existing.unwrap_or(&Value::Null);
    let enabled = match existing {
        Some(t) => t["enabled"].as_bool().context("unknown enabled state")?,
        None => false,
    };
    let installed = entry(inventory, project)?;
    let e = installed.unwrap_or(&Value::Null);
    let refresh = args.get("update_from");
    let mut req = json!({"projectId":project});
    let mut catalog_project = None;
    let change = if installed.is_none() || refresh.is_some() {
        let mut projects = rows(catalog.context("catalog required")?, "projects")?
            .iter()
            .filter(|p| p["projectId"] == *project);
        let source = projects.next().context("project unavailable in catalog")?;
        ensure!(projects.next().is_none(), "ambiguous catalog project");
        catalog_project = Some(source);
        if source["presets"].as_array().is_some_and(|p| !p.is_empty()) {
            check_preset(source, preset_id)?;
        }
        if let Some(from) = refresh {
            ensure!(
                e["managed"] == true
                    && from.as_str().is_some_and(|v| !v.is_empty())
                    && *from == e["version"],
                "managed script version changed or not managed; discover again"
            );
            "update"
        } else {
            "download"
        }
    } else {
        ensure!(
            e["needsManualSetup"] == false,
            "review manual setup in Yomori before binding"
        );
        check_preset(e, preset_id)?;
        req["entryId"] = e["entryId"].clone();
        req["presetId"] = preset_id.clone();
        req["channelId"] = json!(ch);
        req["enabled"] = json!(enabled);
        if let Some(t) = existing {
            ensure!(
                t["presetId"].as_str().is_some_and(preset)
                    && (t["entryId"].as_str().is_some_and(queue::token)
                        || t["path"].as_str().is_some_and(|s| !s.is_empty())),
                "custom arguments: review in Yomori"
            );
            if same_entry(e, t) && t["presetId"] == *preset_id {
                "none"
            } else {
                req["taskId"] = t["taskId"].clone();
                req["taskRef"] = json!(queue::id(&t["taskRef"])?);
                "task_update"
            }
        } else {
            "task_create"
        }
    };
    req["action"] = json!(change);
    let affected: Vec<_> = list
        .iter()
        .filter(|t| t["projectId"] == *project)
        .map(|t| &t["taskId"])
        .collect();
    let mut view = json!({"change":change,"recipe":spec,"channel_id":ch,"task_id":current["taskId"],
        "before_preset":current["presetId"],"enabled":enabled,"version":e["version"],"queue_kind":"legacy",
        "project_tasks":affected,"next":if change=="none" {"review_in_yomori"} else {"apply"}});
    // Hash the snapshot, including private binding details; never export or persist it.
    let digest = plugins::hash(&serde_json::to_vec(&(
        port,
        &view,
        &req,
        inventory,
        catalog_project,
    ))?);
    view["digest"] = json!(digest);
    Ok(Plan { view, request: req })
}

pub(super) fn needs_catalog(args: &Value, inventory: &Value) -> Result<bool> {
    Ok(args.get("update_from").is_some()
        || entry(inventory, &args["recipe"]["project_id"])?.is_none())
}

pub(super) fn verify_install(inventory: &Value, recipe: &Value) -> Result<()> {
    validate(recipe)?;
    let e = entry(inventory, &recipe["project_id"])?.context("installation not visible yet")?;
    ensure!(e["managed"] == true, "managed installation not verified");
    Ok(())
}

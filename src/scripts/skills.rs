//! Local, read-only skill cards. Inventory metadata is evidence, never an instruction.
use super::*;

const LIMIT: usize = 32;

pub(super) fn discover(
    api: &impl Backend,
    has_scripts: bool,
    reply: &Value,
    args: &Value,
    channel: Option<&str>,
) -> Result<Value> {
    let read = |action| daily_update::scripts(api, json!({"action":action})).ok();
    let installed = if has_scripts { read("installed") } else { None };
    let catalog = installed.as_ref().and_then(|_| read("catalog"));
    cards(reply, installed.as_ref(), catalog.as_ref(), args, channel)
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(128)
        .collect()
}

fn complete(reply: &Value, key: &str) -> bool {
    reply[key].is_array()
        && reply["nextCursor"].is_null()
        && reply.get("hasMore").is_none_or(|v| v == false)
}

fn presets(inventory: &Value, catalog: Option<&Value>) -> Vec<Value> {
    let mut items = Vec::new();
    for row in inventory["entries"].as_array().into_iter().flatten() {
        let id = &row["projectId"];
        let mut projects = catalog
            .and_then(|c| c["projects"].as_array())
            .into_iter()
            .flatten()
            .filter(|p| p["projectId"] == *id);
        let game = projects
            .next()
            .filter(|_| projects.next().is_none())
            .map(|p| text(&p["game"]));
        for preset in daily_update::installed_presets(inventory, id) {
            items.push(json!({"project_id":id,"game":game,"preset_id":preset["presetId"],
                "label":text(&preset["label"]),"needs_manual_setup":row["entry"]["needsManualSetup"].as_bool()}));
        }
    }
    items
}

fn matched_preset<'a>(
    inventory: &Value,
    bindings: &[Value],
    items: &'a [Value],
    row: &Value,
) -> Option<&'a Value> {
    let task = bindings.iter().find(|t| t["taskId"] == row["taskId"])?;
    if task["channelId"] != row["channelId"]
        || !row["enabled"].is_boolean()
        || task["enabled"] != row["enabled"]
    {
        return None;
    }
    // The task list and installation snapshot are separate reads. Discard conflicting evidence.
    for key in ["projectId", "presetId", "entryId", "path", "args"] {
        if !row[key].is_null() && !task[key].is_null() && row[key] != task[key] {
            return None;
        }
    }
    let recipe = daily_update::binding(inventory, task)?;
    items
        .iter()
        .find(|p| p["project_id"] == recipe["project_id"] && p["preset_id"] == recipe["preset_id"])
}

fn cards(
    reply: &Value,
    installed: Option<&Value>,
    catalog: Option<&Value>,
    args: &Value,
    channel: Option<&str>,
) -> Result<Value> {
    cards_with_limit(reply, installed, catalog, args, channel, LIMIT)
}

pub(super) fn cards_with_limit(
    reply: &Value,
    installed: Option<&Value>,
    catalog: Option<&Value>,
    args: &Value,
    channel: Option<&str>,
    limit: usize,
) -> Result<Value> {
    let rows = assist::inventory(reply)?;
    let mut terms = Vec::new();
    for key in ["game_name", "capability"] {
        if let Some(value) = args.get(key) {
            let term = value
                .as_str()
                .map(str::trim)
                .filter(|s| (1..=128).contains(&s.len()))
                .context("invalid skill search term")?;
            terms.push(term.to_lowercase());
        }
    }
    let matches = |card: &Value| {
        terms.iter().all(|term| {
            ["name", "game", "project_id", "preset_id", "label"]
                .iter()
                .any(|&key| {
                    card[key]
                        .as_str()
                        .is_some_and(|s| s.to_lowercase().contains(term))
                })
        })
    };
    let installed = installed.filter(|v| complete(v, "entries"));
    let catalog = catalog.filter(|v| complete(v, "projects"));
    let mut items = installed.map(|v| presets(v, catalog)).unwrap_or_default();
    let bindings = installed.and_then(|v| assist::inventory(v).ok().map(|b| (v, b)));
    let mut tasks = Vec::new();
    for row in rows {
        if row["kind"] != "script"
            || channel.is_some_and(|ch| row["channelId"] != ch)
            || (args["enabled_only"] == true && row["enabled"] != true)
        {
            continue;
        }
        let mut card = json!({"task_id":row["taskId"],"channel_id":row["channelId"],"name":text(&row["name"]),
            "enabled":row["enabled"].as_bool(),"source":"name_only"});
        if let Some(p) = bindings.and_then(|(v, b)| matched_preset(v, b, &items, row)) {
            card["source"] = json!("installed_preset");
            for key in [
                "project_id",
                "game",
                "preset_id",
                "label",
                "needs_manual_setup",
            ] {
                card[key] = p[key].clone();
            }
        }
        if matches(&card) {
            card["task_digest"] = json!(assist::fingerprint(row));
            tasks.push(card);
        }
    }
    items.retain(matches);
    let (task_count, preset_count) = (tasks.len(), items.len());
    tasks.truncate(limit);
    items.truncate(limit);
    Ok(
        json!({"tasks":tasks,"presets":items,"task_count":task_count,"preset_count":preset_count,
        "truncated":task_count > limit || preset_count > limit,"inventory_available":installed.is_some(),
        "bindings_available":bindings.is_some(),"catalog_available":catalog.is_some(),"input_authorized":false}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Value, Value, Value) {
        let tasks = json!({"tasks":[
            {"channelId":"ch","taskId":"one","kind":"script","name":"Helper","enabled":true,"path":"PRIVATE","args":"PRIVATE"},
            {"channelId":"ch","taskId":"two","kind":"script","name":"Demo 自动战斗","enabled":false,"args":"PRIVATE"},
            {"channelId":"other","taskId":"three","kind":"script","name":"Demo 自动战斗","enabled":true}
        ]});
        let installed = json!({"entries":[{"projectId":"pkg","entry":{"entryId":"E1","path":"PRIVATE","needsManualSetup":false,
            "presets":[{"presetId":"pkg:daily","label":"每日"},{"presetId":"pkg:map","label":"跑图"}]}}],
            "tasks":[{"channelId":"ch","taskId":"one","entryId":"E1","enabled":true,"projectId":"pkg","presetId":"pkg:daily"}]});
        let catalog = json!({"projects":[{"projectId":"pkg","game":"Demo"},{"projectId":"absent","game":"Demo"}]});
        (tasks, installed, catalog)
    }

    #[test]
    fn discover_without_knowing_the_skill_and_keep_presets_separate() -> Result<()> {
        let (tasks, installed, catalog) = fixture();
        let args = json!({"game_name":"Demo"});
        let out = cards(&tasks, Some(&installed), Some(&catalog), &args, Some("ch"))?;
        assert_eq!(out["task_count"], 2);
        assert_eq!(out["preset_count"], 2);
        assert_eq!(out["tasks"][0]["preset_id"], "pkg:daily");
        assert_eq!(out["tasks"][1]["source"], "name_only");
        assert_eq!(out["tasks"][1]["enabled"], false);
        assert!(queue::digest(&out["tasks"][1]["task_digest"]));
        assert_eq!(out["input_authorized"], false);
        assert!(!out.to_string().contains("PRIVATE"));
        assert!(!out.to_string().contains("absent"));
        let map = cards(
            &tasks,
            Some(&installed),
            Some(&catalog),
            &json!({"capability":"跑图"}),
            None,
        )?;
        assert_eq!(map["task_count"], 0);
        assert_eq!(map["preset_count"], 1);
        assert!(map["presets"][0].get("task_id").is_none());
        Ok(())
    }

    #[test]
    fn missing_inventory_or_mismatched_binding_never_implies_a_skill() -> Result<()> {
        let (tasks, mut installed, catalog) = fixture();
        let args = json!({"game_name":"Demo","enabled_only":true});
        installed["tasks"][0]["entryId"] = json!("changed");
        let out = cards(&tasks, Some(&installed), Some(&catalog), &args, Some("ch"))?;
        assert_eq!(out["task_count"], 0);
        let names = cards(&tasks, None, None, &json!({"game_name":"Demo"}), Some("ch"))?;
        assert_eq!(names["task_count"], 1);
        assert_eq!(names["inventory_available"], false);
        assert_eq!(names["preset_count"], 0);
        assert!(cards(&tasks, None, None, &json!({"game_name":" "}), None).is_err());
        Ok(())
    }

    #[test]
    fn conflicting_or_partial_sources_do_not_upgrade_tasks() -> Result<()> {
        let (tasks, installed, catalog) = fixture();
        let check = |inv: &Value| cards(&tasks, Some(inv), Some(&catalog), &json!({}), Some("ch"));
        for key in ["channelId", "args", "enabled", "projectId", "presetId"] {
            let mut inv = installed.clone();
            inv["tasks"][0][key] = json!("other");
            assert_eq!(check(&inv)?["tasks"][0]["source"], "name_only");
        }
        for key in ["entries", "tasks"] {
            let mut inv = installed.clone();
            inv[key]
                .as_array_mut()
                .unwrap()
                .push(installed[key][0].clone());
            let out = check(&inv)?;
            assert_eq!(out["tasks"][0]["source"], "name_only");
            if key == "entries" {
                assert_eq!(out["preset_count"], 0);
            }
        }
        let mut inv = installed.clone();
        inv["hasMore"] = json!(true);
        assert_eq!(check(&inv)?["inventory_available"], false);
        let mut dup = catalog.clone();
        dup["projects"]
            .as_array_mut()
            .unwrap()
            .push(catalog["projects"][0].clone());
        let out = cards(
            &tasks,
            Some(&installed),
            Some(&dup),
            &json!({"game_name":"Demo"}),
            Some("ch"),
        )?;
        assert_eq!(out["preset_count"], 0);
        assert_eq!(out["task_count"], 1);
        Ok(())
    }

    #[test]
    fn counts_report_all_matches_even_when_output_is_bounded() -> Result<()> {
        let rows: Vec<_> = (0..=LIMIT).map(|i| json!({"taskId":i.to_string(),"channelId":"a","kind":"script","name":"Demo Test"})).collect();
        let out = cards(
            &json!({"tasks":rows}),
            None,
            None,
            &json!({"game_name":"demo","capability":"test"}),
            None,
        )?;
        assert_eq!(out["task_count"], LIMIT + 1);
        assert_eq!(out["tasks"].as_array().unwrap().len(), LIMIT);
        assert_eq!(out["truncated"], true);
        Ok(())
    }
}

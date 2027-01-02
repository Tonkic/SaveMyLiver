//! Author data for the existing Rust graph executor, never executable source or shell commands.
use crate::{
    bundle::{self, Bundle, Manifest},
    queue,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) trait DraftStore {
    fn put(&self, bytes: &[u8], persist: bool) -> Result<String>;
    fn get(&self, id: &str) -> Result<Vec<u8>>;
}

pub(super) trait Scripts {
    fn read(&self, id: &str) -> Result<Bundle>;
    type Store: DraftStore;
    fn drafts(&self, write: bool) -> Result<Self::Store>;
    fn replay(&self, bundle: &Bundle, frames: &Value) -> Result<Value>;
    fn install(&self, bundle: Bundle, base: &str) -> Result<Value>;
    fn config(&self, a: &Value, reviewed: Option<&str>) -> Result<Value>;
    fn program(&self, a: &Value, reviewed: Option<(&str, &str)>) -> Result<Value>;
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    expected_base: String,
    meta: Manifest,
    graphs: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    budget: Option<usize>,
    entry: Option<Value>,
    #[serde(default)]
    transition_ms: BTreeMap<String, u64>,
}

fn configure(graph: &mut Value, raw: &Value) -> Result<()> {
    let settings: Settings = serde_json::from_value(raw.clone())?;
    ensure!(
        settings.budget.is_some() || settings.entry.is_some() || !settings.transition_ms.is_empty(),
        "empty settings"
    );
    if let Some(budget) = settings.budget {
        graph["budget"] = json!(budget);
    }
    if let Some(entry) = settings.entry {
        graph["entry"] = entry;
    }
    for (id, ms) in settings.transition_ms {
        let node = graph["nodes"]
            .as_array_mut()
            .context("missing nodes")?
            .iter_mut()
            .find(|n| n["id"] == id)
            .context("unknown node")?;
        node["transition_ms"] = json!(ms);
    }
    Ok(())
}

impl Draft {
    fn build(port: &impl Scripts, a: &Value) -> Result<Self> {
        let pack = queue::id(&a["pack"])?;
        bundle::valid(pack)?;
        let version = a["version"].as_str().context("version required")?.parse()?;
        let expected_base = a["expected_base"]
            .as_str()
            .context("expected_base required")?;
        let base = if expected_base == "absent" {
            None
        } else {
            ensure!(
                queue::digest(&a["expected_base"]),
                "invalid original digest"
            );
            let old = port.read(pack)?;
            ensure!(
                old.program()?.digest == expected_base && old.meta.version < version,
                "original changed or version not newer"
            );
            Some(old)
        };
        let graphs = match (a.get("graphs"), a.get("settings")) {
            (Some(raw), None) => serde_json::from_value(raw.clone())?,
            (None, Some(settings)) => {
                let mut graphs = base.context("settings require an installed script")?.graphs;
                configure(graphs.get_mut(pack).context("missing root")?, settings)?;
                graphs
            }
            _ => bail!("supply either complete graphs or settings"),
        };
        Ok(Self {
            expected_base: expected_base.into(),
            meta: Manifest {
                format: 1,
                id: pack.into(),
                version,
            },
            graphs,
        })
    }

    fn validate(self) -> Result<(Bundle, String)> {
        let bundle = Bundle {
            meta: self.meta,
            graphs: self.graphs,
        };
        let program = bundle.program()?;
        ensure!(
            program.graphs[&program.name].size.is_some(),
            "visual script required"
        );
        ensure!(program.digest != self.expected_base, "unchanged script");
        Ok((bundle, self.expected_base))
    }
}

fn fields(a: &Value, allowed: &[&str]) -> Result<()> {
    ensure!(
        a.as_object()
            .context("expected object")?
            .keys()
            .all(|k| k == "action" || allowed.contains(&k.as_str())),
        "unexpected authoring option"
    );
    Ok(())
}

fn save(store: &impl DraftStore, draft: Draft, persist: bool) -> Result<Value> {
    let bytes = serde_json::to_vec(&draft)?;
    ensure!(bytes.len() < 1_048_576, "draft too large");
    let (bundle, expected) = draft.validate()?;
    let mut info = bundle.info()?;
    info["expected_base"] = json!(expected);
    info["draft_id"] = json!(store.put(&bytes, persist)?);
    info["graphs"] = json!(bundle.graphs);
    info["saved"] = json!(persist);
    info["input_authorized"] = json!(false);
    Ok(info)
}

fn load(store: &impl DraftStore, a: &Value) -> Result<(Bundle, String)> {
    ensure!(queue::digest(&a["draft_id"]), "draft_id required");
    let id = queue::id(&a["draft_id"])?;
    let bytes = store.get(id)?;
    serde_json::from_slice::<Draft>(&bytes)?.validate()
}

pub(super) fn run(port: &impl Scripts, a: &Value) -> Result<Value> {
    let action = a["action"].as_str().context("action required")?;
    if action == "help" {
        fields(a, &[])?;
        return Ok(
            json!({"offline":true,"input_authorized":false,"engine":"rust_declarative_graph",
            "create":"preview/stage: pack, version, expected_base=absent, graphs={pack: visual graph, ...modules}",
            "edit":"read(pack) then preview/stage with newer version, expected_base=digest and either complete graphs or settings={budget,entry,transition_ms:{node:ms}}",
            "review":"read(draft_id); replay(draft_id, frames); install(draft_id, digest, frames, confirm_install:true) only with separate authorization",
            "builtin":"Windows full: config_preview(task_id,expected_base,changes) then config_stage with identical fields plus digest and confirm_update:true. Only existing boolean or unsigned integer options. GUI review required.",
            "program":"Windows full: config_preview with program={exe:absolute local path,args:[simple tokens],sha256:lowercase file hash} OR draft_id=SHA256 of that UTF-8 JSON in local/program-proposals/<draft_id>.json. With delegated configuration, config_stage repeats that source plus expected_base, digest from preview and confirm_update:true. Skip change=none. Read back script_tasks. Never runs or grants consent.",
            "next":"event_watch then separately authorized event_execute; daily scripts use daily_update, never event_execute"}),
        );
    }
    let store = port.drafts(matches!(
        action,
        "stage" | "install" | "config_preview" | "config_stage"
    ))?;
    match action {
        "config_preview" | "config_stage"
            if a.get("program").is_some() || a.get("draft_id").is_some() =>
        {
            let source = if a.get("program").is_some() {
                "program"
            } else {
                "draft_id"
            };
            if source == "draft_id" {
                ensure!(queue::digest(&a[source]), "invalid program proposal id");
            }
            let reviewed = if action == "config_stage" {
                fields(a, &[source, "expected_base", "digest", "confirm_update"])?;
                ensure!(
                    a["confirm_update"] == true
                        && queue::digest(&a["digest"])
                        && (a["expected_base"] == "absent" || queue::digest(&a["expected_base"])),
                    "review program and confirm registration"
                );
                Some((queue::id(&a["expected_base"])?, queue::id(&a["digest"])?))
            } else {
                fields(a, &[source])?;
                None
            };
            port.program(a, reviewed)
        }
        "config_preview" | "config_stage" => {
            let reviewed = if action == "config_stage" {
                fields(
                    a,
                    &[
                        "task_id",
                        "expected_base",
                        "changes",
                        "digest",
                        "confirm_update",
                    ],
                )?;
                ensure!(
                    a["confirm_update"] == true && queue::digest(&a["digest"]),
                    "confirm reviewed proposal"
                );
                a["digest"].as_str()
            } else {
                fields(a, &["task_id", "expected_base", "changes"])?;
                None
            };
            port.config(a, reviewed)
        }
        "preview" | "stage" => {
            fields(
                a,
                &["pack", "version", "expected_base", "graphs", "settings"],
            )?;
            save(&store, Draft::build(port, a)?, action == "stage")
        }
        "read" => {
            let (bundle, expected) = if let Some(pack) = a.get("pack") {
                fields(a, &["pack"])?;
                (port.read(queue::id(pack)?)?, None)
            } else {
                fields(a, &["draft_id"])?;
                let (bundle, base) = load(&store, a)?;
                (bundle, Some(base))
            };
            let mut info = bundle.info()?;
            info["graphs"] = json!(bundle.graphs);
            info["expected_base"] = json!(expected);
            info["input_authorized"] = json!(false);
            Ok(info)
        }
        "replay" | "install" => {
            if action == "replay" {
                fields(a, &["draft_id", "frames"])?;
            } else {
                fields(a, &["draft_id", "frames", "digest", "confirm_install"])?;
            }
            let (bundle, base) = load(&store, a)?;
            let program = bundle.program()?;
            let mut replay = port.replay(&bundle, &a["frames"])?;
            replay["input_authorized"] = json!(false);
            if action == "replay" {
                return Ok(replay);
            }
            ensure!(
                a["digest"] == program.digest && a["confirm_install"] == true,
                "review digest and confirm installation"
            );
            ensure!(
                matches!(
                    replay["reason"].as_str(),
                    Some("confirmed" | "after_click_handoff" | "after_key_handoff")
                ),
                "offline rehearsal did not reach a known stop"
            );
            let mut installed = port.install(bundle, &base)?;
            installed["input_authorized"] = json!(false);
            installed["next_tool"] = json!("event_watch");
            Ok(installed)
        }
        _ => bail!("unsupported authoring action"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        modules,
        service::adapters::{LocalDrafts, Runtime},
    };
    use std::fs;

    fn example() -> Value {
        json!({"pack":"sample","version":"1.0.0","expected_base":"absent","graphs":{"sample":{
            "entry":"finish","budget":1,"size":[100,100],"nodes":[{"id":"finish","region":[0,0,16,16],"sha256":"a".repeat(64),"next":[]}]}}})
    }

    #[test]
    fn immutable_draft_replays_without_activating() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let store = LocalDrafts(root.to_path_buf());
        let result = save(&store, Draft::build(&Runtime, &example())?, true)?;
        assert_eq!(result["input_authorized"], false);
        let (bundle, base) = load(&store, &result)?;
        assert_eq!(base, "absent");
        let trace = modules::simulate(
            &bundle.program()?,
            &json!([{"id":"a","hits":["finish"]},{"id":"b","hits":["finish"]}]),
        )?;
        assert_eq!(trace["reason"], "confirmed");
        assert!(!root.join("plugins").exists());
        let path = root
            .join("local/script-drafts")
            .join(format!("{}.json", result["draft_id"].as_str().unwrap()));
        fs::write(path, b"{}")?;
        assert!(load(&store, &result).is_err());
        Ok(())
    }

    #[test]
    fn config_revalidates_and_rejects_executable_fields() -> Result<()> {
        let mut draft = Draft::build(&Runtime, &example())?;
        let root = draft.graphs.get_mut("sample").unwrap();
        assert!(configure(root, &json!({"runner":"bad"})).is_err());
        assert!(configure(root, &json!({"transition_ms":{"unknown":100}})).is_err());
        configure(root, &json!({"budget":3}))?;
        assert_eq!(root["budget"], 3);
        root["command"] = json!("bad");
        assert!(draft.validate().is_err());
        Ok(())
    }
}

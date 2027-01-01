//! Read-only catalog queries never choose a filesystem, controller, or installation path.
use super::ports::PackReader;
use crate::{event, modules, queue};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

pub(super) fn query(reader: &impl PackReader, name: &str, args: Value) -> Result<Value> {
    match name {
        "event_catalog" => return reader.list(),
        "event_run" => {
            let inline = args.get("graph").is_some();
            ensure!(
                args.get("pack").is_some() ^ inline,
                "specify either pack or graph"
            );
            if inline {
                return modules::replay(args);
            }
        }
        "event_context" => (),
        _ => anyhow::bail!("unknown catalog operation"),
    }
    let id = queue::id(&args["pack"])?;
    let bundle = match args.get("candidate") {
        Some(pin) => reader.candidate(pin)?,
        None => reader.installed(id)?,
    };
    ensure!(bundle.meta.id == id, "wrong candidate");
    let program = bundle.program()?;
    if name == "event_run" {
        return modules::simulate(&program, &args["frames"]);
    }
    let mut info = program.info();
    if let Some(game) = program.graphs[id].game_name.as_deref() {
        info["local_guide"] = reader.local_guide(game)?;
    }
    info["version"] = json!(bundle.meta.version);
    let target = if let Some(module) = args.get("module") {
        let module = queue::id(module)?;
        info["graph"] = bundle
            .graphs
            .get(module)
            .context("module not in this plugin")?
            .clone();
        info["module"] = json!(module);
        module
    } else {
        id
    };
    let warnings = event::audit(&program.graphs[target]);
    if !warnings.is_empty() {
        info["warnings"] = json!(warnings);
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::{Bundle, Manifest};
    struct Memory;
    impl PackReader for Memory {
        fn list(&self) -> Result<Value> {
            Ok(json!([]))
        }
        fn installed(&self, _: &str) -> Result<Bundle> {
            panic!("no fallback to installed pack")
        }
        fn candidate(&self, _: &Value) -> Result<Bundle> {
            Ok(Bundle {
                meta: Manifest {
                    format: 1,
                    id: "demo".into(),
                    version: "1.0.0".parse()?,
                },
                graphs: [(
                    "demo".into(),
                    json!({"entry":"end","budget":0,"nodes":[{"id":"end","next":[]}]}),
                )]
                .into(),
            })
        }
        fn local_guide(&self, _: &str) -> Result<Value> {
            panic!("simulation cannot request a guide")
        }
    }
    #[test]
    fn candidate_never_falls_back_or_sends_input() -> Result<()> {
        let mut a = json!({"candidate":"pin","pack":"other","frames":[{"id":"a","hits":["end"]},{"id":"b","hits":["end"]}]});
        assert!(query(&Memory, "event_run", a.clone()).is_err());
        a["pack"] = json!("demo");
        let v = query(&Memory, "event_run", a.clone())?;
        assert_eq!(v["mode"], "simulation");
        assert_eq!(v["reason"], "confirmed");
        assert!(query(&Memory, "event_execute", a).is_err());
        Ok(())
    }
}

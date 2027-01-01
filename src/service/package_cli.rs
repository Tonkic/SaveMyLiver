//! File-oriented package commands are available to CLI and desktop, not MCP.
use crate::{
    bundle::{Bundle, valid},
    community, local_paths, plugins, repair,
};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

pub(crate) fn plugin_command(args: &[String]) -> Result<Value> {
    let a: Vec<_> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["list"] => plugins::list(),
        ["--help"] => Ok(json!([
            "list",
            "inspect/install/import/update FILE",
            "uninstall/rollback ID",
            "export ID FILE",
            "unpack ID NEW_DIR",
            "pack DIR VERSION FILE",
            "index DIR",
            "community [INDEX]",
            "fetch INDEX ID SHA256",
            "candidate HASH",
            "promote HASH"
        ])),
        ["candidate", pin] => repair::candidate(&json!(pin))?.info(),
        ["promote", pin] => {
            let (bundle, base) = repair::checked_candidate(&json!(pin))?;
            plugins::install_reviewed(bundle, &base)
        }
        ["inspect", p] => Bundle::import(Path::new(p))?.info(),
        [op @ ("install" | "import" | "update"), p] => {
            // Even a directory alias must not turn an old experiment into an install source.
            let private = local_paths::home()?.join("explorations");
            if private.try_exists()? {
                ensure!(
                    local_paths::plain(&private)?.is_dir()
                        && !Path::new(p)
                            .canonicalize()?
                            .starts_with(private.canonicalize()?),
                    "exploration storage is not an installation source"
                );
            }
            plugins::install(Bundle::import(Path::new(p))?, *op == "update")
        }
        [op @ ("uninstall" | "rollback"), id] => plugins::remove(id, *op == "rollback"),
        ["export", id, p] => {
            let b = plugins::get(id)?;
            b.export(Path::new(p))?;
            b.info()
        }
        ["pack", src, version, p] => {
            let mut b = Bundle::import(Path::new(src))?;
            b.meta.version = version.parse()?;
            b.export(Path::new(p))?;
            b.info()
        }
        ["unpack", id, dest] => {
            let b = plugins::get(id)?;
            let root = Path::new(dest);
            fs::create_dir(root)?;
            for (name, g) in &b.graphs {
                valid(name)?;
                let p = root.join(name);
                fs::create_dir(&p)?;
                fs::write(p.join("graph.json"), serde_json::to_vec(g)?)?;
            }
            b.info()
        }
        ["index", dir] => community::index(Path::new(dir)),
        ["community"] => community::list(community::OFFICIAL_FEED),
        ["community", src] => community::list(src),
        ["fetch", src, id, pin] => community::fetch(src, id, pin),
        _ => bail!(
            "plugin list | inspect/install/import/update FILE | uninstall/rollback ID | export ID FILE | unpack ID NEW_DIR | pack DIR VERSION FILE | index DIR | community [INDEX] | fetch INDEX ID SHA256"
        ),
    }
}

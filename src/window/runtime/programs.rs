//! Select only the requested source. Alternatives are a read-only double-frame preview.
use crate::modules::activity::configure_overlays;
use crate::{
    channel::channel_ready,
    frames::{self, Target},
    modules::{self, Program, scene::matches_node},
    queue::{self, Access},
    yomori::Local,
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};

pub(super) fn load(
    key: &str,
    args: &Value,
    trial: Option<Program>,
    live: bool,
    full: bool,
    adaptive: bool,
) -> Result<Program> {
    let program = if let Some(p) = trial {
        ensure!(
            crate::exploration_evidence::active()
                && key == p.name
                && (!live || (full && args["confirm_input"] == true)),
            "unbound trial"
        );
        p
    } else if let Some(pin) = args.get("candidate") {
        ensure!(!live || full, "candidates are read-only");
        let b = crate::repair::candidate(pin)?;
        ensure!(b.meta.id == key, "candidate id mismatch");
        b.program()?
    } else {
        crate::plugins::get(key)?.program()?
    };
    Ok(configure_overlays(program, adaptive))
}

pub(super) fn alternatives(
    api: &Local,
    t: &Target,
    args: &Value,
    alternatives: &[Value],
    adaptive: bool,
) -> Result<Value> {
    ensure!(
        (1..=7).contains(&alternatives.len()) && args.get("candidate").is_none(),
        "expected 1..=7 additional reviewed packs"
    );
    let mut choices = Vec::new();
    for item in std::iter::once(args).chain(alternatives) {
        let id = queue::id(&item["pack"])?;
        let program = crate::plugins::get(id)?.program()?;
        ensure!(
            item["digest"] == program.digest && program.graphs[id].size == Some(t.size),
            "pack digest or size mismatch"
        );
        choices.push(configure_overlays(program, adaptive));
    }
    let first = &choices[0];
    let game = first.graphs[&first.name]
        .game_name
        .as_deref()
        .context("missing game name")?;
    ensure!(
        choices
            .iter()
            .all(|p| p.graphs[&p.name].game_name.as_deref() == Some(game)),
        "cross-game selection forbidden"
    );
    channel_ready(api, &t.channel_id, Access::Observe)?;
    let area = modules::nodes_area(choices.iter().flat_map(|p| &p.graphs[&p.name].nodes))?;
    frames::with_source(api, t, false, area, |source| {
        let select = |img: &RgbImage| -> Result<Value> {
            let mut selected = None;
            for p in &choices {
                let g = &p.graphs[&p.name];
                for n in &g.nodes {
                    if n.call.is_none() && matches_node(n, img, area)? {
                        ensure!(
                            selected.is_none() && g.entries.contains(&n.id) && n.click.is_some(),
                            "ambiguous or non-entry screen; handoff"
                        );
                        selected = Some(
                            json!({"mode":"watch","pack":p.name,"digest":p.digest,"node":n.id,"click":n.click,"reason":"before_click","frames":2,"input_authorized":false,"rewards_verified":false}),
                        );
                    }
                }
            }
            selected.context("unknown screen; handoff")
        };
        let a = select(&source.next()?.pixels)?;
        let b = select(&source.next()?.pixels)?;
        ensure!(a == b, "unstable entry; handoff");
        Ok(b)
    })
}

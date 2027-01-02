//! Decide the execution envelope before opening a stream. Never select a backend here.
use super::Program;
use anyhow::{Result, ensure};
use serde_json::Value;

pub(crate) fn configure_overlays(mut program: Program, enabled: bool) -> Program {
    if enabled && let Some(root) = program.graphs.get_mut(&program.name) {
        for n in &mut root.nodes {
            if n.template.is_none()
                && !n.white_text
                && n.mask.is_none()
                && n.anchors
                    .iter()
                    .any(|a| a.template.is_none() && !a.white_text && a.mask.is_none())
            {
                for anchor in &mut n.anchors {
                    anchor.adaptive_contrast = anchor.template.is_some();
                }
            }
        }
    }
    program
}

pub(crate) fn max_budget(full: bool) -> usize {
    if full { 512 } else { 32 }
}

#[derive(Debug)]
pub(crate) struct Limits {
    pub timeout_secs: u64,
    pub segments: u64,
    pub allow_busy_queue: bool,
    pub ignore_loop: bool,
}

pub(crate) fn authorize(
    program: &Program,
    args: &Value,
    size: [u32; 2],
    approval: Option<&str>,
    full: bool,
    live: bool,
) -> Result<Limits> {
    let digest_ok = args
        .get("digest")
        .map_or(full, |d| d == program.digest.as_str());
    let confirm_ok = args.get("confirm_input").map_or(full, |v| v == true);
    ensure!(
        args["pack"] == program.name
            && digest_ok
            && (!live || (confirm_ok && (full || approval == Some(&program.digest)))),
        "local digest approval required"
    );
    let graph = &program.graphs[&program.name];
    ensure!(
        graph.size == Some(size) && graph.budget <= max_budget(full),
        "visual pack or smaller budget required"
    );
    let timeout_secs = args["timeout_secs"]
        .as_u64()
        .unwrap_or(if full { 300 } else { 60 });
    ensure!(
        (1..=600).contains(&timeout_secs),
        "timeout_secs must be 1..=600"
    );
    let allow_busy_queue = full && args["allow_busy_queue"] == true;
    let ignore_loop = full && args["ignore_loop"] == true;
    let segments = args
        .get("max_segments")
        .map(|v| v.as_u64().unwrap_or(0))
        .unwrap_or(1);
    ensure!((1..=4).contains(&segments), "max_segments must be 1..=4");
    if segments > 1 {
        ensure!(
            live && full
                && args["confirm_input"] == true
                && args.get("digest").is_some()
                && args.get("candidate").is_none()
                && !allow_busy_queue
                && !ignore_loop
                && program.graphs.len() == 1
                && graph.entries.len() == 1
                && graph
                    .nodes
                    .iter()
                    .all(|n| n.key.is_none() && n.call.is_none()),
            "continuous mode requires a pinned standalone click graph, full access and explicit confirmation"
        );
        ensure!(
            graph.nodes.iter().all(|n| {
                if n.id == graph.entries[0] {
                    n.skill.as_deref() == Some("click")
                        && !n.next.is_empty()
                        && !n.next.contains(&graph.entries[0])
                } else {
                    n.skill.as_deref() == Some("click_handoff") && n.next.is_empty()
                }
            }),
            "expected two-step click and confirm graph"
        );
    }
    Ok(Limits {
        timeout_secs,
        segments,
        allow_busy_queue,
        ignore_loop,
    })
}

pub(crate) fn recoverable(e: &anyhow::Error) -> bool {
    matches!(
        e.to_string().as_str(),
        "unknown screen; handoff"
            | "ambiguous screen; handoff"
            | "transition timeout; handoff"
            | "ambiguous transition; handoff"
            | "unexpected state; handoff"
            | "repeated action; handoff"
            | "previous screen returned; handoff"
            | "unstable screen; handoff"
    )
}

#[test]
fn preview_never_supplies_execution_approval() -> Result<()> {
    use serde_json::json;
    let p = Program::from_reader("demo", |_| {
        Ok(
            json!({"entry":"stop","budget":1,"size":[64,64],"nodes":[{"id":"stop","region":[0,0,8,8],"sha256":"a".repeat(64),"next":[]}]}),
        )
    })?;
    let mut a = json!({"pack":"demo","digest":p.digest});
    let check = |a: &Value, full, live| authorize(&p, a, [64, 64], None, full, live);
    assert_eq!(check(&a, false, false)?.timeout_secs, 60);
    assert!(check(&a, false, true).is_err());
    a["confirm_input"] = json!(true);
    assert!(check(&a, false, true).is_err());
    authorize(&p, &a, [64, 64], Some(&p.digest), false, true)?;
    assert!(authorize(&p, &a, [32, 32], Some(&p.digest), true, true).is_err());
    a["max_segments"] = json!(2);
    assert!(check(&a, true, true).is_err());
    a["max_segments"] = json!(1);
    a["digest"] = json!("changed");
    assert!(check(&a, true, true).is_err());
    Ok(())
}

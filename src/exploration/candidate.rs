//! Produce a review artifact, never a grant. Evidence and lineage stay out of Bundle.
use super::*;
use crate::{bundle::Bundle, modules::Program};
use std::collections::BTreeSet;

fn required(p: &Program, regions: &[ev::Region]) -> Result<BTreeSet<String>> {
    let mut edges = BTreeSet::new();
    for (name, g) in &p.graphs {
        ensure!(
            name == &p.name || g.activity_name.is_none(),
            "internal modules must be unnamed"
        );
        for label in [g.game_name.as_ref(), g.activity_name.as_ref()]
            .into_iter()
            .flatten()
        {
            ensure!(
                label
                    .chars()
                    .all(|c| c.is_alphanumeric() || " -_·（）()".contains(c))
                    && !label
                        .as_bytes()
                        .windows(6)
                        .any(|w| w.iter().all(u8::is_ascii_digit)),
                "review private label"
            );
        }
        for id in &g.entries {
            edges.insert(format!("{name}::{id}"));
        }
        for n in &g.nodes {
            ensure!(
                g.entries.contains(&n.id) || g.nodes.iter().any(|v| v.next.contains(&n.id)),
                "unverified orphan node"
            );
            if let Some(region) = n.region {
                ensure!(
                    regions.contains(&region)
                        && n.template.is_none()
                        && n.anchors
                            .iter()
                            .chain(&n.any_anchors)
                            .all(|a| regions.contains(&a.region) && a.template.is_none()),
                    "review anchor origin; use authorized non-template regions"
                );
            }
            for gate in n
                .sequence
                .iter()
                .flat_map(|a| a.when.iter().chain(&a.release_when))
            {
                ensure!(
                    regions.contains(&gate.region)
                        && !matches!(gate.test, crate::event::sequence::Test::Template { .. }),
                    "unverified trigger origin"
                );
            }
            for to in &n.next {
                edges.insert(format!("{name}:{}:{to}", n.id));
            }
        }
    }
    Ok(edges)
}
fn verify(dir: &Path, t: &Value, pin: &Value, b: &Bundle) -> Result<usize> {
    ensure!(
        now()? < t["expires"].as_u64().context("invalid expiry")?,
        "expired evidence"
    );
    let regions: Vec<ev::Region> = serde_json::from_value(t["regions"].clone())?;
    let p = b.program()?;
    let mut missing = required(&p, &regions)?;
    let total = missing.len();
    for r in t["rounds"].as_array().context("invalid rounds")? {
        if r["parent_version"] != *pin
            || r["state"] != "sealed"
            || r["pending"] != false
            || r["dropped"] != 0
            || r["outcome"]["verified"] != true
            || r["coverage"]["verified"] != true
        {
            continue;
        }
        ensure!(
            store::read(dir, &r["proof"])? == serde_json::to_vec(&trial::proof(r))?,
            "trial coverage or outcome changed"
        );
        let outcome = &r["outcome"];
        ensure!(
            outcome["version"] == *pin
                && outcome["trial_id"] == r["trial_id"]
                && outcome["trial_id"].is_string()
                && r["size"] == json!(p.graphs[&p.name].size),
            "trial mismatch"
        );
        let (call_no, call) = r["calls"]
            .as_array()
            .context("invalid calls")?
            .iter()
            .enumerate()
            .find(|(_, c)| {
                c["segment"] == outcome["segment"]
                    && c["source"] == "event_execute"
                    && c["closed"] == true
                    && c["failed"] == false
                    && c["reason"] == "graph_terminal"
            })
            .context("unconfirmed trial")?;
        ensure!(
            queue::digest(&r["binding"]) && r["round_id"].is_string(),
            "missing trial binding"
        );
        let bytes = store::read(dir, &call["segment"])?;
        let mut count = 0;
        for line in bytes.split(|&b| b == b'\n').filter(|v| !v.is_empty()) {
            let row: Value = serde_json::from_slice(line)?;
            count += 1;
            ensure!(
                row["source"] == "event_execute"
                    && row["substep"] == count
                    && row["dispatched"] == true,
                "unverified trial action"
            );
            let ctx = &row["context"];
            ensure!(
                ctx["trial_id"] == r["trial_id"]
                    && ctx["version"] == *pin
                    && ctx["round_id"] == r["round_id"]
                    && ctx["binding"] == r["binding"]
                    && ctx["call"] == call_no + 1,
                "evidence belongs to a different trial"
            );
            match row["action"]["kind"].as_str() {
                Some("move") => (),
                Some("key_down" | "mouse_down" | "click") => {
                    ensure!(row["released"] == true, "missing release evidence")
                }
                _ => bail!("unsupported trial evidence"),
            }
        }
        ensure!(count > 0 && call["count"] == count, "truncated trial");
        for edge in r["coverage"]["edges"]
            .as_array()
            .context("missing coverage")?
        {
            missing.remove(edge.as_str().context("invalid edge")?);
        }
    }
    ensure!(
        total > 0 && missing.is_empty(),
        "unverified edges: {:?}; stage a smaller graph and retest",
        missing.iter().take(8).collect::<Vec<_>>()
    );
    Ok(total)
}
// A review ticket is not a ZIP, even if copied or renamed. Only the reviewed
// install path can reconstruct the package from the pinned version.
fn ticket(b: &Bundle, pin: &Value) -> Result<Value> {
    Ok(
        json!({"kind":"sml.review.v1","version_digest":pin,"manifest":b.meta,"digest":b.program()?.digest}),
    )
}
fn reviewed(dir: &Path, t: &Value, c: &Value) -> Result<Bundle> {
    let mut b = versions::bundle(dir, t, &c["version_digest"])?;
    b.meta.version = c["version"]
        .as_str()
        .context("missing package version")?
        .parse()?;
    let bytes = store::read(dir, &c["candidate"])?;
    ensure!(
        bytes == serde_json::to_vec(&ticket(&b, &c["version_digest"])?)?
            && c["pack"] == b.meta.id
            && c["digest"] == b.program()?.digest,
        "candidate changed; promote and review again"
    );
    verify(dir, t, &c["version_digest"], &b)?;
    Ok(b)
}
pub fn create(dir: &Path, t: &Value, pin: &Value, version: &str) -> Result<Value> {
    let mut b = versions::bundle(dir, t, pin)?;
    b.meta.version = version.parse()?;
    ensure!(
        b.meta.version.pre.is_empty() && b.meta.version.build.is_empty(),
        "numeric version required"
    );
    let edges = verify(dir, t, pin, &b)?;
    let bytes = b.encode()?;
    let decoded = Bundle::decode(&bytes)?;
    ensure!(
        decoded.graphs == b.graphs
            && decoded.meta.id == b.meta.id
            && decoded.meta.version == b.meta.version,
        "candidate mismatch"
    );
    let candidate = versions::put(dir, t, &ticket(&b, pin)?)?;
    Ok(
        json!({"candidate":candidate,"pack":b.meta.id,"version":b.meta.version,"digest":b.program()?.digest,"version_digest":pin,"verified_edges":edges,"review_required":true,"input_authorized":false,"installed":false,"published":false}),
    )
}
pub(crate) fn install(
    a: &Value,
    commit: impl FnOnce(Bundle, &str) -> Result<Value>,
) -> Result<Value> {
    crate::local_paths::access::require_full_access()?;
    ensure!(
        a["confirm_install"] == true
            && a.as_object().is_some_and(|o| o.keys().all(|k| matches!(
                k.as_str(),
                "action"
                    | "pack"
                    | "exploration_id"
                    | "candidate"
                    | "expected_base"
                    | "confirm_install"
            ))),
        "explicit candidate confirmation required"
    );
    let dir = store::directory(&store::root()?, queue::id(&a["exploration_id"])?)?;
    let _guard = store::lock(&dir, "writer")?;
    let t = store::load(&dir)?;
    let c = &t["candidate"];
    ensure!(
        queue::digest(&a["candidate"])
            && c["candidate"] == a["candidate"]
            && c["pack"] == a["pack"],
        "stale candidate"
    );
    let b = reviewed(&dir, &t, c)?;
    commit(b, queue::id(&a["expected_base"])?)
}
#[test]
fn candidate_needs_every_edge_and_untampered_evidence() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let mut t = policy::new_task(&run(&Offline, &json!({"action":"help"}))?["start"])?;
    t["regions"] = json!([[0, 0, 8, 8]]);
    t["rounds"] =
        json!([{"round_id":"r","state":"sealed","size":[32,32],"pending":false,"dropped":0}]);
    let graph = json!({"entry":"a","budget":1,"size":[32,32],"nodes":[{"id":"a","region":[0,0,8,8],"sha256":"a".repeat(64),"skill":"click","click":[1,1],"next":["b"]},{"id":"b","region":[0,0,8,8],"sha256":"b".repeat(64),"next":[]}]});
    let version = versions::run(
        &Offline,
        dir,
        &mut t,
        &json!({"action":"stage","round_id":"r","pack":"demo","graphs":{"demo":graph},"reason":"manual","expected_revision":0}),
    )?;
    let pin = &version["version_digest"];
    assert!(create(dir, &t, pin, "1.0.0").is_err());
    let (tx, done) = store::writer(dir, &t)?;
    tx.try_send(json!({"source":"event_execute","action":{"kind":"mouse_down"},"dispatched":true,"released":true,"substep":1,"context":{"trial_id":"t","version":pin,"round_id":"r2","binding":"f".repeat(64),"call":1}}))?;
    drop(tx);
    let segment = done.recv_timeout(Duration::from_secs(2))??;
    let p = versions::bundle(dir, &t, pin)?.program()?;
    let mut cursor = crate::modules::Cursor::tracking(&p, true)?;
    let nodes = &p.graphs["demo"].nodes;
    cursor.visit(&nodes[0]);
    cursor.advance(&nodes[0])?;
    t["rounds"].as_array_mut().unwrap().push(json!({"round_id":"r2","state":"sealed","size":[32,32],"pending":false,"dropped":0,"trial_id":"t","parent_version":pin,"coverage":{"verified":true,"edges":cursor.coverage()},"outcome":{"verified":true,"version":pin,"trial_id":"t","segment":segment},"calls":[{"count":1,"source":"event_execute","reason":"graph_terminal","closed":true,"failed":false,"segment":segment}]}));
    t["rounds"][1]["binding"] = json!("f".repeat(64));
    let seal = |t: &Value| versions::put(dir, t, &trial::proof(&t["rounds"][1]));
    t["rounds"][1]["proof"] = json!(seal(&t)?);
    assert!(create(dir, &t, pin, "1.0.0").is_err());
    cursor.visit(&nodes[1]);
    t["rounds"][1]["coverage"]["edges"] = cursor.coverage();
    assert!(create(dir, &t, pin, "1.0.0").is_err());
    t["rounds"][1]["binding"] = json!("e".repeat(64));
    t["rounds"][1]["proof"] = json!(seal(&t)?);
    assert!(create(dir, &t, pin, "1.0.0").is_err());
    t["rounds"][1]["binding"] = json!("f".repeat(64));
    t["rounds"][1]["proof"] = json!(seal(&t)?);
    let c = create(dir, &t, pin, "1.0.0")?;
    assert_eq!(c["installed"], false);
    assert_eq!(reviewed(dir, &t, &c)?.graphs["demo"], graph);
    let ticket_path = dir.join(queue::id(&c["candidate"])?);
    assert!(Bundle::import(&ticket_path).is_err());
    let renamed = dir.join("renamed.smlpack");
    fs::copy(ticket_path, &renamed)?;
    assert!(Bundle::import(&renamed).is_err());
    let mut changed = c.clone();
    changed["version"] = json!("2.0.0");
    assert!(reviewed(dir, &t, &changed).is_err());
    fs::remove_file(dir.join(segment))?;
    assert!(reviewed(dir, &t, &c).is_err());
    assert!(create(dir, &t, pin, "1.0.0").is_err());
    Ok(())
}

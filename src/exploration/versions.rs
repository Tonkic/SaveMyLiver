use super::*;
use crate::bundle::{Bundle, Manifest};
use std::io::Write;

pub(super) fn put(dir: &Path, t: &Value, v: &Value) -> Result<String> {
    let bytes = serde_json::to_vec(v)?;
    let hash = ev::hash(&bytes);
    if dir.join(&hash).try_exists()? {
        store::read(dir, &json!(hash))?;
        return Ok(hash);
    }
    ensure!(
        bytes.len() <= 9 << 20
            && store::used(dir)? + bytes.len() as u64 + 4096 <= store::capacity(t)?,
        "version quota"
    );
    let mut f = tempfile::NamedTempFile::new_in(dir)?;
    f.write_all(&bytes)?;
    store::persist(dir, f)
}
fn object(dir: &Path, pin: &Value) -> Result<Value> {
    Ok(serde_json::from_slice(&store::read(dir, pin)?)?)
}
pub fn bundle(dir: &Path, t: &Value, pin: &Value) -> Result<Bundle> {
    let key = queue::id(pin)?;
    let meta = &t["versions"][key];
    ensure!(meta["version_digest"] == *pin, "unknown version");
    let raw = object(dir, pin)?;
    ensure!(
        raw["exploration_id"] == t["exploration_id"] && raw["pack"] == meta["pack"],
        "version mismatch"
    );
    let b = build(queue::id(&raw["pack"])?, &raw["graphs"])?;
    ensure!(b.program()?.digest == meta["digest"], "graph changed");
    Ok(b)
}
fn build(id: &str, graphs: &Value) -> Result<Bundle> {
    let b = Bundle {
        meta: Manifest {
            format: 1,
            id: id.into(),
            version: semver::Version::new(0, 0, 0),
        },
        graphs: serde_json::from_value(graphs.clone())?,
    };
    let p = b.program()?;
    ensure!(p.graphs[id].size.is_some(), "visual graph required");
    Ok(b)
}
fn round<'a>(t: &'a Value, r: &Value) -> Result<&'a Value> {
    t["rounds"]
        .as_array()
        .context("missing rounds")?
        .iter()
        .find(|v| {
            v["round_id"] == *r
                && v["state"] == "sealed"
                && v["pending"] == false
                && v["dropped"] == 0
        })
        .context("sealed round required")
}
fn draft(dir: &Path, t: &Value, a: &Value) -> Result<Value> {
    let r = round(t, &a["round_id"])?;
    let [lo, hi]: [u64; 2] = serde_json::from_value(a["range"].clone())?;
    ensure!(
        lo > 0 && hi >= lo && hi <= r["steps"].as_u64().context("missing steps")? && hi - lo < 256,
        "invalid evidence range"
    );
    let rows = summary::rows(dir, r, lo, hi)?;
    ensure!(
        rows.len() as u64 == hi - lo + 1
            && rows
                .iter()
                .enumerate()
                .all(|(i, v)| v["step_id"] == lo + i as u64),
        "evidence gap"
    );
    let regions: Vec<ev::Region> = serde_json::from_value(t["regions"].clone())?;
    let mut out = crate::demonstration::segment::draft(&r["size"], &regions, &rows)?;
    if out["graph"].is_object() {
        let record = json!({"schema":1,"exploration_id":t["exploration_id"],"round_id":a["round_id"],"range":a["range"],"graph":out["graph"]});
        out["draft_digest"] = json!(put(dir, t, &record)?);
    }
    out["revision"] = t["revision"].clone();
    Ok(out)
}
fn stage(provider: &impl Source, dir: &Path, t: &mut Value, a: &Value) -> Result<Value> {
    let parent = &a["parent_version"];
    let base = &a["base_pack"];
    let draft = &a["draft_digest"];
    ensure!(
        matches!(
            a["reason"].as_str(),
            Some(
                "verified_prefix"
                    | "repair"
                    | "extend"
                    | "branch"
                    | "anchor"
                    | "timing"
                    | "optimize"
                    | "manual"
            )
        ),
        "reason code required"
    );
    ensure!(parent.is_null() || base.is_null(), "one parent only");
    let mut source = a["round_id"].clone();
    let mut range = Value::Null;
    let mut graphs = json!({});
    let mut id = a["pack"].as_str().unwrap_or("demo-stage").to_owned();
    if !draft.is_null() {
        ensure!(
            a.get("graphs").is_none() && base.is_null() && parent.is_null() && source.is_null(),
            "draft must stand alone"
        );
        let d = object(dir, draft)?;
        ensure!(
            d["exploration_id"] == t["exploration_id"] && d["schema"] == 1,
            "wrong draft"
        );
        source = d["round_id"].clone();
        range = d["range"].clone();
        graphs[&id] = d["graph"].clone();
    }
    let r = round(t, &source)?;
    let mut original = Value::Null;
    if !parent.is_null() || !base.is_null() {
        let b = if !parent.is_null() {
            bundle(dir, t, parent)?
        } else {
            let b = provider.base(queue::id(base)?)?;
            ensure!(a["base_digest"] == b.program()?.digest, "base changed");
            b
        };
        id = b.meta.id;
        graphs = serde_json::to_value(b.graphs)?;
        original = graphs.clone();
    }
    ensure!(
        a.get("base_digest").is_some() != base.is_null() && a.get("pack").is_none_or(|p| p == &id),
        "wrong base or pack"
    );
    if let Some(changes) = a.get("graphs") {
        for (name, graph) in changes.as_object().context("expected graph map")? {
            graphs[name] = graph.clone();
        }
    }
    let b = build(&id, &graphs)?;
    let program = b.program()?;
    ensure!(
        json!(program.graphs[&id].size) == r["size"],
        "round size changed"
    );
    let mut changed = vec![];
    let mut warnings = vec![];
    for (name, g) in &program.graphs {
        warnings.extend(crate::event::audit(g).into_iter().take(8));
        for n in graphs[name]["nodes"].as_array().unwrap() {
            if !original[name]["nodes"]
                .as_array()
                .is_some_and(|old| old.contains(n))
            {
                changed.push(format!("{name}::{}", queue::id(&n["id"])?));
            }
        }
    }
    let raw = json!({"schema":1,"exploration_id":t["exploration_id"],"pack":id,"graphs":graphs,"parent":parent,"source":source,"range":range,"reason":a["reason"],"base_digest":a["base_digest"]});
    let pin = ev::hash(&serde_json::to_vec(&raw)?);
    if !t["versions"][&pin].is_null() {
        return Ok(t["versions"][&pin].clone());
    }
    revision(t, a)?;
    ensure!(
        t["versions"].as_object().is_none_or(|m| m.len() < 128),
        "version limit"
    );
    put(dir, t, &raw)?;
    let meta = json!({"pack":id,"version_digest":pin,"digest":program.digest,"dependencies":program.dependencies,"parent":parent,"round_id":source,"range":range,"reason":a["reason"],"changed":changed.iter().take(32).collect::<Vec<_>>(),"changed_count":changed.len(),"review_required":true,"input_authorized":false,"warnings":warnings.iter().take(16).collect::<Vec<_>>()});
    t["versions"][&pin] = meta.clone();
    t["testing"] = json!(pin);
    bump(t);
    store::save(dir, t)?;
    Ok(meta)
}
fn revision(t: &Value, a: &Value) -> Result<()> {
    ensure!(
        a["expected_revision"].is_u64() && a["expected_revision"] == t["revision"],
        "stale revision"
    );
    Ok(())
}
pub(super) fn run(provider: &impl Source, dir: &Path, t: &mut Value, a: &Value) -> Result<Value> {
    ensure!(
        now()? < t["expires"].as_u64().context("invalid expiry")?,
        "expired"
    );
    match a["action"].as_str() {
        Some("draft") => draft(dir, t, a),
        Some("stage") => stage(provider, dir, t, a),
        Some("checkout") => {
            revision(t, a)?;
            bundle(dir, t, &a["version_digest"])?;
            t["testing"] = a["version_digest"].clone();
            bump(t);
            store::save(dir, t)?;
            Ok(status(t, dir))
        }
        Some("compare") => super::compare::report(t, a),
        _ => summary::page(
            t["versions"]
                .as_object()
                .map(|m| m.values().cloned().collect())
                .unwrap_or_default(),
            a,
        ),
    }
}

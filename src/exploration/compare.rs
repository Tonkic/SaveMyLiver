use super::*;
// The scope, goal and authorized result ROI are immutable for one task.
fn trials<'a>(t: &'a Value, pin: &Value) -> impl Iterator<Item = &'a Value> {
    t["rounds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |r| {
            r["parent_version"] == *pin
                && !r["trial_id"].is_null()
                && matches!(r["state"].as_str(), Some("sealed" | "incomplete"))
        })
}
fn score(r: &Value) -> Option<u64> {
    if r["state"] != "sealed"
        || r["pending"] != false
        || r["dropped"] != 0
        || r["outcome"]["verified"] != true
    {
        return None;
    }
    r["outcome"]["value"].as_u64()
}
fn stats(t: &Value, pin: &Value) -> Value {
    let all = trials(t, pin).collect::<Vec<_>>();
    let valid = all.iter().filter(|r| score(r).is_some()).count();
    let stable = all.len() >= 3 && all.iter().rev().take(3).all(|r| score(r).is_some());
    let best = all
        .iter()
        .filter_map(|r| score(r).map(|v| (v, &r["outcome"])))
        .min_by_key(|p| p.0)
        .map(|p| p.1);
    json!({"version":pin,"trials":all.len(),"verified_scores":valid,"unscored":all.len()-valid,"stable":stable,"best":best,"last":all.last().map(|r|&r["outcome"])})
}
pub fn update(t: &mut Value, i: usize) {
    let r = &t["rounds"][i];
    let pin = r["parent_version"].clone();
    if pin.is_null() || r["trial_id"].is_null() {
        return;
    }
    let stat = stats(t, &pin);
    let best = &stat["best"];
    if let Some(value) = best["value"].as_u64()
        && t["best_observed"]["value"]
            .as_u64()
            .is_none_or(|old| value < old)
    {
        t["best_observed"] = best.clone();
    }
    let mut stable = Value::Null;
    for key in t["versions"].as_object().into_iter().flat_map(|m| m.keys()) {
        let s = stats(t, &json!(key));
        if s["stable"] == true
            && s["best"]["value"].as_u64() < Some(stable["value"].as_u64().unwrap_or(u64::MAX))
        {
            stable = s["best"].clone();
        }
    }
    t["stable"] = stable;
}
pub fn report(t: &Value, a: &Value) -> Result<Value> {
    let mut out = json!({"scope":t["scope"],"goal":t["goal"],"best_observed":t["best_observed"],"stable":t["stable"],"input_authorized":false});
    for side in ["left", "right"] {
        let meta = &t["versions"][queue::id(&a[side])?];
        ensure!(meta.is_object(), "unknown version");
        out[side] = stats(t, &a[side]);
        out[side]["changed"] = meta["changed"].clone();
    }
    out["comparable"] = json!(out["left"]["best"].is_object() && out["right"]["best"].is_object());
    Ok(out)
}

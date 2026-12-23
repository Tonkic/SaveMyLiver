//! Stepwise observation only: the caller describes intent, never injects input.
use super::*;

pub(super) fn map_region(args: &Value, size: [u32; 2]) -> Result<[u32; 4]> {
    let mut r: [u32; 4] = serde_json::from_value(args["region"].clone())?;
    if let Some(base) = args.get("base_size") {
        let base: [u32; 2] = serde_json::from_value(base.clone())?;
        ensure!(
            args.get("mask").is_none() && args.get("search_region").is_none(),
            "use native mask/search coordinates"
        );
        for i in 0..2 {
            let b = base[i];
            let end = r[i].saturating_add(r[i + 2]);
            ensure!(
                (8..=8192).contains(&b) && end <= b,
                "outside reference size"
            );
            let map = |x: u32| (x * size[i] + b / 2) / b;
            r[i] = map(r[i]);
            r[i + 2] = map(end) - r[i];
        }
    }
    Ok(r)
}
fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

pub(super) fn locate(v: &mut Value, x: u32, y: u32, size: [u32; 2]) {
    let norm = (size[0] > 0 && size[1] > 0).then(|| (f64::from(size[0]), f64::from(size[1])));
    if let Some(boxes) = v["boxes"].as_array_mut() {
        for word in boxes {
            let r = &word["rect"];
            let wx = x as f64 + r[0].as_f64().unwrap_or_default();
            let wy = y as f64 + r[1].as_f64().unwrap_or_default();
            let w = r[2].as_f64().unwrap_or_default();
            let h = r[3].as_f64().unwrap_or_default();
            word["window_rect"] = json!([wx, wy, r[2], r[3]]);
            if let Some((fw, fh)) = norm {
                word["norm_rect"] = json!([
                    round4(wx / fw),
                    round4(wy / fh),
                    round4(w / fw),
                    round4(h / fh)
                ]);
                word["norm_center"] =
                    json!([round4((wx + w / 2.0) / fw), round4((wy + h / 2.0) / fh)]);
            }
        }
    }
    if let Some(lines) = v["lines"].as_array_mut() {
        for line in lines {
            let r = &line["rect"];
            let wx = x as f64 + r[0].as_f64().unwrap_or_default();
            let wy = y as f64 + r[1].as_f64().unwrap_or_default();
            let w = r[2].as_f64().unwrap_or_default();
            let h = r[3].as_f64().unwrap_or_default();
            line["window_rect"] = json!([wx, wy, w, h]);
            line["center"] = json!([
                (wx + w / 2.0).round().max(0.0) as u32,
                (wy + h / 2.0).round().max(0.0) as u32
            ]);
            if let Some((fw, fh)) = norm {
                line["norm_rect"] = json!([
                    round4(wx / fw),
                    round4(wy / fh),
                    round4(w / fw),
                    round4(h / fh)
                ]);
                line["norm_center"] =
                    json!([round4((wx + w / 2.0) / fw), round4((wy + h / 2.0) / fh)]);
            }
        }
    }
}

pub(super) fn sample(api: &Local, t: &Target, args: &Value) -> Result<Value> {
    let r = map_region(args, t.size)?;
    ensure!(
        (8..=512).contains(&r[2]) && (8..=512).contains(&r[3]),
        "invalid recording region"
    );
    frames::with_source(api, t, false, r, |s| {
        let frames = (0..4)
            .map(|_| s.next().map(|f| f.pixels))
            .collect::<Result<Vec<_>>>()?;
        let selected = crate::analysis::analyze(&frames, None)?["selected"].clone();
        append(args, &t.alias, t.size, r, selected)
    })
}
fn append(
    args: &Value,
    target_alias: &str,
    size: [u32; 2],
    region: [u32; 4],
    mut node: Value,
) -> Result<Value> {
    ensure!(node["sha256"].is_string(), "no stable anchor");
    let mut nodes = vec![];
    if let Some(d) = args.get("draft") {
        ensure!(
            d["target"] == target_alias && d["size"] == json!(size),
            "recording target changed"
        );
        nodes = d["nodes"].as_array().context("invalid draft")?.clone();
        ensure!(
            nodes.len() <= 32
                && nodes
                    .iter()
                    .enumerate()
                    .all(|(i, n)| n["id"] == format!("s{i}")
                        && matches!(n["skill"].as_str(), Some("wait" | "click"))
                        && n["next"] == json!([format!("s{}", i + 1)])
                        && n.get("call").is_none()),
            "invalid recording chain"
        );
    }
    ensure!(
        !nodes
            .iter()
            .any(|n| n["region"] == json!(region) && n["sha256"] == node["sha256"]),
        "duplicate state; choose another region"
    );
    node.as_object_mut()
        .unwrap()
        .retain(|k, _| matches!(k.as_str(), "sha256" | "mask" | "white_text" | "template"));
    let i = nodes.len();
    node["id"] = json!(format!("s{i}"));
    node["region"] = json!(region);
    node["next"] = json!([]);
    let action = args["action"].as_str().unwrap_or("finish");
    let pending = matches!(action, "click" | "wait");
    ensure!(
        action == "finish" || pending || matches!(action, "click_handoff" | "key_handoff"),
        "invalid action"
    );
    if action != "finish" {
        ensure!(i < 32, "recording budget");
        node["skill"] = json!(action);
    }
    if action.starts_with("click") {
        let [x, y]: [u32; 2] = serde_json::from_value(args["click"].clone())?;
        ensure!(
            (region[0]..region[0] + region[2]).contains(&x)
                && (region[1]..region[1] + region[3]).contains(&y),
            "click outside sampled region"
        );
        node["click"] = json!([x, y]);
    }
    if action == "key_handoff" {
        node["key"] = args["key"].clone();
    }
    if pending {
        node["next"] = json!([format!("s{}", i + 1)]);
    }
    nodes.push(node);
    let mut graph = json!({"entry":"s0","budget":nodes.len().min(32),"size":size,"nodes":nodes});
    if pending {
        graph["nodes"][i]["next"] = json!(["s0"]);
    }
    ensure!(
        serde_json::to_vec(&graph)?.len() < 262144,
        "draft too large"
    );
    let (parsed, digest) = crate::event::validate(&graph)?;
    let warnings = crate::event::audit(&parsed);
    let mut out = if pending {
        json!({"draft":{"target":target_alias,"size":size,"nodes":nodes},"input_authorized":false})
    } else {
        json!({"graph":graph,"digest":digest,"review_required":true,"input_authorized":false})
    };
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    Ok(out)
}

#[test]
fn record_and_map() -> Result<()> {
    let args = json!({"target":"test","region":[1,2,8,8],"base_size":[32,32],"action":"click","click":[4,5]});
    let size = [64, 64];
    let r = map_region(&args, size)?;
    assert_eq!(r, [2, 4, 16, 16]);
    let a = append(&args, "test", size, r, json!({"sha256":"a".repeat(64)}))?;
    let b = append(
        &json!({"target":"test","draft":a["draft"]}),
        "test",
        size,
        r,
        json!({"sha256":"b".repeat(64)}),
    )?;
    assert_eq!(b["graph"]["nodes"][0]["next"], json!(["s1"]));
    assert_eq!(b["input_authorized"], false);
    let mut words = json!({"boxes":[{"rect":[2.5,4,6,8]}],"lines":[{"rect":[10,20,20,10]}]});
    locate(&mut words, 10, 20, [100, 100]);
    assert_eq!(words["boxes"][0]["window_rect"], json!([12.5, 24.0, 6, 8]));
    assert_eq!(
        words["boxes"][0]["norm_rect"],
        json!([0.125, 0.24, 0.06, 0.08])
    );
    assert_eq!(words["boxes"][0]["norm_center"], json!([0.155, 0.28]));
    assert_eq!(words["lines"][0]["norm_rect"], json!([0.2, 0.4, 0.2, 0.1]));
    assert_eq!(words["lines"][0]["norm_center"], json!([0.3, 0.45]));
    for (target, action, hash) in [
        ("other", "finish", "b"),
        ("test", "finish", "a"),
        ("test", "invalid", "b"),
    ] {
        assert!(
            append(
                &json!({"target":target,"action":action,"draft":a["draft"]}),
                target,
                size,
                r,
                json!({"sha256":hash.repeat(64)})
            )
            .is_err()
        );
    }
    assert!(map_region(&json!({"region":[24,24,9,9],"base_size":[32,32]}), size).is_err());
    Ok(())
}

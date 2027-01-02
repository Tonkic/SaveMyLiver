//! Client-space transforms shared by observation, recording and navigation. No transport.
use anyhow::{Result, ensure};
use serde_json::{Value, json};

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

pub(crate) fn scale_minimap_spec(
    spec: &mut crate::recognition::MinimapHeadingSpec,
    base_val: &Value,
    frame_size: [u32; 2],
) -> Result<()> {
    let base: [u32; 2] = serde_json::from_value(base_val.clone())?;
    ensure!(
        (8..=8192).contains(&base[0]) && (8..=8192).contains(&base[1]),
        "invalid base_size"
    );
    let sx = f64::from(frame_size[0]) / f64::from(base[0]);
    let sy = f64::from(frame_size[1]) / f64::from(base[1]);
    let sr = sx.min(sy);
    spec.region = map_region(
        &json!({"region": spec.region, "base_size": base_val}),
        frame_size,
    )?;
    if let Some([cx, cy]) = spec.center {
        spec.center = Some([cx * sx, cy * sy]);
    }
    spec.inner_radius *= sr;
    if let Some(r) = spec.outer_radius {
        spec.outer_radius = Some(r * sr);
    }
    spec.target_min_radius *= sr;
    if let Some(r) = spec.target_max_radius {
        spec.target_max_radius = Some(r * sr);
    }
    if let Some(tb) = &mut spec.target_blob {
        if let Some(r) = tb.search_region {
            tb.search_region = Some(map_region(
                &json!({"region": r, "base_size": base_val}),
                frame_size,
            )?);
        }
        if let Some([rx, ry]) = tb.reference_point {
            tb.reference_point = Some([rx * sx, ry * sy]);
        }
    }
    Ok(())
}

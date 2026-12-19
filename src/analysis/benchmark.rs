use super::*;
use crate::{recognition, window};

pub(super) fn evaluate(
    frames: &[RgbImage],
    language: Option<&str>,
    stable: &[Value],
) -> ([u32; 4], Vec<Value>, Value) {
    let (width, height) = frames[0].dimensions();
    let probe = if width <= 512 && height <= 512 {
        [0, 0, width, height]
    } else {
        let [x, y, w, h] = stable
            .iter()
            .filter_map(|s| serde_json::from_value::<[u32; 4]>(s["region"].clone()).ok())
            .max_by_key(|&[x, y, w, h]| {
                let mut lo = 255;
                let mut hi = 0;
                for j in (y..y + h.min(128)).step_by(3) {
                    for i in (x..x + w.min(128)).step_by(3) {
                        let p = luma(frames[0].get_pixel(i, j).0);
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
                hi - lo
            })
            .unwrap_or([0, 0, width, height]);
        [
            x.min(width - 8),
            y.min(height - 8),
            w.clamp(8, 128),
            h.clamp(8, 128),
        ]
    };
    let crops: Vec<_> = frames
        .iter()
        .map(|img| {
            image::imageops::crop_imm(img, probe[0], probe[1], probe[2], probe[3]).to_image()
        })
        .collect();
    let first = &crops[0];
    let (w, h) = first.dimensions();
    let region = [0, 0, w, h];
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (x, y, p) in first.enumerate_pixels() {
        if crops[1..].iter().any(|f| f.get_pixel(x, y) != p) {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    let mask = if right > left {
        Some([left, top, right - left, bottom - top])
    } else {
        None
    };
    let mut methods = vec![];
    let mut selected = Value::Null;
    for method in ["rgb", "white_text", "template", "ocr"] {
        let started = std::time::Instant::now();
        let mut hits = 0;
        let mut sample = Value::Null;
        let mut failure = None;
        for other in &crops[1..] {
            let trial = (|| -> Result<Value> {
                match method {
                    "template" => recognition::observe(first, other, None),
                    "ocr" => recognition::observe(
                        first,
                        other,
                        Some((
                            language
                                .ok_or_else(|| anyhow::anyhow!("ocr_language not requested"))?,
                            false,
                        )),
                    ),
                    _ => {
                        let white = method == "white_text";
                        let mask = if white { None } else { mask };
                        let hash = window::anchor(first, region, white, mask)?;
                        ensure!(
                            hash.is_some() && hash == window::anchor(other, region, white, mask)?,
                            "unstable or low contrast"
                        );
                        let mut v = json!({"sha256":hash,"white_text":white});
                        if mask.is_some() {
                            v["mask"] = json!(mask);
                        }
                        Ok(v)
                    }
                }
            })();
            match trial {
                Ok(v) => {
                    if hits == 0 {
                        sample = v;
                    }
                    hits += 1
                }
                Err(e) => failure = Some(e.to_string()),
            }
        }
        let eligible = hits == frames.len() - 1;
        methods.push(json!({"method":method,"eligible":eligible,"score":hits as f64/(frames.len()-1) as f64,"elapsed_us":started.elapsed().as_micros(),"failure":failure}));
        if eligible && selected.is_null() {
            sample["method"] = json!(method);
            selected = sample;
        }
    }
    (probe, methods, selected)
}

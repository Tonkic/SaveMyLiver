//! Images are only produced on explicit observation requests, never stored in the run journal.
use crate::{frames, window::Target, yomori::Local};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ImageEncoder,
    codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder},
    imageops::FilterType,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Cursor;

pub fn capture(api: &Local, t: &Target, args: &Value) -> Result<Value> {
    let [width, height] = t.size;
    let region = if let Some(v) = args.get("region") {
        let r: [u32; 4] = serde_json::from_value(v.clone())?;
        ensure!(
            (1..=4096).contains(&r[2]) && (1..=4096).contains(&r[3]),
            "crop must be 1..4096 pixels per side"
        );
        r
    } else {
        [0, 0, width, height]
    };
    frames::with_source(api, t, false, region, |s| {
        let mut frame = s.next()?;
        let mut changes = Value::Null;
        let mut suppress = false;
        if let Some(raw) = args.get("filter") {
            let filter: Filter = serde_json::from_value(raw.clone())?;
            let mut samples = vec![measure(&frame.pixels, &filter)?];
            for _ in 0..2 {
                frame = s.next()?;
                samples.push(measure(&frame.pixels, &filter)?);
            }
            (suppress, changes) = filter.compare(&samples)?;
        }
        let mut debug = Value::Null;
        if args["auto_annotate"] == true {
            let run = crate::monitor::latest(&t.alias)?;
            debug = json!({"run_id":run["id"],"focus":run["focus"],"diagnosis":run["diagnosis"]});
            frame.pixels = overlay(frame.pixels, &run["focus"], region)?;
        }
        let mut image = DynamicImage::ImageRgb8(frame.pixels);
        if args["annotate"] == true {
            let regions: Vec<[u32; 4]> = args
                .get("annotations")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default();
            let point = args
                .get("point")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?;
            ensure!(regions.len() <= 64, "too many annotations");
            image = DynamicImage::ImageRgb8(crate::analysis::annotate(
                image.to_rgb8(),
                &regions,
                point,
            )?);
        }
        if args.get("region").is_none()
            && args["full_resolution"] != true
            && (width > 960 || height > 540)
        {
            let (nw, nh) = fit_within(image.width(), image.height(), 960, 540);
            image = DynamicImage::ImageRgb8(image::imageops::resize(
                &image.to_rgb8(),
                nw,
                nh,
                FilterType::Triangle,
            ));
        }
        let rgb = image.to_rgb8();
        let mut bytes = Cursor::new(Vec::new());
        PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, PngFilterType::Sub)
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )?;
        let hash = format!("{:x}", Sha256::digest(bytes.get_ref()));
        let change_digest = crate::analysis::digest(&rgb);
        let unchanged = suppress
            || args["if_changed_since"] == hash
            || args["if_changed_since"] == change_digest;
        let mut out = json!({"input_authorized":false,"transport":s.transport_name(),"target":t.alias,"channel_id":t.channel_id,"process_exe":t.process_exe,"captured_at_ms":frame.meta["capturedAtMs"],"window_size":t.size,"client_origin":t.client_origin,"region":region,"image_size":[rgb.width(),rgb.height()],"image_digest":hash,"change_digest":change_digest,"unchanged":unchanged});
        out["filter"] = changes;
        out["debug"] = debug;
        if !unchanged {
            out["image"] = json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(bytes.get_ref())});
        }
        Ok(out)
    })
}
fn fit_within(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w <= max_w && h <= max_h {
        return (w.max(1), h.max(1));
    }
    let scale = (f64::from(max_w) / f64::from(w)).min(f64::from(max_h) / f64::from(h));
    (
        ((f64::from(w) * scale).round() as u32).clamp(1, max_w),
        ((f64::from(h) * scale).round() as u32).clamp(1, max_h),
    )
}

pub fn content(mut v: Value) -> Value {
    let image = v.as_object_mut().and_then(|m| m.remove("image"));
    let mut content = vec![json!({"type":"text","text":v.to_string()})];
    if let Some(item) = image {
        content.push(item);
    }
    json!({"content":content,"structuredContent":v})
}

pub fn overlay(
    image: image::RgbImage,
    focus: &Value,
    [x, y, w, h]: [u32; 4],
) -> Result<image::RgbImage> {
    ensure!(
        w > 0 && h > 0 && w <= 8192 && h <= 8192,
        "invalid overlay area"
    );
    let (iw, ih) = image.dimensions();
    ensure!(iw > 0 && ih > 0, "invalid overlay image");
    let map = |a: u32, b: u32| {
        [
            (((u64::from(a.saturating_sub(x).min(w)) * u64::from(iw)) / u64::from(w)) as u32)
                .min(iw - 1),
            (((u64::from(b.saturating_sub(y).min(h)) * u64::from(ih)) / u64::from(h)) as u32)
                .min(ih - 1),
        ]
    };
    let mut regions = vec![];
    for r in std::iter::once(&focus["region"])
        .chain(focus["anchors"].as_array().into_iter().flatten().take(3))
    {
        if let Ok([a, b, c, d]) = serde_json::from_value::<[u32; 4]>(r.clone()) {
            let [l, t] = map(a, b);
            let [right, bottom] = map(
                a.saturating_add(c).saturating_sub(1),
                b.saturating_add(d).saturating_sub(1),
            );
            if right > l && bottom > t {
                regions.push([l, t, right - l + 1, bottom - t + 1]);
            }
        }
    }
    let point = serde_json::from_value::<[u32; 2]>(focus["point"].clone())
        .ok()
        .filter(|[a, b]| {
            a.checked_sub(x).is_some_and(|v| v < w) && b.checked_sub(y).is_some_and(|v| v < h)
        })
        .map(|[a, b]| map(a, b));
    crate::analysis::annotate(image, &regions, point)
}

#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Filter {
    baseline: Option<Vec<u8>>,
    threshold: Option<f64>,
    ignore: Vec<[u32; 4]>,
}
fn measure(image: &image::RgbImage, f: &Filter) -> Result<Vec<u8>> {
    ensure!(f.ignore.len() <= 48, "too many exclusions");
    let mut thumb = image::imageops::resize(image, 64, 36, image::imageops::FilterType::Triangle);
    for &[x, y, w, h] in &f.ignore {
        ensure!(
            w > 0
                && h > 0
                && x.saturating_add(w) <= image.width()
                && y.saturating_add(h) <= image.height(),
            "invalid exclusion"
        );
        for j in y * 36 / image.height()..((y + h) * 36).div_ceil(image.height()) {
            for i in x * 64 / image.width()..((x + w) * 64).div_ceil(image.width()) {
                thumb.put_pixel(i, j, image::Rgb([0; 3]));
            }
        }
    }
    Ok(crate::analysis::signature(&thumb))
}
impl Filter {
    fn compare(&self, samples: &[Vec<u8>]) -> Result<(bool, Value)> {
        let threshold = self.threshold.unwrap_or(0.01);
        ensure!((0.0..=0.25).contains(&threshold), "invalid threshold");
        let Some(base) = &self.baseline else {
            return Ok((false, json!({"baseline":samples.last()})));
        };
        ensure!(base.len() == 48, "expected 48 baseline cells");
        let scores: Vec<_> = samples
            .iter()
            .map(|s| {
                s.iter()
                    .zip(base)
                    .map(|(a, b)| a.abs_diff(*b) as f64)
                    .sum::<f64>()
                    / (255.0 * 48.0)
            })
            .collect();
        let suppress = scores.iter().rev().take(2).any(|&v| v <= threshold);
        Ok((
            suppress,
            json!({"scores":scores,"baseline":if suppress{Some(base)}else{samples.last()},"suppressed":suppress}),
        ))
    }
}
#[test]
fn transient_change_is_filtered() {
    let mut image = image::RgbImage::new(64, 36);
    image.put_pixel(63, 35, image::Rgb([255; 3]));
    let ignored = Filter {
        ignore: vec![[62, 34, 2, 2]],
        ..Default::default()
    };
    assert_eq!(measure(&image, &ignored).unwrap(), vec![0; 48]);
    let a = vec![0; 48];
    let b = vec![150; 48];
    let f = Filter {
        baseline: Some(a.clone()),
        ..Default::default()
    };
    assert!(f.compare(&[a.clone(), b.clone(), a.clone()]).unwrap().0);
    assert!(!f.compare(&[a, b.clone(), b]).unwrap().0);
}

//! Waiting never requests a control frame. An expired sample cannot replace
//! the last completed observation, and an image never triggers another read.
use super::{
    observe::{Ocr, blob_area, validate_anchor},
    *,
};
use crate::{
    anchors,
    recognition::{self, ColorBlobSpec},
};
use std::time::{Duration, Instant};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Wait {
    until: String,
    region: Option<Area>,
    base_size: Option<Size>,
    timeout_secs: Option<u64>,
    poll_ms: Option<u64>,
    confirm_frames: Option<u32>,
    min_luma: Option<f64>,
    allow_black: bool,
    threshold: Option<f64>,
    since_digest: Option<String>,
    sha256: Option<String>,
    white_text: bool,
    mask: Option<Area>,
    color_blob: Option<ColorBlobSpec>,
    ocr_language: Option<String>,
    ocr_engine: Option<Value>,
    ocr_scale: Option<Value>,
    ocr_text: Option<String>,
    ocr_texts: Option<Vec<String>>,
    include_image: bool,
}

fn diff(a: &RgbImage, b: &RgbImage) -> f64 {
    let sum: u64 = a
        .as_raw()
        .iter()
        .zip(b.as_raw())
        .map(|(x, y)| u64::from(x.abs_diff(*y)))
        .sum();
    sum as f64 / (a.as_raw().len() as f64 * 255.0)
}

pub(super) fn run(
    mut options: Value,
    next: &mut Read<'_>,
    stopped: &dyn Fn() -> Result<bool>,
) -> Result<Value> {
    let mut image = json!({});
    let fields = options.as_object_mut().context("wait options required")?;
    for key in [
        "format",
        "quality",
        "max_width",
        "full_resolution",
        "exclude_cursor",
    ] {
        if let Some(v) = fields.remove(key) {
            image[key] = v;
        }
    }
    let encoding = Encoding::parse(&image)?;
    let mut opts: Wait = serde_json::from_value(options)?;
    let mode = opts.until.as_str();
    let seconds = opts.timeout_secs.unwrap_or(15);
    let poll = opts.poll_ms.unwrap_or(150);
    let needed = opts.confirm_frames.unwrap_or(2);
    let min_luma = opts.min_luma.unwrap_or(18.0);
    let threshold = opts
        .threshold
        .unwrap_or(if mode == "changed" { 0.02 } else { 0.008 });
    ensure!(
        (1..=600).contains(&seconds)
            && (50..=15000).contains(&poll)
            && (2..=4).contains(&needed)
            && (0.0..=255.0).contains(&min_luma)
            && (0.0005..=0.5).contains(&threshold),
        "invalid native wait budget or threshold (requires 2..4 confirmations)"
    );
    ensure!(
        matches!(
            mode,
            "not_black" | "stable" | "changed" | "anchor" | "color_blob" | "ocr_contains"
        ) && (mode == "color_blob") == opts.color_blob.is_some()
            && (mode == "anchor") == opts.sha256.is_some()
            && opts
                .sha256
                .as_ref()
                .is_none_or(|s| opts.region.is_some() && crate::queue::digest(&json!(s)))
            && opts
                .since_digest
                .as_ref()
                .is_none_or(|s| mode == "changed" && crate::queue::digest(&json!(s)))
            && (opts.mask.is_none() || (mode == "anchor" && opts.base_size.is_none()))
            && (!opts.white_text || matches!(mode, "anchor" | "ocr_contains")),
        "invalid native wait condition"
    );
    let ocr = if mode == "ocr_contains" {
        let spec = Ocr::parse(
            opts.ocr_language,
            opts.ocr_engine.as_ref(),
            opts.ocr_scale.as_ref(),
            opts.ocr_text,
            opts.ocr_texts,
        )?;
        ensure!(!spec.queries.is_empty(), "OCR text required");
        Some(spec)
    } else {
        ensure!(
            opts.ocr_language.is_none()
                && opts.ocr_engine.is_none()
                && opts.ocr_scale.is_none()
                && opts.ocr_text.is_none()
                && opts.ocr_texts.is_none(),
            "unexpected OCR condition"
        );
        None
    };
    let started = Instant::now();
    let deadline = started + Duration::from_secs(seconds);
    let mut frames = 0;
    let mut streak = 0;
    let mut centroid: Option<[f64; 2]> = None;
    let mut last = None;
    let mut previous = None;
    let mut baseline = None;
    let mut since = opts.since_digest;
    let mut out = json!({"until":mode});
    let reason = 'wait: loop {
        if stopped()? {
            break "stopped";
        }
        if Instant::now() >= deadline {
            break "timeout";
        }
        let frame = next()?;
        frames += 1;
        if stopped()? {
            break "stopped";
        }
        if Instant::now() >= deadline {
            break "timeout";
        }
        let size: Size = frame.pixels.dimensions().into();
        let area = if let Some(spec) = opts.color_blob.as_mut() {
            if frames == 1 {
                blob_area(spec, opts.region, opts.base_size, size)?
            } else {
                spec.validate(size)?
            }
        } else {
            checked(opts.region, opts.base_size, size)?
        };
        let [x, y, w, h] = area;
        let pixels = crop(&frame.pixels, area);
        let mean = luma(&pixels);
        let digest = crate::analysis::digest(&pixels);
        let visible = opts.allow_black || mean >= min_luma;
        let mut detail = Value::Null;
        let hit = match mode {
            "not_black" => mean >= min_luma,
            "stable" => previous.as_ref().is_some_and(|prev| {
                let delta = diff(prev, &pixels);
                detail = json!({"frame_diff":delta,"threshold":threshold});
                visible && delta <= threshold
            }),
            "changed" => {
                if let Some(original) = &since {
                    let delta = baseline.as_ref().map(|p| diff(p, &pixels));
                    detail = json!({"frame_diff":delta,"digest_changed":original != &digest});
                    visible && (original != &digest || delta.is_some_and(|d| d >= threshold))
                } else {
                    since = Some(digest.clone());
                    baseline = Some(pixels.clone());
                    false
                }
            }
            "anchor" => {
                validate_anchor(area, opts.white_text, opts.mask)?;
                anchors::anchor(&pixels, [0, 0, w, h], opts.white_text, opts.mask)? == opts.sha256
            }
            "color_blob" => {
                let spec = opts.color_blob.as_ref().context("missing color_blob")?;
                let found = recognition::find_color_blob(&pixels, spec, [0, 0, w, h], [x, y])?;
                if let Some(blob) = found.blob {
                    if let Some([cx, cy]) = centroid.replace(blob.centroid)
                        && (cx - blob.centroid[0]).hypot(cy - blob.centroid[1]) > spec.max_drift_px
                    {
                        streak = 0;
                    }
                    detail =
                        json!({"centroid":blob.centroid,"area":blob.area,"region":blob.region});
                    true
                } else {
                    false
                }
            }
            "ocr_contains" => {
                let spec = ocr.as_ref().context("missing OCR")?;
                spec.validate(area, opts.white_text)?;
                let found = recognition::ocr_contains_in_frame(
                    &pixels,
                    &spec.language,
                    opts.white_text,
                    [x, y],
                    Some(size),
                    &spec.queries,
                    spec.scale,
                    spec.engine,
                )?;
                detail = found.unwrap_or_default();
                if streak > 0
                    && (out["detail"]["query"] != detail["query"]
                        || out["detail"]["ocr_engine_used"] != detail["ocr_engine_used"])
                {
                    streak = 0;
                }
                !detail.is_null()
            }
            _ => unreachable!(),
        };
        if stopped()? {
            break "stopped";
        }
        if Instant::now() >= deadline {
            break "timeout";
        }
        out = json!({"until":mode,"window_size":size,"capture_area":area,"detail":detail,
            "change_digest":digest,"mean_luma":(mean*100.0).round()/100.0});
        if mode == "stable" {
            previous = Some(pixels);
        }
        if opts.include_image {
            last = Some(frame);
        }
        streak = if hit { streak + 1 } else { 0 };
        if streak >= needed {
            break "matched";
        }
        let wake = deadline.min(Instant::now() + Duration::from_millis(poll));
        while let Some(left) = wake.checked_duration_since(Instant::now()) {
            if stopped()? {
                break 'wait "stopped";
            }
            std::thread::sleep(left.min(Duration::from_millis(250)));
        }
    };
    out["frames"] = json!(frames);
    out["matched"] = json!(reason == "matched");
    out["reason"] = json!(reason);
    out["elapsed_ms"] = json!(started.elapsed().as_millis());
    if let Some(frame) = last {
        let (w, h) = frame.pixels.dimensions();
        let mut shot = encoding.image(frame, [0, 0, w, h], false)?;
        out["image"] = shot
            .as_object_mut()
            .and_then(|o| o.remove("image"))
            .context("missing wait image")?;
        shot["transport"] = json!("d3d11");
        out["capture"] = shot;
    }
    Ok(out)
}

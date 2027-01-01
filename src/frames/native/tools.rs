//! Read-only tool adapter. `vision` and `window` consume frames, so this
//! module uses only the pure recognition/analysis layers and the image codec.
use crate::frames::Frame;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    ImageEncoder, RgbImage,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

mod observe;
mod wait;

type Area = [u32; 4];
type Size = [u32; 2];
type Read<'a> = dyn FnMut() -> Result<Frame> + 'a;

pub(super) fn run(
    name: &str,
    args: &Value,
    mut read: impl FnMut() -> Result<Frame>,
    stopped: impl Fn() -> Result<bool>,
) -> Result<Value> {
    let mut options = args
        .as_object()
        .context("expected native tool arguments")?
        .clone();
    for key in ["session", "process_exe", "backend", "transport"] {
        options.remove(key);
    }
    if let Some(connect) = options.remove("auto_connect") {
        ensure!(connect == false, "native automatic connection unsupported");
    }
    let mut identity = None;
    let mut last = 0;
    let mut next = || {
        ensure!(!stopped()?, "STOP");
        let frame = read()?;
        let m = &frame.meta;
        let current = (&m["session"], &m["target"]);
        let seq = m["sourceSeq"]
            .as_u64()
            .context("native frame time missing")?;
        let size: Size = frame.pixels.dimensions().into();
        ensure!(
            seq > last
                && m["forInput"] == false
                && m["transport"] == "d3d11"
                && current.0.is_object()
                && current.1["size"] == json!(size),
            "invalid observation frame"
        );
        let original = identity.get_or_insert_with(|| (current.0.clone(), current.1.clone()));
        ensure!(
            current == (&original.0, &original.1),
            "native window changed"
        );
        last = seq;
        Ok(frame)
    };
    let options = Value::Object(options);
    let mut result = match name {
        "game_view" => {
            let opts = Encoding::parse(&options)?;
            let area = options
                .get("region")
                .map(|v| serde_json::from_value::<Area>(v.clone()))
                .transpose()?;
            let frame = next()?;
            let size = frame.pixels.dimensions().into();
            let region = checked(area, None, size)?;
            ensure!(
                area.is_none() || (region[2] <= 4096 && region[3] <= 4096),
                "crop too large"
            );
            opts.image(frame, region, area.is_some())?
        }
        "game_observe" => observe::run(options, &mut next)?,
        "game_wait" => wait::run(options, &mut next, &stopped)?,
        _ => anyhow::bail!("unsupported native observation tool"),
    };
    if name != "game_wait" {
        ensure!(!stopped()?, "STOP");
    }
    if last > 0 {
        result["transport"] = json!("d3d11");
    }
    result["input_authorized"] = json!(false);
    Ok(result)
}

fn checked(area: Option<Area>, base: Option<Size>, size: Size) -> Result<Area> {
    ensure!(
        base.is_none() || area.is_some(),
        "base_size requires region"
    );
    let mut r = area.unwrap_or([0, 0, size[0], size[1]]);
    for i in 0..2 {
        let end = r[i].checked_add(r[i + 2]).context("region overflow")?;
        if let Some(base) = base {
            let b = base[i];
            ensure!(
                (8..=8192).contains(&b) && end <= b,
                "region outside base_size"
            );
            let map = |x: u32| (x * size[i] + b / 2) / b;
            r[i] = map(r[i]);
            r[i + 2] = map(end) - r[i];
        } else {
            ensure!(end <= size[i], "region outside native client");
        }
        ensure!(r[i + 2] > 0, "empty region");
    }
    Ok(r)
}

fn crop(image: &RgbImage, [x, y, w, h]: Area) -> RgbImage {
    imageops::crop_imm(image, x, y, w, h).to_image()
}

fn luma(image: &RgbImage) -> f64 {
    let stride = if image.width() * image.height() > 250_000 {
        2
    } else {
        1
    };
    let mut sum = 0.0;
    let mut count = 0u32;
    for row in image.rows().step_by(stride) {
        for p in row.step_by(stride) {
            sum += 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]);
            count += 1;
        }
    }
    sum / f64::from(count)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Encoding {
    format: Option<String>,
    quality: Option<u8>,
    max_width: Option<u32>,
    #[serde(default)]
    full_resolution: bool,
    if_changed_since: Option<String>,
}

impl Encoding {
    fn parse(options: &Value) -> Result<Self> {
        let mut fields = options
            .as_object()
            .context("image options required")?
            .clone();
        fields.remove("region");
        if let Some(exclude) = fields.remove("exclude_cursor") {
            ensure!(exclude.is_boolean(), "invalid exclude_cursor");
        }
        let opts: Self = serde_json::from_value(Value::Object(fields))?;
        ensure!(
            matches!(opts.format.as_deref(), None | Some("png" | "jpeg"))
                && (30..=95).contains(&opts.quality.unwrap_or(75))
                && (160..=3840).contains(&opts.max_width.unwrap_or(960))
                && opts
                    .if_changed_since
                    .as_ref()
                    .is_none_or(|v| crate::queue::digest(&json!(v))),
            "invalid native image options"
        );
        Ok(opts)
    }

    fn image(&self, frame: Frame, region: Area, explicit: bool) -> Result<Value> {
        let (w, h) = frame.pixels.dimensions();
        let mut rgb = if region == [0, 0, w, h] {
            frame.pixels
        } else {
            crop(&frame.pixels, region)
        };
        let mean = luma(&rgb);
        let (width, height) = rgb.dimensions();
        let (mw, mh) = match self.max_width {
            Some(max) => (max, height),
            None if !explicit && !self.full_resolution => (960, 540),
            _ => (width, height),
        };
        if width > mw || height > mh {
            let ratio = (f64::from(mw) / f64::from(width)).min(f64::from(mh) / f64::from(height));
            let scale = |v| (f64::from(v) * ratio).round().max(1.0) as u32;
            rgb = imageops::resize(
                &rgb,
                scale(width),
                scale(height),
                imageops::FilterType::Triangle,
            );
        }
        let (width, height) = rgb.dimensions();
        let mut bytes = Vec::new();
        let format = self.format.as_deref().unwrap_or("png");
        let quality = self.quality.unwrap_or(75);
        if format == "jpeg" {
            JpegEncoder::new_with_quality(&mut bytes, quality).write_image(
                rgb.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgb8,
            )?;
        } else {
            PngEncoder::new(&mut bytes).write_image(
                rgb.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgb8,
            )?;
        }
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let change = crate::analysis::digest(&rgb);
        let unchanged = self
            .if_changed_since
            .as_ref()
            .is_some_and(|old| old == &hash || old == &change);
        let mut out = json!({"region":region,"window_size":[w,h],"image_size":[width,height],
            "captured_at_ms":frame.meta["capturedAtMs"],"cursor_excluded":true,"format":format,
            "image_digest":hash,"change_digest":change,"unchanged":unchanged,"mean_luma":(mean*100.0).round()/100.0});
        if format == "jpeg" {
            out["quality"] = json!(quality);
        }
        if !unchanged {
            out["image"] = json!({"type":"image","mimeType":format!("image/{format}"),"data":STANDARD.encode(bytes)});
        }
        Ok(out)
    }
}

//! Images are only produced on explicit observation requests, never stored in the run journal.
use crate::{
    frames::{self, Target},
    yomori::Local,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    DynamicImage, ImageEncoder, Rgb, RgbImage,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType as PngFilterType, PngEncoder},
    },
    imageops::FilterType,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Cursor;

const MAX_COLLAGE_REGIONS: usize = 8;
const MAX_COLLAGE_PIXELS: u64 = 4_194_304;
const COLLAGE_PAD: u32 = 6;
const COLLAGE_BORDER: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    pub fn parse(raw: Option<&str>) -> Result<Self> {
        match raw.unwrap_or("png") {
            "png" => Ok(Self::Png),
            "jpeg" => Ok(Self::Jpeg),
            other => bail!("format must be png or jpeg (got {other})"),
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EncodeOpts {
    pub format: ImageFormat,
    pub quality: u8,
    pub max_width: Option<u32>,
    pub full_resolution: bool,
}

impl EncodeOpts {
    pub fn from_args(args: &Value) -> Result<Self> {
        let format = ImageFormat::parse(args.get("format").and_then(Value::as_str))?;
        let quality = match args.get("quality") {
            None | Some(Value::Null) => 75u8,
            Some(v) => {
                let q = v.as_u64().context("quality must be an integer")?;
                ensure!((30..=95).contains(&q), "quality must be 30..=95");
                q as u8
            }
        };
        let max_width = match args.get("max_width") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let w = v.as_u64().context("max_width must be an integer")?;
                ensure!((160..=3840).contains(&w), "max_width must be 160..=3840");
                Some(w as u32)
            }
        };
        let full_resolution = args["full_resolution"] == true;
        Ok(Self {
            format,
            quality,
            max_width,
            full_resolution,
        })
    }
}

/// Forward optional view-encoding parameters from a tool call into `vision::capture`.
pub fn forward_image_args(args: &Value) -> Value {
    let mut out = json!({});
    for key in [
        "full_resolution",
        "format",
        "quality",
        "max_width",
        "region",
        "regions",
        "exclude_cursor",
    ] {
        if let Some(v) = args.get(key)
            && !v.is_null()
        {
            out[key] = v.clone();
        }
    }
    out
}

/// Fast Rec.709 mean luminance (0.0..=255.0). Uses stride 2 on large frames for <0.2ms cost.
pub fn mean_luma(img: &RgbImage) -> f64 {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return 0.0;
    }
    let stride = if u64::from(w) * u64::from(h) > 250_000 {
        2usize
    } else {
        1usize
    };
    let mut sum = 0.0f64;
    let mut count = 0u64;
    for y in (0..h).step_by(stride) {
        for x in (0..w).step_by(stride) {
            let Rgb([r, g, b]) = *img.get_pixel(x, y);
            sum += 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b);
            count += 1;
        }
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
}

/// Mean absolute normalized difference (0.0..=1.0) between two equal-sized frames.
pub fn frame_diff(a: &RgbImage, b: &RgbImage) -> f64 {
    if a.dimensions() != b.dimensions() {
        return 1.0;
    }
    let (w, h) = a.dimensions();
    if w == 0 || h == 0 {
        return 0.0;
    }
    let stride = if u64::from(w) * u64::from(h) > 250_000 {
        2usize
    } else {
        1usize
    };
    let mut diff = 0u64;
    let mut count = 0u64;
    for y in (0..h).step_by(stride) {
        for x in (0..w).step_by(stride) {
            let pa = a.get_pixel(x, y).0;
            let pb = b.get_pixel(x, y).0;
            diff += u64::from(pa[0].abs_diff(pb[0]))
                + u64::from(pa[1].abs_diff(pb[1]))
                + u64::from(pa[2].abs_diff(pb[2]));
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        diff as f64 / (count as f64 * 3.0 * 255.0)
    }
}

pub fn encode_rgb(rgb: &RgbImage, format: ImageFormat, quality: u8) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    match format {
        ImageFormat::Png => {
            PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, PngFilterType::Sub)
                .write_image(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )?;
        }
        ImageFormat::Jpeg => {
            JpegEncoder::new_with_quality(&mut bytes, quality).write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                image::ExtendedColorType::Rgb8,
            )?;
        }
    }
    Ok(bytes.into_inner())
}

fn parse_collage_regions(
    raw: &Value,
    [width, height]: [u32; 2],
) -> Result<(Vec<[u32; 4]>, [u32; 4])> {
    let list = raw.as_array().context("regions must be an array")?;
    ensure!(
        (1..=MAX_COLLAGE_REGIONS).contains(&list.len()),
        "regions must have 1..={MAX_COLLAGE_REGIONS} entries"
    );
    let mut rois = Vec::with_capacity(list.len());
    let mut total_px = 0u64;
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for entry in list {
        let r: [u32; 4] = serde_json::from_value(entry.clone())
            .context("each regions entry must be [x,y,w,h]")?;
        ensure!(
            (8..=4096).contains(&r[2])
                && (8..=4096).contains(&r[3])
                && r[0].saturating_add(r[2]) <= width
                && r[1].saturating_add(r[3]) <= height,
            "collage region outside window or invalid size"
        );
        total_px = total_px.saturating_add(u64::from(r[2]) * u64::from(r[3]));
        ensure!(
            total_px <= MAX_COLLAGE_PIXELS,
            "collage regions exceed pixel budget"
        );
        left = left.min(r[0]);
        top = top.min(r[1]);
        right = right.max(r[0] + r[2]);
        bottom = bottom.max(r[1] + r[3]);
        rois.push(r);
    }
    Ok((rois, [left, top, right - left, bottom - top]))
}

pub fn build_collage(
    union_img: &RgbImage,
    union_origin: [u32; 2],
    rois: &[[u32; 4]],
    max_row_w: u32,
) -> Result<(RgbImage, Vec<Value>)> {
    ensure!(!rois.is_empty(), "empty collage regions");
    let border2 = COLLAGE_BORDER * 2;
    let target_row_w = max_row_w.max(320);
    let mut placements: Vec<(usize, u32, u32, u32, u32)> = Vec::with_capacity(rois.len());
    let mut cur_x = COLLAGE_PAD;
    let mut cur_y = COLLAGE_PAD;
    let mut row_h = 0u32;
    let mut canvas_w = COLLAGE_PAD * 2;

    for (idx, &[_, _, w, h]) in rois.iter().enumerate() {
        let tile_w = w + border2;
        let tile_h = h + border2;
        if cur_x > COLLAGE_PAD && cur_x + tile_w + COLLAGE_PAD > target_row_w {
            cur_x = COLLAGE_PAD;
            cur_y = cur_y.saturating_add(row_h + COLLAGE_PAD);
            row_h = 0;
        }
        placements.push((idx, cur_x, cur_y, w, h));
        cur_x = cur_x.saturating_add(tile_w + COLLAGE_PAD);
        canvas_w = canvas_w.max(cur_x);
        row_h = row_h.max(tile_h);
    }
    let canvas_h = cur_y.saturating_add(row_h + COLLAGE_PAD);
    ensure!(
        u64::from(canvas_w) * u64::from(canvas_h) <= MAX_COLLAGE_PIXELS * 2,
        "collage canvas exceeds pixel budget"
    );

    let bg = Rgb([20, 20, 24]);
    let palette = [
        Rgb([255, 204, 0]),
        Rgb([0, 212, 255]),
        Rgb([120, 255, 120]),
        Rgb([255, 120, 180]),
    ];
    let mut canvas = RgbImage::from_pixel(canvas_w, canvas_h, bg);
    let mut layout = Vec::with_capacity(rois.len());

    for (idx, tx, ty, w, h) in placements {
        let roi = rois[idx];
        let border_color = palette[idx % palette.len()];
        let outer_w = w + border2;
        let outer_h = h + border2;
        for dy in 0..outer_h {
            for dx in 0..outer_w {
                let on_edge = dx < COLLAGE_BORDER
                    || dx >= outer_w - COLLAGE_BORDER
                    || dy < COLLAGE_BORDER
                    || dy >= outer_h - COLLAGE_BORDER;
                if on_edge {
                    canvas.put_pixel(tx + dx, ty + dy, border_color);
                }
            }
        }
        let sx0 = roi[0]
            .checked_sub(union_origin[0])
            .context("collage ROI outside union frame")?;
        let sy0 = roi[1]
            .checked_sub(union_origin[1])
            .context("collage ROI outside union frame")?;
        ensure!(
            sx0 + w <= union_img.width() && sy0 + h <= union_img.height(),
            "collage ROI out of union bounds"
        );
        let cx = tx + COLLAGE_BORDER;
        let cy = ty + COLLAGE_BORDER;
        for dy in 0..h {
            for dx in 0..w {
                canvas.put_pixel(cx + dx, cy + dy, *union_img.get_pixel(sx0 + dx, sy0 + dy));
            }
        }
        layout.push(json!({
            "index": idx,
            "window_region": roi,
            "collage_region": [cx, cy, w, h]
        }));
    }
    Ok((canvas, layout))
}

pub fn capture(api: &Local, t: &Target, args: &Value) -> Result<Value> {
    let [width, height] = t.size;
    let opts = EncodeOpts::from_args(args)?;
    let has_region = args.get("region").is_some_and(|v| !v.is_null());
    let has_regions = args.get("regions").is_some_and(|v| !v.is_null());
    ensure!(
        !(has_region && has_regions),
        "region and regions cannot be used together"
    );

    let (capture_region, collage_rois) = if has_regions {
        ensure!(
            args["annotate"] != true && args["auto_annotate"] != true,
            "regions collage cannot be combined with annotate/auto_annotate"
        );
        let (rois, union_rect) = parse_collage_regions(&args["regions"], [width, height])?;
        (union_rect, Some(rois))
    } else if has_region {
        let r: [u32; 4] = serde_json::from_value(args["region"].clone())?;
        ensure!(
            (1..=4096).contains(&r[2]) && (1..=4096).contains(&r[3]),
            "crop must be 1..4096 pixels per side"
        );
        (r, None)
    } else {
        ([0, 0, width, height], None)
    };

    let exclude_cursor = args["exclude_cursor"] == true;
    frames::with_source_opts(api, t, false, capture_region, exclude_cursor, |s| {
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
        let luma = (mean_luma(&frame.pixels) * 100.0).round() / 100.0;
        let mut debug = Value::Null;
        let mut collage_layout = Value::Null;

        let mut image = if let Some(rois) = &collage_rois {
            let row_w = opts.max_width.unwrap_or(960);
            let (collage, layout) = build_collage(
                &frame.pixels,
                [capture_region[0], capture_region[1]],
                rois,
                row_w,
            )?;
            collage_layout = Value::Array(layout);
            DynamicImage::ImageRgb8(collage)
        } else {
            if args["auto_annotate"] == true {
                let run = crate::journal::live::read(&t.alias)?;
                debug =
                    json!({"run_id":run["id"],"focus":run["focus"],"diagnosis":run["diagnosis"]});
                frame.pixels = overlay(frame.pixels, &run["focus"], capture_region)?;
            }
            let mut img = DynamicImage::ImageRgb8(frame.pixels);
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
                img = DynamicImage::ImageRgb8(crate::analysis::annotate(
                    img.to_rgb8(),
                    &regions,
                    point,
                )?);
            }
            img
        };

        if let Some(max_w) = opts.max_width {
            if image.width() > max_w {
                let (nw, nh) = fit_within(image.width(), image.height(), max_w, image.height());
                image = DynamicImage::ImageRgb8(image::imageops::resize(
                    &image.to_rgb8(),
                    nw,
                    nh,
                    FilterType::Triangle,
                ));
            }
        } else if !has_region
            && !has_regions
            && !opts.full_resolution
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
        let bytes = encode_rgb(&rgb, opts.format, opts.quality)?;
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let change_digest = crate::analysis::digest(&rgb);
        let unchanged = suppress
            || args["if_changed_since"] == hash
            || args["if_changed_since"] == change_digest;
        let mut out = json!({
            "input_authorized": false,
            "transport": s.transport_name(),
            "target": t.alias,
            "channel_id": t.channel_id,
            "process_exe": t.process_exe,
            "captured_at_ms": frame.meta["capturedAtMs"],
            "window_size": t.size,
            "client_origin": t.client_origin,
            "region": capture_region,
            "image_size": [rgb.width(), rgb.height()],
            "format": opts.format.as_str(),
            "mean_luma": luma,
            "image_digest": hash,
            "change_digest": change_digest,
            "unchanged": unchanged
        });
        if opts.format == ImageFormat::Jpeg {
            out["quality"] = json!(opts.quality);
        }
        if !collage_layout.is_null() {
            out["collage_layout"] = collage_layout;
        }
        out["filter"] = changes;
        out["debug"] = debug;
        if !unchanged {
            out["image"] = json!({
                "type": "image",
                "mimeType": opts.format.mime_type(),
                "data": STANDARD.encode(&bytes)
            });
        }
        Ok(out)
    })
}

/// Encode an already-captured frame (e.g., from `game_wait`) using the same options as `game_view`.
pub fn encode_existing_frame(
    frame: RgbImage,
    t: &Target,
    transport: &str,
    captured_at_ms: Value,
    capture_region: [u32; 4],
    args: &Value,
) -> Result<Value> {
    let opts = EncodeOpts::from_args(args)?;
    let luma = (mean_luma(&frame) * 100.0).round() / 100.0;
    let is_full = capture_region == [0, 0, t.size[0], t.size[1]];
    let mut rgb = frame;
    if let Some(max_w) = opts.max_width {
        if rgb.width() > max_w {
            let (nw, nh) = fit_within(rgb.width(), rgb.height(), max_w, rgb.height());
            rgb = image::imageops::resize(&rgb, nw, nh, FilterType::Triangle);
        }
    } else if is_full && !opts.full_resolution && (rgb.width() > 960 || rgb.height() > 540) {
        let (nw, nh) = fit_within(rgb.width(), rgb.height(), 960, 540);
        rgb = image::imageops::resize(&rgb, nw, nh, FilterType::Triangle);
    }
    let bytes = encode_rgb(&rgb, opts.format, opts.quality)?;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    let change_digest = crate::analysis::digest(&rgb);
    let mut out = json!({
        "transport": transport,
        "captured_at_ms": captured_at_ms,
        "region": capture_region,
        "image_size": [rgb.width(), rgb.height()],
        "format": opts.format.as_str(),
        "mean_luma": luma,
        "image_digest": hash,
        "change_digest": change_digest,
        "image": {
            "type": "image",
            "mimeType": opts.format.mime_type(),
            "data": STANDARD.encode(&bytes)
        }
    });
    if opts.format == ImageFormat::Jpeg {
        out["quality"] = json!(opts.quality);
    }
    Ok(out)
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn jpeg_encoding_luma_diff_and_collage_work() {
        let black = RgbImage::from_pixel(64, 36, Rgb([0, 0, 0]));
        let white = RgbImage::from_pixel(64, 36, Rgb([255, 255, 255]));
        assert!(mean_luma(&black) < 0.01);
        assert!((mean_luma(&white) - 255.0).abs() < 0.01);
        assert!((frame_diff(&black, &white) - 1.0).abs() < 0.01);
        assert!(frame_diff(&black, &black) < 0.001);

        // Noisy synthetic scene where JPEG compresses dramatically smaller than PNG
        let scene = RgbImage::from_fn(320, 180, |x, y| {
            Rgb([
                ((x * 7 + y * 3) % 256) as u8,
                ((x * 5 + y * 11) % 256) as u8,
                ((x * 13 + y * 2) % 256) as u8,
            ])
        });
        let png = encode_rgb(&scene, ImageFormat::Png, 75).unwrap();
        let jpg = encode_rgb(&scene, ImageFormat::Jpeg, 70).unwrap();
        assert!(jpg.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(jpg.len() < png.len());

        // Multi-ROI collage builds valid layout and preserves ROI pixels
        let (collage, layout) =
            build_collage(&scene, [0, 0], &[[10, 10, 60, 40], [100, 50, 80, 30]], 640).unwrap();
        assert_eq!(layout.len(), 2);
        let c0 = layout[0]["collage_region"].as_array().unwrap();
        let cx = c0[0].as_u64().unwrap() as u32;
        let cy = c0[1].as_u64().unwrap() as u32;
        assert_eq!(collage.get_pixel(cx, cy), scene.get_pixel(10, 10));

        // Option validation
        assert!(EncodeOpts::from_args(&json!({"format":"webp"})).is_err());
        assert!(EncodeOpts::from_args(&json!({"quality":10})).is_err());
        assert!(EncodeOpts::from_args(&json!({"max_width":64})).is_err());
        let ok =
            EncodeOpts::from_args(&json!({"format":"jpeg","quality":65,"max_width":640})).unwrap();
        assert_eq!(ok.format, ImageFormat::Jpeg);
        assert_eq!(ok.quality, 65);
        assert_eq!(ok.max_width, Some(640));
    }
}

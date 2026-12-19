//! Read-only visual analysis shared by monitoring and the MCP inspection tools.
use anyhow::{Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const GRID_W: u32 = 8;
const GRID_H: u32 = 6;

fn luma(p: [u8; 3]) -> u8 {
    ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) / 256) as u8
}

pub fn signature(image: &RgbImage) -> Vec<u8> {
    let mut out = Vec::with_capacity((GRID_W * GRID_H) as usize);
    for gy in 0..GRID_H {
        for gx in 0..GRID_W {
            let x0 = gx * image.width() / GRID_W;
            let x1 = ((gx + 1) * image.width() / GRID_W).max(x0 + 1);
            let y0 = gy * image.height() / GRID_H;
            let y1 = ((gy + 1) * image.height() / GRID_H).max(y0 + 1);
            let mut total = 0u64;
            let mut count = 0u64;
            for y in y0..y1.min(image.height()) {
                for x in x0..x1.min(image.width()) {
                    total += u64::from(luma(image.get_pixel(x, y).0));
                    count += 1;
                }
            }
            out.push((total / count.max(1)) as u8);
        }
    }
    out
}

pub fn change_score(a: &RgbImage, b: &RgbImage) -> Result<f64> {
    ensure!(a.dimensions() == b.dimensions(), "frame dimensions changed");
    let sa = signature(a);
    let sb = signature(b);
    let total: u32 = sa
        .iter()
        .zip(sb.iter())
        .map(|(&x, &y)| u32::from(x.abs_diff(y)))
        .sum();
    Ok(f64::from(total) / (sa.len() as f64 * 255.0))
}

pub fn analyze(frames: &[RgbImage]) -> Result<Value> {
    ensure!(
        (2..=32).contains(&frames.len()),
        "analysis needs 2..32 frames"
    );
    let mut scores = Vec::with_capacity(frames.len() - 1);
    for pair in frames.windows(2) {
        scores.push(change_score(&pair[0], &pair[1])?);
    }
    let mut dynamic = Vec::new();
    for gy in 0..GRID_H {
        for gx in 0..GRID_W {
            let mut changed = 0usize;
            for pair in frames.windows(2) {
                let x0 = gx * pair[0].width() / GRID_W;
                let x1 = ((gx + 1) * pair[0].width() / GRID_W).max(x0 + 1);
                let y0 = gy * pair[0].height() / GRID_H;
                let y1 = ((gy + 1) * pair[0].height() / GRID_H).max(y0 + 1);
                let mut diff = 0u64;
                let mut count = 0u64;
                for y in y0..y1.min(pair[0].height()) {
                    for x in x0..x1.min(pair[0].width()) {
                        diff += u64::from(
                            pair[0].get_pixel(x, y).0[0].abs_diff(pair[1].get_pixel(x, y).0[0]),
                        );
                        count += 1;
                    }
                }
                if diff as f64 / (count.max(1) as f64 * 255.0) > 0.015 {
                    changed += 1;
                }
            }
            let rate = changed as f64 / (frames.len() - 1) as f64;
            if rate >= 0.5 {
                dynamic.push(json!({
                    "grid":[gx,gy],
                    "change_rate":rate,
                    "region":[gx*frames[0].width()/GRID_W,gy*frames[0].height()/GRID_H,frames[0].width()/GRID_W,frames[0].height()/GRID_H]
                }));
            }
        }
    }
    let mean = scores.iter().sum::<f64>() / scores.len() as f64;
    let stable = scores.iter().filter(|x| **x <= 0.01).count() as f64 / scores.len() as f64;
    Ok(json!({
        "frames":frames.len(),
        "change_scores":scores,
        "mean_change":mean,
        "stable_pair_rate":stable,
        "dynamic_regions":dynamic,
        "recommended":if stable >= 0.8 {"rgb_or_template"} else {"template_or_ocr"},
        "input_authorized":false
    }))
}

pub fn digest(image: &RgbImage) -> String {
    format!("{:x}", Sha256::digest(signature(image)))
}

pub fn annotate(
    mut image: RgbImage,
    regions: &[[u32; 4]],
    point: Option<[u32; 2]>,
) -> Result<RgbImage> {
    for [x, y, w, h] in regions {
        ensure!(
            x.saturating_add(*w) <= image.width() && y.saturating_add(*h) <= image.height(),
            "annotation outside image"
        );
        for dx in 0..*w {
            image.put_pixel(x + dx, *y, image::Rgb([0, 220, 90]));
            image.put_pixel(x + dx, y + h - 1, image::Rgb([0, 220, 90]));
        }
        for dy in 0..*h {
            image.put_pixel(*x, y + dy, image::Rgb([0, 220, 90]));
            image.put_pixel(x + w - 1, y + dy, image::Rgb([0, 220, 90]));
        }
    }
    if let Some([x, y]) = point {
        ensure!(
            x < image.width() && y < image.height(),
            "annotation point outside image"
        );
        for d in 0..=12u32 {
            if x >= d {
                image.put_pixel(x - d, y, image::Rgb([255, 210, 0]));
            }
            if x.saturating_add(d) < image.width() {
                image.put_pixel(x + d, y, image::Rgb([255, 210, 0]));
            }
            if y >= d {
                image.put_pixel(x, y - d, image::Rgb([255, 210, 0]));
            }
            if y.saturating_add(d) < image.height() {
                image.put_pixel(x, y + d, image::Rgb([255, 210, 0]));
            }
        }
    }
    Ok(image)
}

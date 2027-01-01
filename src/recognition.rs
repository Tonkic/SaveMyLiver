//! Fixed-location edge templates for the fast path. OCR is observation only.
use crate::ocr_text::{OcrLine, normalize_ocr_text};
use anyhow::{Result, ensure};
use image::RgbImage;
use image::imageops::{self, FilterType};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MIN_SCORE: f64 = 0.99;
pub const MAX_COLOR_BLOB_PIXELS: u64 = 4_194_304;

fn default_min_area() -> u32 {
    16
}

fn default_blob_select() -> String {
    "largest".to_owned()
}

fn default_max_drift_px() -> f64 {
    4.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorBlobSpec {
    #[serde(default)]
    pub search_region: Option<[u32; 4]>,
    #[serde(default)]
    pub rgb_min: Option<[u8; 3]>,
    #[serde(default)]
    pub rgb_max: Option<[u8; 3]>,
    #[serde(default)]
    pub hsv_min: Option<[u16; 3]>,
    #[serde(default)]
    pub hsv_max: Option<[u16; 3]>,
    #[serde(default = "default_min_area")]
    pub min_area: u32,
    #[serde(default)]
    pub max_area: Option<u32>,
    #[serde(default)]
    pub aspect_range: Option<[f64; 2]>,
    #[serde(default)]
    pub min_fill_ratio: Option<f64>,
    #[serde(default = "default_blob_select")]
    pub select: String,
    #[serde(default)]
    pub reference_point: Option<[f64; 2]>,
    #[serde(default = "default_max_drift_px")]
    pub max_drift_px: f64,
}

#[derive(Debug, Clone)]
pub struct ColorBlob {
    pub region: [u32; 4],
    pub centroid: [f64; 2],
    pub area: u32,
    pub aspect: f64,
    pub fill_ratio: f64,
}

#[derive(Debug, Clone)]
pub struct ColorBlobOutcome {
    pub matched: bool,
    pub ambiguous: bool,
    pub candidates: usize,
    pub blob: Option<ColorBlob>,
}

fn validate_color_bounds(
    rgb_min: Option<[u8; 3]>,
    rgb_max: Option<[u8; 3]>,
    hsv_min: Option<[u16; 3]>,
    hsv_max: Option<[u16; 3]>,
    label: &str,
) -> Result<()> {
    ensure!(
        rgb_min.is_some() == rgb_max.is_some(),
        "{label} requires rgb_min and rgb_max together"
    );
    ensure!(
        hsv_min.is_some() == hsv_max.is_some(),
        "{label} requires hsv_min and hsv_max together"
    );
    ensure!(
        rgb_min.is_some() || hsv_min.is_some(),
        "{label} requires rgb_min/rgb_max or hsv_min/hsv_max"
    );
    if let (Some(lo), Some(hi)) = (rgb_min, rgb_max) {
        ensure!(
            lo[0] <= hi[0] && lo[1] <= hi[1] && lo[2] <= hi[2],
            "{label} rgb_min must be <= rgb_max"
        );
    }
    if let (Some(lo), Some(hi)) = (hsv_min, hsv_max) {
        ensure!(
            lo[0] <= 360
                && hi[0] <= 360
                && lo[1] <= 255
                && hi[1] <= 255
                && lo[2] <= 255
                && hi[2] <= 255
                && lo[1] <= hi[1]
                && lo[2] <= hi[2],
            "invalid {label} HSV bounds (H: 0..=360, S/V: 0..=255)"
        );
    }
    Ok(())
}

fn matches_color_pixel(
    [r, g, b]: [u8; 3],
    rgb_min: Option<[u8; 3]>,
    rgb_max: Option<[u8; 3]>,
    hsv_min: Option<[u16; 3]>,
    hsv_max: Option<[u16; 3]>,
) -> bool {
    if let (Some(lo), Some(hi)) = (rgb_min, rgb_max)
        && !(r >= lo[0] && r <= hi[0] && g >= lo[1] && g <= hi[1] && b >= lo[2] && b <= hi[2])
    {
        return false;
    }
    if let (Some(lo), Some(hi)) = (hsv_min, hsv_max) {
        let (h, s, v) = rgb_to_hsv(r, g, b);
        let s_u16 = u16::from(s);
        let v_u16 = u16::from(v);
        if s_u16 < lo[1] || s_u16 > hi[1] || v_u16 < lo[2] || v_u16 > hi[2] {
            return false;
        }
        let h_ok = if lo[0] <= hi[0] {
            h >= lo[0] && h <= hi[0]
        } else {
            // Wrap-around across red (360 deg == 0 deg), e.g. [345, 15].
            h >= lo[0] || h <= hi[0]
        };
        if !h_ok {
            return false;
        }
    }
    true
}

impl ColorBlobSpec {
    pub fn validate(&self, frame_size: [u32; 2]) -> Result<[u32; 4]> {
        validate_color_bounds(
            self.rgb_min,
            self.rgb_max,
            self.hsv_min,
            self.hsv_max,
            "color_blob",
        )?;
        let area = self
            .search_region
            .unwrap_or([0, 0, frame_size[0], frame_size[1]]);
        let [x, y, w, h] = area;
        ensure!(
            w >= 4
                && h >= 4
                && x.saturating_add(w) <= frame_size[0]
                && y.saturating_add(h) <= frame_size[1],
            "color_blob search_region outside frame or smaller than 4x4"
        );
        let total_px = u64::from(w) * u64::from(h);
        ensure!(
            total_px <= MAX_COLOR_BLOB_PIXELS,
            "color_blob search_region exceeds pixel budget"
        );
        ensure!(
            self.min_area >= 4 && u64::from(self.min_area) <= total_px,
            "color_blob min_area must be 4..=search_area"
        );
        if let Some(max_area) = self.max_area {
            ensure!(
                max_area >= self.min_area,
                "color_blob max_area must be >= min_area"
            );
        }
        if let Some([min_a, max_a]) = self.aspect_range {
            ensure!(
                min_a.is_finite() && max_a.is_finite() && min_a > 0.0 && max_a >= min_a,
                "invalid color_blob aspect_range"
            );
        }
        if let Some(fill) = self.min_fill_ratio {
            ensure!(
                fill.is_finite() && (0.0..=1.0).contains(&fill),
                "color_blob min_fill_ratio must be in 0.0..=1.0"
            );
        }
        ensure!(
            matches!(
                self.select.as_str(),
                "largest" | "nearest_center" | "unique"
            ),
            "color_blob select must be largest, nearest_center, or unique"
        );
        if let Some([rx, ry]) = self.reference_point {
            ensure!(
                rx.is_finite() && ry.is_finite() && rx >= 0.0 && ry >= 0.0,
                "invalid color_blob reference_point"
            );
        }
        ensure!(
            self.max_drift_px.is_finite() && (0.0..=64.0).contains(&self.max_drift_px),
            "color_blob max_drift_px must be in 0.0..=64.0"
        );
        Ok(area)
    }

    fn matches_pixel(&self, rgb: [u8; 3]) -> bool {
        matches_color_pixel(rgb, self.rgb_min, self.rgb_max, self.hsv_min, self.hsv_max)
    }
}

fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (u16, u8, u8) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let v = max;
    let s = if max == 0 {
        0
    } else {
        ((u32::from(delta) * 255 + u32::from(max) / 2) / u32::from(max)) as u8
    };
    let h = if delta == 0 {
        0
    } else {
        let r_i = i32::from(r);
        let g_i = i32::from(g);
        let b_i = i32::from(b);
        let d_i = i32::from(delta);
        let raw = if max == r {
            (60 * (g_i - b_i)) / d_i + if g < b { 360 } else { 0 }
        } else if max == g {
            (60 * (b_i - r_i)) / d_i + 120
        } else {
            (60 * (r_i - g_i)) / d_i + 240
        };
        raw.rem_euclid(360) as u16
    };
    (h, s, v)
}

pub fn find_color_blob(
    img: &RgbImage,
    spec: &ColorBlobSpec,
    local_area: [u32; 4],
    origin: [u32; 2],
) -> Result<ColorBlobOutcome> {
    find_color_blob_in_annulus(img, spec, local_area, origin, None)
}

fn find_color_blob_in_annulus(
    img: &RgbImage,
    spec: &ColorBlobSpec,
    local_area: [u32; 4],
    origin: [u32; 2],
    annulus: Option<([f64; 2], f64, Option<f64>)>,
) -> Result<ColorBlobOutcome> {
    let [ax, ay, aw, ah] = local_area;
    ensure!(
        aw >= 4
            && ah >= 4
            && ax.saturating_add(aw) <= img.width()
            && ay.saturating_add(ah) <= img.height()
            && u64::from(aw) * u64::from(ah) <= MAX_COLOR_BLOB_PIXELS,
        "invalid color_blob capture area"
    );
    let w = aw as usize;
    let h = ah as usize;
    let mut visited = vec![0u8; w * h];
    let mut stack: Vec<(usize, usize)> = Vec::with_capacity(256);
    let mut candidates: Vec<ColorBlob> = Vec::new();
    let annulus_sq = annulus.map(|(center, r_min, r_max)| {
        (
            [
                center[0] - f64::from(origin[0]),
                center[1] - f64::from(origin[1]),
            ],
            r_min * r_min,
            r_max.map(|r| r * r),
        )
    });
    let pixel_allowed = |px: u32, py: u32| -> bool {
        if let Some(([lcx, lcy], r_min_sq, r_max_sq)) = annulus_sq {
            let dx = (f64::from(px) + 0.5) - lcx;
            let dy = (f64::from(py) + 0.5) - lcy;
            let r_sq = dx * dx + dy * dy;
            if r_sq < r_min_sq || r_max_sq.is_some_and(|rm| r_sq > rm) {
                return false;
            }
        }
        spec.matches_pixel(img.get_pixel(px, py).0)
    };

    for ly in 0..h {
        let row_off = ly * w;
        let py = ay + ly as u32;
        for lx in 0..w {
            let idx = row_off + lx;
            if visited[idx] != 0 {
                continue;
            }
            let px = ax + lx as u32;
            if !pixel_allowed(px, py) {
                visited[idx] = 1;
                continue;
            }
            visited[idx] = 1;
            stack.clear();
            stack.push((lx, ly));

            let mut area = 0u32;
            let mut sum_x = 0u64;
            let mut sum_y = 0u64;
            let mut min_x = lx;
            let mut max_x = lx;
            let mut min_y = ly;
            let mut max_y = ly;

            while let Some((cx, cy)) = stack.pop() {
                area += 1;
                sum_x += (ax as u64) + (cx as u64);
                sum_y += (ay as u64) + (cy as u64);
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);

                let neighbors = [
                    (cx > 0).then(|| (cx - 1, cy)),
                    (cx + 1 < w).then(|| (cx + 1, cy)),
                    (cy > 0).then(|| (cx, cy - 1)),
                    (cy + 1 < h).then(|| (cx, cy + 1)),
                ];
                for (nx, ny) in neighbors.into_iter().flatten() {
                    let nidx = ny * w + nx;
                    if visited[nidx] != 0 {
                        continue;
                    }
                    visited[nidx] = 1;
                    if pixel_allowed(ax + nx as u32, ay + ny as u32) {
                        stack.push((nx, ny));
                    }
                }
            }

            if area < spec.min_area || spec.max_area.is_some_and(|max| area > max) {
                continue;
            }
            let bw = (max_x - min_x + 1) as u32;
            let bh = (max_y - min_y + 1) as u32;
            let aspect = f64::from(bw) / f64::from(bh);
            if let Some([min_a, max_a]) = spec.aspect_range
                && (aspect < min_a || aspect > max_a)
            {
                continue;
            }
            let fill_ratio = f64::from(area) / (f64::from(bw) * f64::from(bh));
            if let Some(min_fill) = spec.min_fill_ratio
                && fill_ratio < min_fill
            {
                continue;
            }
            candidates.push(ColorBlob {
                region: [
                    origin[0].saturating_add(ax + min_x as u32),
                    origin[1].saturating_add(ay + min_y as u32),
                    bw,
                    bh,
                ],
                centroid: [
                    f64::from(origin[0]) + (sum_x as f64) / f64::from(area) + 0.5,
                    f64::from(origin[1]) + (sum_y as f64) / f64::from(area) + 0.5,
                ],
                area,
                aspect,
                fill_ratio,
            });
        }
    }

    let count = candidates.len();
    if count == 0 {
        return Ok(ColorBlobOutcome {
            matched: false,
            ambiguous: false,
            candidates: 0,
            blob: None,
        });
    }
    if spec.select == "unique" {
        return Ok(if count == 1 {
            ColorBlobOutcome {
                matched: true,
                ambiguous: false,
                candidates: 1,
                blob: candidates.into_iter().next(),
            }
        } else {
            ColorBlobOutcome {
                matched: false,
                ambiguous: true,
                candidates: count,
                blob: None,
            }
        });
    }

    let ref_pt = spec.reference_point.unwrap_or([
        f64::from(origin[0].saturating_add(ax)) + f64::from(aw) / 2.0,
        f64::from(origin[1].saturating_add(ay)) + f64::from(ah) / 2.0,
    ]);
    let dist_sq = |b: &ColorBlob| {
        let dx = b.centroid[0] - ref_pt[0];
        let dy = b.centroid[1] - ref_pt[1];
        dx * dx + dy * dy
    };
    let best = if spec.select == "nearest_center" {
        candidates.into_iter().min_by(|a, b| {
            dist_sq(a)
                .total_cmp(&dist_sq(b))
                .then_with(|| b.area.cmp(&a.area))
                .then_with(|| a.region[1].cmp(&b.region[1]))
                .then_with(|| a.region[0].cmp(&b.region[0]))
        })
    } else {
        candidates.into_iter().max_by(|a, b| {
            a.area
                .cmp(&b.area)
                .then_with(|| dist_sq(b).total_cmp(&dist_sq(a)))
                .then_with(|| b.region[1].cmp(&a.region[1]))
                .then_with(|| b.region[0].cmp(&a.region[0]))
        })
    };
    Ok(ColorBlobOutcome {
        matched: best.is_some(),
        ambiguous: false,
        candidates: count,
        blob: best,
    })
}

pub fn confirm_color_blob(
    a: &RgbImage,
    b: &RgbImage,
    spec: &ColorBlobSpec,
    local_area: [u32; 4],
    origin: [u32; 2],
) -> Result<Value> {
    ensure!(a.dimensions() == b.dimensions(), "frame dimensions changed");
    let oa = find_color_blob(a, spec, local_area, origin)?;
    let ob = find_color_blob(b, spec, local_area, origin)?;
    if !oa.matched && !ob.matched && oa.ambiguous == ob.ambiguous {
        return Ok(json!({
            "matched": false,
            "ambiguous": oa.ambiguous,
            "candidates": oa.candidates,
            "second_candidates": ob.candidates,
            "input_authorized": false
        }));
    }
    ensure!(
        oa.matched && ob.matched,
        "unstable color_blob presence across frames"
    );
    let ba = oa.blob.as_ref().unwrap();
    let bb = ob.blob.as_ref().unwrap();
    let drift_px = (ba.centroid[0] - bb.centroid[0]).hypot(ba.centroid[1] - bb.centroid[1]);
    ensure!(
        drift_px <= spec.max_drift_px,
        "unstable color_blob position (drift {:.2}px > {:.2}px)",
        drift_px,
        spec.max_drift_px
    );
    Ok(json!({
        "matched": true,
        "ambiguous": false,
        "candidates": oa.candidates,
        "second_candidates": ob.candidates,
        "region": ba.region,
        "centroid": ba.centroid,
        "area": ba.area,
        "second_area": bb.area,
        "aspect": ba.aspect,
        "fill_ratio": ba.fill_ratio,
        "drift_px": drift_px,
        "max_drift_px": spec.max_drift_px,
        "input_authorized": false
    }))
}

pub fn normalize_angle_360(deg: f64) -> f64 {
    let v = deg.rem_euclid(360.0);
    if v >= 360.0 { 0.0 } else { v }
}

/// Shortest signed angular difference from `current_deg` to `target_deg` in `(-180.0, 180.0]`.
/// Positive means turn clockwise (right / +dx); negative means turn counter-clockwise (left / -dx).
pub fn shortest_angle_diff(target_deg: f64, current_deg: f64) -> f64 {
    let mut diff = (target_deg - current_deg).rem_euclid(360.0);
    if diff > 180.0 {
        diff -= 360.0;
    }
    diff
}

/// Compass bearing in degrees `[0.0, 360.0)` from `origin` to `point`:
/// `0` = Up (-Y / North), `90` = Right (+X / East), `180` = Down (+Y / South), `270` = Left (-X / West).
pub fn compass_bearing_deg(origin: [f64; 2], point: [f64; 2]) -> f64 {
    let dx = point[0] - origin[0];
    let dy = point[1] - origin[1];
    normalize_angle_360(dx.atan2(-dy).to_degrees())
}

pub fn union_rect(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    let x1 = a[0].saturating_add(a[2]).max(b[0].saturating_add(b[2]));
    let y1 = a[1].saturating_add(a[3]).max(b[1].saturating_add(b[3]));
    [x0, y0, x1 - x0, y1 - y0]
}

fn default_minimap_inner_radius() -> f64 {
    4.0
}

fn default_minimap_mode() -> String {
    "cone".to_owned()
}

fn default_minimap_min_pixels() -> u32 {
    12
}

fn default_minimap_min_confidence() -> f64 {
    0.35
}

fn default_minimap_max_drift_deg() -> f64 {
    8.0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MinimapHeadingSpec {
    pub region: [u32; 4],
    #[serde(default)]
    pub center: Option<[f64; 2]>,
    #[serde(default = "default_minimap_inner_radius")]
    pub inner_radius: f64,
    #[serde(default)]
    pub outer_radius: Option<f64>,
    #[serde(default)]
    pub rgb_min: Option<[u8; 3]>,
    #[serde(default)]
    pub rgb_max: Option<[u8; 3]>,
    #[serde(default)]
    pub hsv_min: Option<[u16; 3]>,
    #[serde(default)]
    pub hsv_max: Option<[u16; 3]>,
    #[serde(default = "default_minimap_mode")]
    pub mode: String,
    #[serde(default = "default_minimap_min_pixels")]
    pub min_pixels: u32,
    #[serde(default = "default_minimap_min_confidence")]
    pub min_confidence: f64,
    #[serde(default = "default_minimap_max_drift_deg")]
    pub max_drift_deg: f64,
    #[serde(default)]
    pub target_min_radius: f64,
    #[serde(default)]
    pub target_max_radius: Option<f64>,
    #[serde(default = "default_true")]
    pub exclude_target_mask: bool,
    #[serde(default)]
    pub target_blob: Option<ColorBlobSpec>,
}

#[derive(Debug, Clone)]
pub struct ValidatedMinimap {
    pub capture_area: [u32; 4],
    pub center: [f64; 2],
    pub outer_radius: f64,
    pub target_area: Option<[u32; 4]>,
}

#[derive(Debug, Clone)]
pub struct MinimapTargetReading {
    pub matched: bool,
    pub ambiguous: bool,
    pub candidates: usize,
    pub centroid: Option<[f64; 2]>,
    pub region: Option<[u32; 4]>,
    pub area: Option<u32>,
    pub bearing_deg: Option<f64>,
    pub distance_px: Option<f64>,
    pub turn_error_deg: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct MinimapReading {
    pub matched: bool,
    pub heading_deg: Option<f64>,
    pub confidence: f64,
    pub pixel_count: u32,
    pub center: [f64; 2],
    pub target: Option<MinimapTargetReading>,
}

impl MinimapHeadingSpec {
    pub fn validate(&self, frame_size: [u32; 2]) -> Result<ValidatedMinimap> {
        validate_color_bounds(
            self.rgb_min,
            self.rgb_max,
            self.hsv_min,
            self.hsv_max,
            "minimap",
        )?;
        let [x, y, w, h] = self.region;
        ensure!(
            w >= 16
                && h >= 16
                && x.saturating_add(w) <= frame_size[0]
                && y.saturating_add(h) <= frame_size[1],
            "minimap region outside frame or smaller than 16x16"
        );
        let total_px = u64::from(w) * u64::from(h);
        ensure!(
            total_px <= MAX_COLOR_BLOB_PIXELS,
            "minimap region exceeds pixel budget"
        );
        let center = self.center.unwrap_or([
            f64::from(x) + f64::from(w) / 2.0,
            f64::from(y) + f64::from(h) / 2.0,
        ]);
        ensure!(
            center[0].is_finite()
                && center[1].is_finite()
                && center[0] >= f64::from(x)
                && center[0] <= f64::from(x.saturating_add(w))
                && center[1] >= f64::from(y)
                && center[1] <= f64::from(y.saturating_add(h)),
            "minimap center must be within minimap region"
        );
        ensure!(
            self.inner_radius.is_finite() && self.inner_radius >= 0.0,
            "minimap inner_radius must be finite and >= 0"
        );
        let outer_radius = self
            .outer_radius
            .unwrap_or_else(|| (f64::from(w.min(h)) / 2.0).max(self.inner_radius + 4.0));
        ensure!(
            outer_radius.is_finite()
                && outer_radius > self.inner_radius
                && outer_radius <= f64::from(w.max(h)),
            "minimap outer_radius must be > inner_radius and <= max(w, h)"
        );
        ensure!(
            matches!(self.mode.as_str(), "cone" | "radial_peak"),
            "minimap mode must be cone or radial_peak"
        );
        ensure!(
            self.min_pixels >= 4 && u64::from(self.min_pixels) <= total_px,
            "minimap min_pixels must be 4..=region_area"
        );
        ensure!(
            self.min_confidence.is_finite() && (0.05..=0.99).contains(&self.min_confidence),
            "minimap min_confidence must be in 0.05..=0.99"
        );
        ensure!(
            self.max_drift_deg.is_finite() && (0.0..=90.0).contains(&self.max_drift_deg),
            "minimap max_drift_deg must be in 0.0..=90.0"
        );
        ensure!(
            self.target_min_radius.is_finite() && self.target_min_radius >= 0.0,
            "minimap target_min_radius must be finite and >= 0"
        );
        let mut capture_area = self.region;
        let mut target_area = None;
        if let Some(tb) = &self.target_blob {
            let mut copy = tb.clone();
            if copy.search_region.is_none() {
                copy.search_region = Some(self.region);
            }
            let area = copy.validate(frame_size)?;
            capture_area = union_rect(capture_area, area);
            ensure!(
                u64::from(capture_area[2]) * u64::from(capture_area[3]) <= MAX_COLOR_BLOB_PIXELS,
                "combined minimap capture_area exceeds pixel budget"
            );
            target_area = Some(area);
        }
        if let Some(r_max) = self.target_max_radius {
            ensure!(
                r_max.is_finite()
                    && r_max > self.target_min_radius
                    && r_max <= f64::from(capture_area[2].max(capture_area[3])),
                "minimap target_max_radius must be > target_min_radius and <= max capture side"
            );
        }
        Ok(ValidatedMinimap {
            capture_area,
            center,
            outer_radius,
            target_area,
        })
    }

    fn matches_pixel(&self, rgb: [u8; 3]) -> bool {
        matches_color_pixel(rgb, self.rgb_min, self.rgb_max, self.hsv_min, self.hsv_max)
    }
}

pub fn estimate_minimap_heading(
    img: &RgbImage,
    spec: &MinimapHeadingSpec,
    validated: &ValidatedMinimap,
    origin: [u32; 2],
) -> Result<MinimapReading> {
    let [rx, ry, rw, rh] = spec.region;
    let lx0 = rx
        .checked_sub(origin[0])
        .ok_or_else(|| anyhow::anyhow!("minimap region outside captured image"))?;
    let ly0 = ry
        .checked_sub(origin[1])
        .ok_or_else(|| anyhow::anyhow!("minimap region outside captured image"))?;
    ensure!(
        lx0.saturating_add(rw) <= img.width() && ly0.saturating_add(rh) <= img.height(),
        "minimap region exceeds captured image bounds"
    );
    let local_cx = validated.center[0] - f64::from(origin[0]);
    let local_cy = validated.center[1] - f64::from(origin[1]);
    let r_min_sq = spec.inner_radius * spec.inner_radius;
    let r_max_sq = validated.outer_radius * validated.outer_radius;

    // Optional target-color exclusion mask (with 2px anti-aliasing halo dilation) so large
    // overlapping waypoint rings/icons inside the minimap do not contaminate heading pixels.
    let excluded_target: Option<Vec<bool>> = if spec.exclude_target_mask
        && let Some(tb) = &spec.target_blob
    {
        let w_us = rw as usize;
        let h_us = rh as usize;
        let mut raw = vec![false; w_us * h_us];
        let mut any = false;
        for dy_u in 0..h_us {
            let py = ly0 + dy_u as u32;
            for dx_u in 0..w_us {
                let px = lx0 + dx_u as u32;
                let rgb = img.get_pixel(px, py).0;
                if matches_color_pixel(rgb, tb.rgb_min, tb.rgb_max, tb.hsv_min, tb.hsv_max) {
                    raw[dy_u * w_us + dx_u] = true;
                    any = true;
                }
            }
        }
        if any {
            let mut dilated = vec![false; w_us * h_us];
            for y in 0..h_us {
                for x in 0..w_us {
                    if !raw[y * w_us + x] {
                        continue;
                    }
                    let y0 = y.saturating_sub(2);
                    let y1 = (y + 2).min(h_us - 1);
                    let x0 = x.saturating_sub(2);
                    let x1 = (x + 2).min(w_us - 1);
                    for ny in y0..=y1 {
                        for nx in x0..=x1 {
                            dilated[ny * w_us + nx] = true;
                        }
                    }
                }
            }
            Some(dilated)
        } else {
            None
        }
    } else {
        None
    };

    let mut count = 0u32;
    let mut sum_sin = 0.0f64;
    let mut sum_cos = 0.0f64;
    let mut bins = [0.0f64; 72];
    let mut samples: Vec<(f64, f64, f64)> = if spec.mode == "radial_peak" {
        Vec::with_capacity(256)
    } else {
        Vec::new()
    };

    for py in ly0..ly0 + rh {
        let dy = (f64::from(py) + 0.5) - local_cy;
        let dy_sq = dy * dy;
        if dy_sq > r_max_sq {
            continue;
        }
        for px in lx0..lx0 + rw {
            let dx = (f64::from(px) + 0.5) - local_cx;
            let r_sq = dx * dx + dy_sq;
            if r_sq < r_min_sq || r_sq > r_max_sq || r_sq < 1e-12 {
                continue;
            }
            if let Some(mask) = &excluded_target {
                let idx = (py - ly0) as usize * rw as usize + (px - lx0) as usize;
                if mask[idx] {
                    continue;
                }
            }
            if !spec.matches_pixel(img.get_pixel(px, py).0) {
                continue;
            }
            let r = r_sq.sqrt();
            let sin_t = dx / r;
            let cos_t = -dy / r;
            count += 1;
            if spec.mode == "radial_peak" {
                let deg = normalize_angle_360(sin_t.atan2(cos_t).to_degrees());
                let bin = ((deg / 5.0).floor() as usize).min(71);
                bins[bin] += r;
                samples.push((deg, sin_t, cos_t));
            } else {
                sum_sin += sin_t;
                sum_cos += cos_t;
            }
        }
    }

    let (heading_deg, confidence) = if count < spec.min_pixels {
        (None, 0.0)
    } else if spec.mode == "radial_peak" {
        let mut smoothed = [0.0f64; 72];
        let mut total = 0.0f64;
        let mut peak_idx = 0usize;
        let mut peak_val = 0.0f64;
        for i in 0..72 {
            let prev = bins[(i + 71) % 72];
            let next = bins[(i + 1) % 72];
            let s = 0.25 * prev + 0.5 * bins[i] + 0.25 * next;
            smoothed[i] = s;
            total += s;
            if s > peak_val {
                peak_val = s;
                peak_idx = i;
            }
        }
        let mean = total / 72.0;
        let contrast = if peak_val > 1e-9 {
            (1.0 - mean / peak_val).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let peak_deg = (peak_idx as f64 + 0.5) * 5.0;
        let mut loc_sin = 0.0f64;
        let mut loc_cos = 0.0f64;
        for (deg, s, c) in &samples {
            if shortest_angle_diff(*deg, peak_deg).abs() <= 30.0 {
                loc_sin += *s;
                loc_cos += *c;
            }
        }
        if contrast >= spec.min_confidence && loc_sin.hypot(loc_cos) > 1e-9 {
            (
                Some(normalize_angle_360(loc_sin.atan2(loc_cos).to_degrees())),
                contrast,
            )
        } else {
            (None, contrast)
        }
    } else {
        let resultant = sum_sin.hypot(sum_cos) / f64::from(count);
        if resultant >= spec.min_confidence {
            (
                Some(normalize_angle_360(sum_sin.atan2(sum_cos).to_degrees())),
                resultant,
            )
        } else {
            (None, resultant)
        }
    };

    let target = if let (Some(tb), Some(t_area)) = (&spec.target_blob, validated.target_area) {
        let t_local = [
            t_area[0]
                .checked_sub(origin[0])
                .ok_or_else(|| anyhow::anyhow!("target_blob outside captured image"))?,
            t_area[1]
                .checked_sub(origin[1])
                .ok_or_else(|| anyhow::anyhow!("target_blob outside captured image"))?,
            t_area[2],
            t_area[3],
        ];
        let mut tb_eff = tb.clone();
        if tb_eff.reference_point.is_none() {
            tb_eff.reference_point = Some(validated.center);
        }
        let annulus =
            (spec.target_min_radius > 0.0 || spec.target_max_radius.is_some()).then_some((
                validated.center,
                spec.target_min_radius,
                spec.target_max_radius,
            ));
        let outcome = find_color_blob_in_annulus(img, &tb_eff, t_local, origin, annulus)?;
        if let Some(blob) = outcome.blob {
            let bearing = compass_bearing_deg(validated.center, blob.centroid);
            let dist = (blob.centroid[0] - validated.center[0])
                .hypot(blob.centroid[1] - validated.center[1]);
            let turn_err = heading_deg.map(|h| shortest_angle_diff(bearing, h));
            Some(MinimapTargetReading {
                matched: true,
                ambiguous: false,
                candidates: outcome.candidates,
                centroid: Some(blob.centroid),
                region: Some(blob.region),
                area: Some(blob.area),
                bearing_deg: Some(bearing),
                distance_px: Some(dist),
                turn_error_deg: turn_err,
            })
        } else {
            Some(MinimapTargetReading {
                matched: false,
                ambiguous: outcome.ambiguous,
                candidates: outcome.candidates,
                centroid: None,
                region: None,
                area: None,
                bearing_deg: None,
                distance_px: None,
                turn_error_deg: None,
            })
        }
    } else {
        None
    };

    Ok(MinimapReading {
        matched: heading_deg.is_some(),
        heading_deg,
        confidence,
        pixel_count: count,
        center: validated.center,
        target,
    })
}

pub fn confirm_minimap_heading(
    a: &RgbImage,
    b: &RgbImage,
    spec: &MinimapHeadingSpec,
    validated: &ValidatedMinimap,
    origin: [u32; 2],
) -> Result<Value> {
    ensure!(a.dimensions() == b.dimensions(), "frame dimensions changed");
    let ra = estimate_minimap_heading(a, spec, validated, origin)?;
    let rb = estimate_minimap_heading(b, spec, validated, origin)?;
    if !ra.matched && !rb.matched {
        return Ok(json!({
            "matched": false,
            "mode": spec.mode,
            "center": ra.center,
            "confidence": ra.confidence,
            "second_confidence": rb.confidence,
            "pixel_count": ra.pixel_count,
            "second_pixel_count": rb.pixel_count,
            "input_authorized": false
        }));
    }
    ensure!(
        ra.matched && rb.matched,
        "unstable minimap heading presence across frames"
    );
    let ha = ra.heading_deg.unwrap();
    let hb = rb.heading_deg.unwrap();
    let drift_deg = shortest_angle_diff(hb, ha).abs();
    ensure!(
        drift_deg <= spec.max_drift_deg,
        "unstable minimap heading (drift {:.2}deg > {:.2}deg)",
        drift_deg,
        spec.max_drift_deg
    );
    let mut out = json!({
        "matched": true,
        "mode": spec.mode,
        "center": ra.center,
        "heading_deg": ha,
        "second_heading_deg": hb,
        "drift_deg": drift_deg,
        "max_drift_deg": spec.max_drift_deg,
        "confidence": ra.confidence,
        "second_confidence": rb.confidence,
        "pixel_count": ra.pixel_count,
        "second_pixel_count": rb.pixel_count,
        "input_authorized": false
    });
    if let (Some(ta), Some(tb), Some(tb_spec)) = (&ra.target, &rb.target, &spec.target_blob) {
        if !ta.matched && !tb.matched && ta.ambiguous == tb.ambiguous {
            out["target"] = json!({
                "matched": false,
                "ambiguous": ta.ambiguous,
                "candidates": ta.candidates,
                "second_candidates": tb.candidates
            });
        } else {
            ensure!(
                ta.matched && tb.matched,
                "unstable minimap target_blob presence across frames"
            );
            let ca = ta.centroid.unwrap();
            let cb = tb.centroid.unwrap();
            let t_drift = (ca[0] - cb[0]).hypot(ca[1] - cb[1]);
            ensure!(
                t_drift <= tb_spec.max_drift_px,
                "unstable minimap target_blob position (drift {:.2}px > {:.2}px)",
                t_drift,
                tb_spec.max_drift_px
            );
            out["target"] = json!({
                "matched": true,
                "ambiguous": false,
                "candidates": ta.candidates,
                "region": ta.region,
                "centroid": ca,
                "area": ta.area,
                "bearing_deg": ta.bearing_deg,
                "distance_px": ta.distance_px,
                "turn_error_deg": ta.turn_error_deg,
                "drift_px": t_drift
            });
        }
    }
    Ok(out)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    edges_v1: Vec<i8>,
}

pub fn validate_mode(
    [_, _, w, h]: [u32; 4],
    white: bool,
    masked: bool,
    template: bool,
    language: Option<&str>,
) -> Result<()> {
    ensure!(
        [white || language.is_some(), masked, template]
            .into_iter()
            .filter(|x| *x)
            .count()
            <= 1,
        "conflicting recognition modes"
    );
    if template {
        ensure!(
            (256..=16384).contains(&w.saturating_mul(h)),
            "template must contain 256..16384 pixels"
        );
    }
    if let Some(tag) = language {
        ensure!(
            (2..=32).contains(&tag.len())
                && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "invalid OCR language"
        );
    }
    Ok(())
}

impl Template {
    // Each 2x2 cell stores signed horizontal and vertical contrasts, not its color.
    fn extract(img: &RgbImage, region: [u32; 4]) -> Result<Self> {
        validate_mode(region, false, false, true, None)?;
        let [x, y, w, h] = region;
        ensure!(
            x.saturating_add(w) <= img.width() && y.saturating_add(h) <= img.height(),
            "template outside frame"
        );
        let luma = |u, v| {
            let [r, g, b] = img.get_pixel(u, v).0.map(i32::from);
            (77 * r + 150 * g + 29 * b) / 256
        };
        let mut edges_v1 = Vec::with_capacity((w.div_ceil(2) * h.div_ceil(2) * 2) as usize);
        for j in (y..y + h).step_by(2) {
            for i in (x..x + w).step_by(2) {
                let right = (i + 1).min(x + w - 1);
                let bottom = (j + 1).min(y + h - 1);
                let (a, b, c, d) = (
                    luma(i, j),
                    luma(right, j),
                    luma(i, bottom),
                    luma(right, bottom),
                );
                edges_v1.extend([((b + d - a - c) / 4) as i8, ((c + d - a - b) / 4) as i8]);
            }
        }
        Ok(Self { edges_v1 })
    }
    fn digest(&self, w: u32, h: u32) -> String {
        let mut hash = Sha256::new();
        hash.update(b"edges_v1");
        hash.update(w.to_le_bytes());
        hash.update(h.to_le_bytes());
        hash.update(self.edges_v1.iter().map(|&x| x as u8).collect::<Vec<_>>());
        format!("{:x}", hash.finalize())
    }
    fn energy(&self) -> i64 {
        self.edges_v1.iter().map(|&x| i64::from(x).pow(2)).sum()
    }
    fn distinctive(&self) -> bool {
        self.energy() >= 64 * self.edges_v1.len() as i64
            && self
                .edges_v1
                .iter()
                .filter(|x| x.unsigned_abs() >= 12)
                .count()
                >= 32
    }
    pub fn validate(&self, region: [u32; 4], digest: &str) -> Result<()> {
        validate_mode(region, false, false, true, None)?;
        let [_, _, w, h] = region;
        ensure!(
            self.edges_v1.len() == (2 * w.div_ceil(2) * h.div_ceil(2)) as usize
                && self.distinctive()
                && self.digest(w, h) == digest,
            "invalid edge template"
        );
        Ok(())
    }
    fn score(&self, other: &Self) -> f64 {
        if self.edges_v1.len() != other.edges_v1.len()
            || !self.distinctive()
            || !other.distinctive()
        {
            return 0.0;
        }
        let dot: i64 = self
            .edges_v1
            .iter()
            .zip(&other.edges_v1)
            .map(|(&a, &b)| i64::from(a) * i64::from(b))
            .sum();
        dot as f64 / ((self.energy() as f64) * (other.energy() as f64)).sqrt()
    }
    pub(crate) fn matches_overlay(&self, img: &RgbImage, region: [u32; 4]) -> Result<bool> {
        let mut sample = Self::extract(img, region)?;
        if sample.distinctive() {
            return Ok(self.score(&sample) >= MIN_SCORE);
        }
        if sample.energy() < 4 * sample.edges_v1.len() as i64
            || sample
                .edges_v1
                .iter()
                .filter(|v| v.unsigned_abs() >= 3)
                .count()
                < 32
        {
            return Ok(false);
        }
        let gain = (self.energy() as f64 / sample.energy() as f64)
            .sqrt()
            .clamp(1.0, 4.0);
        for edge in &mut sample.edges_v1 {
            *edge = (f64::from(*edge) * gain).round() as i8;
        }
        Ok(self.score(&sample) >= MIN_SCORE)
    }
    pub fn matches(&self, img: &RgbImage, region: [u32; 4]) -> Result<bool> {
        Ok(self.score(&Self::extract(img, region)?) >= MIN_SCORE)
    }

    pub fn search_template(
        reference: &Template,
        image: &RgbImage,
        size: [u32; 2],
        area: [u32; 4],
    ) -> Result<Value> {
        Self::search_template_multiscale(reference, image, size, area, &[1.0])
    }
    pub fn search_template_multiscale(
        reference: &Template,
        image: &RgbImage,
        size: [u32; 2],
        area: [u32; 4],
        scales: &[f32],
    ) -> Result<Value> {
        let [tw, th] = size;
        let [x, y, w, h] = area;
        ensure!(
            !scales.is_empty() && scales.len() <= 8,
            "invalid template scales"
        );
        ensure!(
            scales
                .iter()
                .all(|s| s.is_finite() && (0.5..=2.0).contains(s)),
            "template scales must be between 0.5 and 2.0"
        );
        ensure!(
            (256..=16384).contains(&tw.saturating_mul(th))
                && x.saturating_add(w) <= image.width()
                && y.saturating_add(h) <= image.height(),
            "invalid template search area"
        );
        ensure!(
            reference.distinctive()
                && reference.edges_v1.len() == (tw.div_ceil(2) * th.div_ceil(2) * 2) as usize,
            "invalid reference dimensions"
        );
        let mut matches = 0;
        let mut budget = 64_000_000u64;
        let mut seen = std::collections::HashSet::new();
        let mut best = 0.0;
        let mut at = None;
        let mut best_scale = 1.0;
        for &scale in scales {
            let cw = ((tw as f32 * scale).round() as u32).max(2);
            let ch = ((th as f32 * scale).round() as u32).max(2);
            if cw > w || ch > h || !seen.insert((cw, ch)) {
                continue;
            }
            let cost = u64::from(w - cw + 1) * u64::from(h - ch + 1) * u64::from(tw * th);
            ensure!(cost <= budget, "narrow template search area");
            budget -= cost;
            for yy in y..=y + h - ch {
                for xx in x..=x + w - cw {
                    let candidate = if (cw, ch) == (tw, th) {
                        Self::extract(image, [xx, yy, tw, th])?
                    } else {
                        let crop = imageops::crop_imm(image, xx, yy, cw, ch).to_image();
                        let resized = imageops::resize(&crop, tw, th, FilterType::Nearest);
                        Self::extract(&resized, [0, 0, tw, th])?
                    };
                    let score = reference.score(&candidate);
                    if score >= MIN_SCORE {
                        matches += 1;
                    }
                    if score > best {
                        best = score;
                        at = Some([xx, yy, cw, ch]);
                        best_scale = scale;
                    }
                }
            }
        }
        ensure!(!seen.is_empty(), "template larger than search area");
        Ok(
            json!({"region":at,"scale":best_scale,"score":best,"min_score":MIN_SCORE,"matched":matches==1,"ambiguous":matches>1,"input_authorized":false}),
        )
    }
}

pub fn parse_ocr_scale(raw: Option<&Value>) -> Result<Option<u32>> {
    match raw {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            let s = v
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("ocr_scale must be 1 or 2"))?;
            ensure!(matches!(s, 1 | 2), "ocr_scale must be 1 or 2");
            Ok(Some(s as u32))
        }
    }
}

pub fn resolve_ocr_scale(w: u32, h: u32, explicit: Option<u32>) -> Result<u32> {
    let scale = explicit.unwrap_or(if w <= 512 && h <= 512 { 2 } else { 1 });
    ensure!(matches!(scale, 1 | 2), "ocr_scale must be 1 or 2");
    if scale == 2 {
        ensure!(
            w <= 2048 && h <= 2048,
            "ocr_scale: 2 requires region dimensions <= 2048x2048"
        );
    }
    Ok(scale)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrEngineMode {
    Auto,
    Onnx,
    Winrt,
}

impl OcrEngineMode {
    // An explicit language always wins. Callers decide whether a query permits a cached model default.
    pub(crate) fn language(self, args: &Value, allow_cached: bool) -> Option<&str> {
        args.get("ocr_language")
            .and_then(Value::as_str)
            .or_else(|| {
                (self == Self::Onnx || (allow_cached && crate::ocr_onnx::models_present()))
                    .then_some("multi")
            })
    }

    pub fn parse(raw: Option<&Value>) -> Result<Self> {
        use anyhow::Context;
        match raw {
            None | Some(Value::Null) => Ok(Self::Auto),
            Some(v) => match v
                .as_str()
                .context("ocr_engine must be 'auto', 'onnx', or 'winrt'")?
            {
                "auto" => Ok(Self::Auto),
                "onnx" => Ok(Self::Onnx),
                "winrt" => Ok(Self::Winrt),
                other => {
                    anyhow::bail!("ocr_engine must be 'auto', 'onnx', or 'winrt' (got {other})")
                }
            },
        }
    }
}

#[test]
fn language_defaults_do_not_force_a_model_lookup() {
    let empty = Value::Null;
    assert_eq!(OcrEngineMode::Auto.language(&empty, false), None);
    assert_eq!(OcrEngineMode::Winrt.language(&empty, false), None);
    assert_eq!(OcrEngineMode::Onnx.language(&empty, false), Some("multi"));
    let explicit = serde_json::json!({"ocr_language":"en"});
    assert_eq!(OcrEngineMode::Onnx.language(&explicit, true), Some("en"));
}

#[test]
fn ocr_engine_mode_parses_valid_and_rejects_invalid() {
    assert_eq!(OcrEngineMode::parse(None).unwrap(), OcrEngineMode::Auto);
    assert_eq!(
        OcrEngineMode::parse(Some(&Value::Null)).unwrap(),
        OcrEngineMode::Auto
    );
    for (name, mode) in [
        ("auto", OcrEngineMode::Auto),
        ("onnx", OcrEngineMode::Onnx),
        ("winrt", OcrEngineMode::Winrt),
    ] {
        assert_eq!(OcrEngineMode::parse(Some(&json!(name))).unwrap(), mode);
    }
    assert!(OcrEngineMode::parse(Some(&json!("tesseract"))).is_err());
    assert!(OcrEngineMode::parse(Some(&json!(true))).is_err());
}

pub fn observe(a: &RgbImage, b: &RgbImage, ocr: Option<(&str, bool)>) -> Result<Value> {
    observe_with_engine(a, b, ocr, None, OcrEngineMode::Auto)
}

pub fn observe_with_engine(
    a: &RgbImage,
    b: &RgbImage,
    ocr: Option<(&str, bool)>,
    ocr_scale: Option<u32>,
    engine: OcrEngineMode,
) -> Result<Value> {
    ensure!(a.dimensions() == b.dimensions(), "frame dimensions changed");
    if let Some((language, white)) = ocr {
        return read_text(a, b, language, white, ocr_scale, engine);
    }
    let (w, h) = a.dimensions();
    let region = [0, 0, w, h];
    let template = Template::extract(a, region)?;
    let score = template.score(&Template::extract(b, region)?);
    ensure!(score >= MIN_SCORE, "unstable or low contrast template");
    Ok(
        json!({"template":template,"sha256":template.digest(w,h),"score":score,"min_score":MIN_SCORE}),
    )
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

pub fn ocr_line_json(line: &OcrLine, origin: [u32; 2], window_size: Option<[u32; 2]>) -> Value {
    let wx = f64::from(origin[0]) + line.rect[0];
    let wy = f64::from(origin[1]) + line.rect[1];
    let cx_f = f64::from(origin[0]) + line.center[0];
    let cy_f = f64::from(origin[1]) + line.center[1];
    let cx = cx_f.round().max(0.0) as u32;
    let cy = cy_f.round().max(0.0) as u32;
    let mut item = json!({
        "text": line.text,
        "compact": line.compact,
        "rect": line.rect,
        "window_rect": [wx, wy, line.rect[2], line.rect[3]],
        "center": [cx, cy]
    });
    if let Some([win_w, win_h]) = window_size
        && win_w > 0
        && win_h > 0
    {
        let fw = f64::from(win_w);
        let fh = f64::from(win_h);
        item["norm_rect"] = json!([
            round4(wx / fw),
            round4(wy / fh),
            round4(line.rect[2] / fw),
            round4(line.rect[3] / fh)
        ]);
        item["norm_center"] = json!([round4(cx_f / fw), round4(cy_f / fh)]);
    }
    item
}

pub fn find_ocr_matches(
    lines: &[OcrLine],
    origin: [u32; 2],
    window_size: Option<[u32; 2]>,
    queries: &[String],
) -> Vec<Value> {
    let mut out = Vec::new();
    for q in queries {
        let nq = normalize_ocr_text(q);
        if nq.is_empty() {
            continue;
        }
        for line in lines {
            if line.compact.contains(&nq) {
                let mut item = ocr_line_json(line, origin, window_size);
                item["query"] = json!(q);
                out.push(item);
            }
        }
    }
    out
}

pub fn stable_ocr_lines(a: &[OcrLine], b: &[OcrLine], max_drift_px: f64) -> Vec<OcrLine> {
    let mut stable = Vec::new();
    for la in a {
        if la.compact.is_empty() {
            continue;
        }
        let matched = b.iter().any(|lb| {
            lb.compact == la.compact
                && (la.center[0] - lb.center[0]).hypot(la.center[1] - lb.center[1]) <= max_drift_px
        });
        if matched {
            stable.push(la.clone());
        }
    }
    stable
}

#[cfg(not(windows))]
pub fn recognize_ocr_single_scaled(
    _: &RgbImage,
    _: &str,
    _: bool,
    _: Option<u32>,
) -> Result<(String, Vec<OcrLine>, Vec<Value>)> {
    anyhow::bail!("OCR requires Windows")
}

#[cfg(windows)]
pub fn recognize_ocr_single_scaled(
    img: &RgbImage,
    language: &str,
    white: bool,
    ocr_scale: Option<u32>,
) -> Result<(String, Vec<OcrLine>, Vec<Value>)> {
    use anyhow::Context;
    use windows::{
        Globalization::Language,
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Security::Cryptography::CryptographicBuffer,
        core::HSTRING,
    };
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(String, OcrEngine)>> = const { std::cell::RefCell::new(None) };
    }
    let engine = CACHE.with(|cache| -> Result<OcrEngine> {
        if let Some((key, engine)) = cache.borrow().as_ref()
            && key == language
        {
            return Ok(engine.clone());
        }
        let lang = Language::CreateLanguage(&HSTRING::from(language))?;
        let engine =
            OcrEngine::TryCreateFromLanguage(&lang).context("Windows OCR language unavailable")?;
        cache.replace(Some((language.to_owned(), engine.clone())));
        Ok(engine)
    })?;
    let (w, h) = img.dimensions();
    // Upscale small UI crops (<= 512x512) by 2x automatically, or obey explicit ocr_scale (1|2).
    let scale = resolve_ocr_scale(w, h, ocr_scale)?;
    let border: u32 = if scale == 2 { 16 } else { 8 };
    let enhanced;
    let (input, pad) = if white {
        enhanced = RgbImage::from_fn(w + 2 * border, h + 2 * border, |x, y| {
            if x < border || y < border || x >= w + border || y >= h + border {
                return image::Rgb([255; 3]);
            }
            let p = img.get_pixel(x - border, y - border);
            let min = i32::from(p[0].min(p[1]).min(p[2]));
            image::Rgb([(128 + 4 * (200 - min)).clamp(0, 255) as u8; 3])
        });
        (&enhanced, 0u32)
    } else {
        (img, border)
    };
    let scaled_buf;
    let scaled: &RgbImage = if scale == 2 {
        scaled_buf = image::imageops::resize(
            input,
            input.width() * 2,
            input.height() * 2,
            image::imageops::FilterType::Triangle,
        );
        &scaled_buf
    } else {
        input
    };
    let (width, height) = (scaled.width() + 2 * pad, scaled.height() + 2 * pad);
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for px in pixels.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    for (x, y, p) in scaled.enumerate_pixels() {
        let i = (((y + pad) * width + x + pad) * 4) as usize;
        pixels[i..i + 3].copy_from_slice(&[p[2], p[1], p[0]]);
    }
    let buffer = CryptographicBuffer::CreateFromByteArray(&pixels)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
    )?;
    let result = engine.RecognizeAsync(&bitmap)?.get()?;
    let text = result.Text()?.to_string();
    let origin = if white {
        f64::from(border * scale)
    } else {
        f64::from(pad)
    };
    let scale_f = f64::from(scale);
    let lines_res = result.Lines()?;
    let mut boxes = Vec::new();
    let mut lines = Vec::new();
    for i in 0..lines_res.Size()? {
        let line_obj = lines_res.GetAt(i)?;
        let line_text = line_obj.Text()?.to_string();
        let words = line_obj.Words()?;
        let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
        let (mut max_x, mut max_y) = (0.0f64, 0.0f64);
        let mut any_word = false;
        for j in 0..words.Size()? {
            let word = words.GetAt(j)?;
            let r = word.BoundingRect()?;
            let rx = ((f64::from(r.X) - origin) / scale_f).max(0.0);
            let ry = ((f64::from(r.Y) - origin) / scale_f).max(0.0);
            let rw = f64::from(r.Width) / scale_f;
            let rh = f64::from(r.Height) / scale_f;
            min_x = min_x.min(rx);
            min_y = min_y.min(ry);
            max_x = max_x.max(rx + rw);
            max_y = max_y.max(ry + rh);
            any_word = true;
            boxes.push(json!({"text": word.Text()?.to_string(), "rect": [rx, ry, rw, rh]}));
        }
        if any_word {
            let lw = (max_x - min_x).max(0.0);
            let lh = (max_y - min_y).max(0.0);
            let trimmed = line_text.trim().to_owned();
            lines.push(OcrLine::new(trimmed, [min_x, min_y, lw, lh]));
        }
    }
    Ok((text.trim().to_owned(), lines, boxes))
}

pub fn recognize_ocr_with_engine(
    img: &RgbImage,
    language: &str,
    white: bool,
    ocr_scale: Option<u32>,
    engine: OcrEngineMode,
) -> Result<(String, Vec<OcrLine>, Vec<Value>, &'static str)> {
    match engine {
        OcrEngineMode::Onnx => crate::ocr_onnx::recognize_onnx(img),
        OcrEngineMode::Auto => {
            if cfg!(windows)
                && crate::ocr_onnx::models_present()
                && let Ok(res) = crate::ocr_onnx::recognize_onnx(img)
            {
                return Ok(res);
            }
            let (text, lines, boxes) =
                recognize_ocr_single_scaled(img, language, white, ocr_scale)?;
            Ok((text, lines, boxes, "winrt"))
        }
        OcrEngineMode::Winrt => {
            let (text, lines, boxes) =
                recognize_ocr_single_scaled(img, language, white, ocr_scale)?;
            Ok((text, lines, boxes, "winrt"))
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn observe_ocr_find(
    a: &RgbImage,
    b: &RgbImage,
    language: &str,
    white: bool,
    origin: [u32; 2],
    window_size: [u32; 2],
    queries: &[String],
    ocr_scale: Option<u32>,
    engine: OcrEngineMode,
) -> Result<Value> {
    ensure!(a.dimensions() == b.dimensions(), "frame dimensions changed");
    let (w, h) = a.dimensions();
    let effective_scale = resolve_ocr_scale(w, h, ocr_scale)?;
    let (_, lines_a, _, used) =
        recognize_ocr_with_engine(a, language, white, Some(effective_scale), engine)?;
    let (_, lines_b, _, second_engine) =
        recognize_ocr_with_engine(b, language, white, Some(effective_scale), engine)?;
    let stable = stable_ocr_lines(&lines_a, &lines_b, 4.0);
    let matches = if queries.is_empty() {
        Vec::new()
    } else {
        find_ocr_matches(&stable, origin, Some(window_size), queries)
    };
    let lines_json: Vec<Value> = stable
        .iter()
        .map(|l| ocr_line_json(l, origin, Some(window_size)))
        .collect();
    let full_text = stable
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let mut out = json!({
        "ocr_language": language,
        "ocr_engine_used": used,
        "white_text": white,
        "ocr_scale": effective_scale,
        "text": full_text,
        "line_count": lines_json.len(),
        "lines": lines_json,
        "reference_only": true,
        "input_authorized": false
    });
    if !queries.is_empty() {
        out["unique_button"] = if let [query] = queries
            && used == second_engine
        {
            unique_button(&lines_a, &lines_b, query, origin, window_size).unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        out["queries"] = json!(queries);
        out["matched"] = json!(!matches.is_empty());
        out["matches"] = json!(matches);
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub fn ocr_contains_in_frame(
    img: &RgbImage,
    language: &str,
    white: bool,
    origin: [u32; 2],
    window_size: Option<[u32; 2]>,
    queries: &[String],
    ocr_scale: Option<u32>,
    engine: OcrEngineMode,
) -> Result<Option<Value>> {
    let (_, lines, _, used) = recognize_ocr_with_engine(img, language, white, ocr_scale, engine)?;
    let mut matches = find_ocr_matches(&lines, origin, window_size, queries);
    if let Some(first) = matches.first_mut() {
        first["ocr_engine_used"] = json!(used);
    }
    Ok(matches.into_iter().next())
}

fn read_text(
    a: &RgbImage,
    b: &RgbImage,
    language: &str,
    white: bool,
    ocr_scale: Option<u32>,
    engine: OcrEngineMode,
) -> Result<Value> {
    let (w, h) = a.dimensions();
    let effective_scale = resolve_ocr_scale(w, h, ocr_scale)?;
    let (first, first_lines, first_boxes, used) =
        recognize_ocr_with_engine(a, language, white, Some(effective_scale), engine)?;
    let (second, _, second_boxes, _) =
        recognize_ocr_with_engine(b, language, white, Some(effective_scale), engine)?;
    ensure!(
        stable_words(&first_boxes, &second_boxes),
        "unstable OCR position"
    );
    ensure!(
        !first.is_empty() && first == second,
        "empty or unstable OCR text"
    );
    let lines_json: Vec<Value> = first_lines
        .iter()
        .map(|l| ocr_line_json(l, [0, 0], None))
        .collect();
    Ok(json!({
        "ocr_language": language,
        "ocr_engine_used": used,
        "white_text": white,
        "ocr_scale": effective_scale,
        "text": first,
        "boxes": first_boxes,
        "lines": lines_json,
        "reference_only": true
    }))
}

fn stable_words(a: &[Value], b: &[Value]) -> bool {
    !a.is_empty()
        && a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a["text"].is_string()
                && a["text"] == b["text"]
                && (0..4).all(|i: usize| {
                    a["rect"][i]
                        .as_f64()
                        .zip(b["rect"][i].as_f64())
                        .is_some_and(|(x, y)| (x - y).abs() <= 2.0)
                })
        })
}

#[test]
fn word_position_tolerance() {
    let word = |x| [json!({"text":"ok","rect":[x,2,4,8]})];
    assert!(stable_words(&word(0.0), &word(2.0)));
    assert!(!stable_words(&word(0.0), &word(2.1)));
    assert!(!stable_words(&[], &[]));

    assert_eq!(parse_ocr_scale(None).unwrap(), None);
    assert_eq!(parse_ocr_scale(Some(&json!(1))).unwrap(), Some(1));
    assert_eq!(parse_ocr_scale(Some(&json!(2))).unwrap(), Some(2));
    assert!(parse_ocr_scale(Some(&json!(3))).is_err());
    assert!(parse_ocr_scale(Some(&json!(0))).is_err());
    assert_eq!(resolve_ocr_scale(400, 120, None).unwrap(), 2);
    assert_eq!(resolve_ocr_scale(1920, 1080, None).unwrap(), 1);
    assert_eq!(resolve_ocr_scale(1920, 1080, Some(2)).unwrap(), 2);
    assert_eq!(resolve_ocr_scale(400, 120, Some(1)).unwrap(), 1);
    assert!(resolve_ocr_scale(2560, 1440, Some(2)).is_err());
}

#[test]
fn bounded_unique_search() -> Result<()> {
    let patch = RgbImage::from_fn(16, 16, |x, y| {
        image::Rgb([((x * 73 + y * 97 + x * y * 17) % 256) as u8; 3])
    });
    let t = Template::extract(&patch, [0, 0, 16, 16])?;
    let mut img = RgbImage::new(40, 22);
    imageops::replace(&mut img, &patch, 3, 5);
    let search = |im: &RgbImage, area| Template::search_template(&t, im, [16, 16], area);
    let found = search(&img, [0, 0, 40, 22])?;
    assert_eq!(found["region"], json!([3, 5, 16, 16]));
    assert_eq!(found["matched"], true);
    imageops::replace(&mut img, &patch, 23, 5);
    let duplicate = search(&img, [0, 0, 40, 22])?;
    assert_eq!(duplicate["ambiguous"], true);
    assert_eq!(duplicate["matched"], false);
    assert!(search(&img, [0, 0, 15, 16]).is_err());
    assert!(search(&img, [1, 0, 40, 22]).is_err());
    assert!(
        search(&RgbImage::new(520, 520), [0, 0, 520, 520])
            .unwrap_err()
            .to_string()
            .contains("narrow")
    );
    let big = imageops::resize(&patch, 32, 32, FilterType::Nearest);
    let scaled =
        Template::search_template_multiscale(&t, &big, [16, 16], [0, 0, 32, 32], &[1.0, 2.0, 2.0])?;
    assert_eq!(scaled["matched"], true);
    assert_eq!(scaled["scale"], 2.0);
    Ok(())
}

#[test]
fn color_blob_handles_rgb_hsv_wrap_selection_and_dual_frame_drift() -> Result<()> {
    // 1. RGB largest vs nearest_center vs unique
    let mut img = RgbImage::new(80, 60);
    // Larger yellow blob near top-left: [4..16, 4..16] => 12x12 = 144 px, centroid [10.0, 10.0]
    for y in 4..16 {
        for x in 4..16 {
            img.put_pixel(x, y, image::Rgb([250, 210, 20]));
        }
    }
    // Smaller yellow blob near center: [37..43, 27..33] => 6x6 = 36 px, centroid [40.0, 30.0]
    for y in 27..33 {
        for x in 37..43 {
            img.put_pixel(x, y, image::Rgb([250, 210, 20]));
        }
    }

    let base_spec = ColorBlobSpec {
        search_region: None,
        rgb_min: Some([220, 180, 0]),
        rgb_max: Some([255, 255, 60]),
        hsv_min: None,
        hsv_max: None,
        min_area: 16,
        max_area: None,
        aspect_range: Some([0.8, 1.25]),
        min_fill_ratio: Some(0.9),
        select: "largest".into(),
        reference_point: None,
        max_drift_px: 4.0,
    };
    base_spec.validate([80, 60])?;
    let largest = find_color_blob(&img, &base_spec, [0, 0, 80, 60], [100, 200])?;
    assert!(largest.matched);
    assert_eq!(largest.candidates, 2);
    let b = largest.blob.unwrap();
    assert_eq!(b.area, 144);
    assert_eq!(b.region, [104, 204, 12, 12]);
    assert!((b.centroid[0] - 110.0).abs() < 1e-6);
    assert!((b.centroid[1] - 210.0).abs() < 1e-6);

    let mut nearest_spec = base_spec.clone();
    nearest_spec.select = "nearest_center".into();
    let nearest = find_color_blob(&img, &nearest_spec, [0, 0, 80, 60], [0, 0])?;
    assert!(nearest.matched);
    assert_eq!(nearest.blob.unwrap().area, 36);

    let mut unique_spec = base_spec.clone();
    unique_spec.select = "unique".into();
    let unique = find_color_blob(&img, &unique_spec, [0, 0, 80, 60], [0, 0])?;
    assert!(!unique.matched);
    assert!(unique.ambiguous);
    assert_eq!(unique.candidates, 2);

    // 2. HSV wrap-around for red markers (hue 350..=15)
    let mut red_img = RgbImage::new(40, 40);
    for y in 10..20 {
        for x in 12..22 {
            // Two reds on opposite sides of 0 deg hue: (255, 10, 30) ~ 355 deg, (255, 30, 10) ~ 5 deg
            let px = if (x + y) % 2 == 0 {
                image::Rgb([255, 10, 30])
            } else {
                image::Rgb([255, 30, 10])
            };
            red_img.put_pixel(x, y, px);
        }
    }
    let red_spec = ColorBlobSpec {
        search_region: Some([0, 0, 40, 40]),
        rgb_min: None,
        rgb_max: None,
        hsv_min: Some([345, 180, 180]),
        hsv_max: Some([15, 255, 255]),
        min_area: 50,
        max_area: Some(200),
        aspect_range: None,
        min_fill_ratio: None,
        select: "unique".into(),
        reference_point: None,
        max_drift_px: 3.0,
    };
    red_spec.validate([40, 40])?;
    let red_res = confirm_color_blob(&red_img, &red_img, &red_spec, [0, 0, 40, 40], [0, 0])?;
    assert_eq!(red_res["matched"], true);
    assert_eq!(red_res["area"], 100);
    assert_eq!(red_res["drift_px"], 0.0);

    // 3. Dual-frame drift rejection
    let mut shifted = RgbImage::new(40, 40);
    for y in 10..20 {
        for x in 18..28 {
            shifted.put_pixel(x, y, image::Rgb([255, 10, 30]));
        }
    }
    assert!(confirm_color_blob(&red_img, &shifted, &red_spec, [0, 0, 40, 40], [0, 0]).is_err());

    // 4. Empty image returns matched=false cleanly
    let blank = RgbImage::new(40, 40);
    let empty = confirm_color_blob(&blank, &blank, &red_spec, [0, 0, 40, 40], [0, 0])?;
    assert_eq!(empty["matched"], false);
    assert_eq!(empty["ambiguous"], false);

    // 5. Validation rejects missing color bounds or inverted RGB
    let mut bad = red_spec.clone();
    bad.hsv_min = None;
    bad.hsv_max = None;
    assert!(bad.validate([40, 40]).is_err());
    bad.rgb_min = Some([200, 0, 0]);
    bad.rgb_max = Some([100, 255, 255]);
    assert!(bad.validate([40, 40]).is_err());
    Ok(())
}

#[test]
fn minimap_heading_estimates_cone_radial_peak_waypoint_and_rejects_uniform_ring() -> Result<()> {
    assert!((shortest_angle_diff(90.0, 0.0) - 90.0).abs() < 1e-6);
    assert!((shortest_angle_diff(270.0, 0.0) + 90.0).abs() < 1e-6);
    assert!((shortest_angle_diff(10.0, 350.0) - 20.0).abs() < 1e-6);
    assert!((shortest_angle_diff(350.0, 10.0) + 20.0).abs() < 1e-6);

    // Draw a 100x100 minimap with a cyan FoV cone pointing at 135 deg (South-East)
    // and a yellow waypoint marker directly East (90 deg) at distance 35 px from center (50, 50).
    let draw_cone = |heading_deg: f64, half_width_deg: f64| -> RgbImage {
        let mut img = RgbImage::new(100, 100);
        for y in 0..100u32 {
            for x in 0..100u32 {
                let dx = (f64::from(x) + 0.5) - 50.0;
                let dy = (f64::from(y) + 0.5) - 50.0;
                let r = dx.hypot(dy);
                if (6.0..=26.0).contains(&r) {
                    let ang =
                        compass_bearing_deg([50.0, 50.0], [f64::from(x) + 0.5, f64::from(y) + 0.5]);
                    if shortest_angle_diff(ang, heading_deg).abs() <= half_width_deg {
                        img.put_pixel(x, y, image::Rgb([40, 220, 250]));
                    }
                }
            }
        }
        // Yellow waypoint blob centered at (85, 50) => 90 deg East, distance 35 px
        for y in 47..53 {
            for x in 82..88 {
                img.put_pixel(x, y, image::Rgb([255, 220, 30]));
            }
        }
        img
    };

    let spec = MinimapHeadingSpec {
        region: [0, 0, 100, 100],
        center: Some([50.0, 50.0]),
        inner_radius: 5.0,
        outer_radius: Some(30.0),
        rgb_min: Some([0, 180, 200]),
        rgb_max: Some([100, 255, 255]),
        hsv_min: None,
        hsv_max: None,
        mode: "cone".into(),
        min_pixels: 12,
        min_confidence: 0.4,
        max_drift_deg: 5.0,
        target_min_radius: 0.0,
        target_max_radius: None,
        exclude_target_mask: true,
        target_blob: Some(ColorBlobSpec {
            search_region: None,
            rgb_min: Some([220, 190, 0]),
            rgb_max: Some([255, 255, 80]),
            hsv_min: None,
            hsv_max: None,
            min_area: 16,
            max_area: None,
            aspect_range: None,
            min_fill_ratio: None,
            select: "largest".into(),
            reference_point: None,
            max_drift_px: 3.0,
        }),
    };
    let validated = spec.validate([100, 100])?;
    let frame = draw_cone(135.0, 30.0);
    let confirmed = confirm_minimap_heading(&frame, &frame, &spec, &validated, [0, 0])?;
    assert_eq!(confirmed["matched"], true);
    let est = confirmed["heading_deg"].as_f64().unwrap();
    assert!(
        shortest_angle_diff(est, 135.0).abs() < 2.0,
        "expected ~135 deg, got {est}"
    );
    assert!(confirmed["confidence"].as_f64().unwrap() > 0.85);
    assert_eq!(confirmed["target"]["matched"], true);
    let bearing = confirmed["target"]["bearing_deg"].as_f64().unwrap();
    assert!(
        shortest_angle_diff(bearing, 90.0).abs() < 1.5,
        "expected ~90 deg, got {bearing}"
    );
    let dist = confirmed["target"]["distance_px"].as_f64().unwrap();
    assert!((dist - 35.0).abs() < 1.0);
    // Turning from 135 deg (SE) to 90 deg (E) requires turning left (-45 deg).
    let turn = confirmed["target"]["turn_error_deg"].as_f64().unwrap();
    assert!((turn + 45.0).abs() < 2.5, "expected ~-45 deg, got {turn}");

    // Dual-frame drift check rejects >5 deg heading jump
    let rotated = draw_cone(160.0, 30.0);
    assert!(confirm_minimap_heading(&frame, &rotated, &spec, &validated, [0, 0]).is_err());

    // Radial peak mode handles a full round base + pointy arrow tip pointing North-West (315 deg)
    let mut arrow_img = RgbImage::new(100, 100);
    for y in 0..100u32 {
        for x in 0..100u32 {
            let dx = (f64::from(x) + 0.5) - 50.0;
            let dy = (f64::from(y) + 0.5) - 50.0;
            let r = dx.hypot(dy);
            let ang = compass_bearing_deg([50.0, 50.0], [f64::from(x) + 0.5, f64::from(y) + 0.5]);
            let in_base = (5.0..=10.0).contains(&r);
            let in_tip =
                (10.0..=24.0).contains(&r) && shortest_angle_diff(ang, 315.0).abs() <= 14.0;
            if in_base || in_tip {
                arrow_img.put_pixel(x, y, image::Rgb([40, 220, 250]));
            }
        }
    }
    let mut peak_spec = spec.clone();
    peak_spec.mode = "radial_peak".into();
    peak_spec.target_blob = None;
    let peak_val = peak_spec.validate([100, 100])?;
    let peak_res = estimate_minimap_heading(&arrow_img, &peak_spec, &peak_val, [0, 0])?;
    assert!(peak_res.matched);
    let peak_ang = peak_res.heading_deg.unwrap();
    assert!(
        shortest_angle_diff(peak_ang, 315.0).abs() < 4.0,
        "expected ~315 deg, got {peak_ang}"
    );

    // Uniform full ring has ~0 directional confidence and must be rejected as unmatched
    let ring = draw_cone(0.0, 180.0);
    let ring_cone = estimate_minimap_heading(&ring, &spec, &validated, [0, 0])?;
    assert!(!ring_cone.matched);
    let ring_peak = estimate_minimap_heading(&ring, &peak_spec, &peak_val, [0, 0])?;
    assert!(!ring_peak.matched);

    // Target annulus masks out both a same-color center player icon and a corner HUD icon outside the circular rim.
    let mut coll_img = RgbImage::new(100, 100);
    for y in 47..53 {
        for x in 47..53 {
            coll_img.put_pixel(x, y, image::Rgb([40, 210, 250])); // center player arrow (r <= 4.3)
        }
    }
    for y in 2..8 {
        for x in 2..8 {
            coll_img.put_pixel(x, y, image::Rgb([40, 210, 250])); // corner HUD button (r ~ 64)
        }
    }
    for y in 47..53 {
        for x in 82..88 {
            coll_img.put_pixel(x, y, image::Rgb([40, 210, 250])); // true quest marker at East (r = 35)
        }
    }
    let mut ann_spec = spec.clone();
    ann_spec.target_min_radius = 10.0;
    ann_spec.target_max_radius = Some(46.0);
    ann_spec.target_blob = Some(ColorBlobSpec {
        search_region: None,
        rgb_min: Some([0, 180, 200]),
        rgb_max: Some([100, 255, 255]),
        hsv_min: None,
        hsv_max: None,
        min_area: 16,
        max_area: None,
        aspect_range: None,
        min_fill_ratio: None,
        select: "unique".into(),
        reference_point: None,
        max_drift_px: 3.0,
    });
    let ann_val = ann_spec.validate([100, 100])?;
    let ann_res = estimate_minimap_heading(&coll_img, &ann_spec, &ann_val, [0, 0])?;
    let ann_target = ann_res.target.expect("target reading");
    assert!(
        ann_target.matched && !ann_target.ambiguous && ann_target.candidates == 1,
        "annulus must isolate the single quest marker from center player arrow and corner HUD button"
    );
    assert!((ann_target.distance_px.unwrap() - 35.0).abs() < 1.0);

    // Target-mask exclusion prevents an overlapping target icon inside the heading ring
    // from corrupting player heading when its hue/RGB overlaps heading color bounds.
    let mut overlap_img = draw_cone(180.0, 25.0);
    // Draw a big bright green-cyan marker directly North (0 deg) at r=18 inside the heading ring
    for y in 26..38 {
        for x in 44..56 {
            overlap_img.put_pixel(x, y, image::Rgb([30, 240, 210]));
        }
    }
    let mut excl_spec = spec.clone();
    excl_spec.target_blob = Some(ColorBlobSpec {
        search_region: None,
        rgb_min: Some([20, 230, 200]),
        rgb_max: Some([40, 255, 220]),
        hsv_min: None,
        hsv_max: None,
        min_area: 16,
        max_area: None,
        aspect_range: None,
        min_fill_ratio: None,
        select: "largest".into(),
        reference_point: None,
        max_drift_px: 3.0,
    });
    excl_spec.exclude_target_mask = false;
    let excl_val = excl_spec.validate([100, 100])?;
    let unmasked = estimate_minimap_heading(&overlap_img, &excl_spec, &excl_val, [0, 0])?;
    excl_spec.exclude_target_mask = true;
    let masked = estimate_minimap_heading(&overlap_img, &excl_spec, &excl_val, [0, 0])?;
    assert!(masked.matched);
    assert!(
        shortest_angle_diff(masked.heading_deg.unwrap(), 180.0).abs() < 3.0,
        "masked heading should stay ~180 deg, got {:?}",
        masked.heading_deg
    );
    assert!(
        masked.confidence > unmasked.confidence + 0.1,
        "target mask exclusion must boost heading confidence ({:.3} vs {:.3})",
        masked.confidence,
        unmasked.confidence
    );

    // OCR text normalization, line query matching, and dual-frame stability
    assert_eq!(normalize_ocr_text("跳 过\t"), "跳过");
    assert_eq!(normalize_ocr_text("Start Game"), "startgame");
    let lines_a = vec![
        OcrLine {
            text: "跳 过".into(),
            compact: normalize_ocr_text("跳 过"),
            rect: [10.0, 20.0, 60.0, 24.0],
            center: [40.0, 32.0],
        },
        OcrLine {
            text: "9999".into(),
            compact: "9999".into(),
            rect: [100.0, 100.0, 40.0, 20.0],
            center: [120.0, 110.0],
        },
    ];
    let lines_b = vec![
        OcrLine {
            text: "跳 过".into(),
            compact: normalize_ocr_text("跳 过"),
            rect: [11.0, 20.0, 60.0, 24.0],
            center: [41.0, 32.0],
        },
        OcrLine {
            text: "8888".into(),
            compact: "8888".into(),
            rect: [100.0, 100.0, 40.0, 20.0],
            center: [120.0, 110.0],
        },
    ];
    let stable = stable_ocr_lines(&lines_a, &lines_b, 4.0);
    assert_eq!(stable.len(), 1);
    assert_eq!(stable[0].compact, "跳过");
    let hits = find_ocr_matches(
        &stable,
        [1700, 40],
        Some([1920, 1080]),
        &["跳过".into(), "完成".into()],
    );
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["query"], "跳过");
    assert_eq!(hits[0]["center"], json!([1740, 72]));
    assert_eq!(hits[0]["norm_center"], json!([0.9063, 0.0667]));
    assert_eq!(
        hits[0]["norm_rect"],
        json!([0.8906, 0.0556, 0.0313, 0.0222])
    );
    Ok(())
}

fn unique_button(
    a: &[OcrLine],
    b: &[OcrLine],
    query: &str,
    origin: [u32; 2],
    size: [u32; 2],
) -> Option<Value> {
    let q = normalize_ocr_text(query);
    if q.is_empty() {
        return None;
    }
    let mut found: Option<[f64; 2]> = None;
    for frame in [a, b] {
        let mut hits = frame.iter().filter(|line| line.compact.contains(&q));
        let line = hits.next()?;
        if hits.next().is_some() || line.compact != q {
            return None;
        }
        for i in 0..2 {
            let p = line.center[i].round() + f64::from(origin[i]);
            if !p.is_finite() || line.center[i] < 0.0 || p >= f64::from(size[i]) {
                return None;
            }
        }
        if let Some([x, y]) = found
            && (line.center[0] - x).hypot(line.center[1] - y) >= 5.0
        {
            return None;
        }
        found = Some(line.center);
    }
    let line = b.iter().find(|line| line.compact == q)?;
    Some(ocr_line_json(line, origin, Some(size)))
}

#[test]
fn dynamic_button_rejects_one_frame_duplicates_and_drift() {
    let line = |x| OcrLine {
        text: "前往".into(),
        compact: "前往".into(),
        rect: [x - 2.0, 1.0, 4.0, 4.0],
        center: [x, 3.0],
    };
    let locate = |a: &[OcrLine], b: &[OcrLine]| unique_button(a, b, "前往", [10, 10], [100, 100]);
    assert_eq!(
        locate(&[line(10.)], &[line(14.)]).unwrap()["center"],
        json!([24, 13])
    );
    assert!(locate(&[line(10.), line(20.)], &[line(10.)]).is_none());
    assert!(locate(&[line(10.)], &[line(10.), line(20.)]).is_none());
    assert!(locate(&[line(10.)], &[line(15.)]).is_none());
    assert!(locate(&[line(90.)], &[line(90.)]).is_none());
    assert!(locate(&[], &[line(10.)]).is_none());
}

#[test]
fn overlay_keeps_polarity_and_shape() -> Result<()> {
    let image = |base: u8, contrast: u8, vertical: bool| {
        RgbImage::from_fn(24, 24, |x, y| {
            let pos = if vertical { y } else { x };
            image::Rgb([base + contrast * (pos % 2) as u8; 3])
        })
    };
    let r = [0, 0, 24, 24];
    let dark = image(10, 40, false);
    let bright = image(230, 10, false);
    let template = Template::extract(&dark, r)?;
    assert!(template.matches_overlay(&dark, r)?);
    assert!(!template.matches(&bright, r)?);
    assert!(template.matches_overlay(&bright, r)?);
    assert!(!template.matches_overlay(&image(230, 0, false), r)?);
    assert!(!template.matches_overlay(&image(230, 10, true), r)?);
    assert!(!template.matches_overlay(&image(230, 10, false), [0, 0, 20, 20])?);
    Ok(())
}

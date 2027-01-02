//! Shared visual targeting and relative motion adapters for both closed loops.
use super::{commands, geometry};
use crate::recognition::{ColorBlobSpec, Template, find_color_blob};
use crate::{
    frames::Target,
    yomori::{Backend, Local},
};
use anyhow::bail;
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

#[derive(Debug, Clone)]
pub(crate) enum Detection {
    Matched {
        centroid: [f64; 2],
        region: [u32; 4],
        area_px: u32,
        metric: f64,
    },
    Ambiguous {
        candidates: usize,
    },
    Lost,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TemplateAlignSpec {
    reference: Template,
    size: [u32; 2],
    search_region: [u32; 4],
    #[serde(default)]
    scales: Option<Vec<f32>>,
}

pub(super) enum Matcher {
    ColorBlob {
        spec: ColorBlobSpec,
        area: [u32; 4],
    },
    Template {
        spec: TemplateAlignSpec,
        scales: Vec<f32>,
    },
}

impl Matcher {
    pub(super) fn parse(
        args: &Value,
        frame_size: [u32; 2],
        reference_point: [f64; 2],
    ) -> Result<Self> {
        match (args.get("color_blob"), args.get("template")) {
            (Some(raw), None) => {
                let mut spec: ColorBlobSpec = serde_json::from_value(raw.clone())?;
                if let Some(base) = args.get("base_size") {
                    ensure!(
                        spec.search_region.is_some()
                            || spec.reference_point.is_some()
                            || args.get("reference_point").is_some(),
                        "base_size requires color_blob.search_region or reference_point"
                    );
                    if let Some(sr) = spec.search_region {
                        spec.search_region = Some(geometry::map_region(
                            &json!({"region":sr,"base_size":base}),
                            frame_size,
                        )?);
                    }
                    if let Some(point) = spec.reference_point {
                        spec.reference_point = Some(scale_point(point, base, frame_size)?);
                    }
                }
                spec.reference_point.get_or_insert(reference_point);
                let area = spec.validate(frame_size)?;
                Ok(Self::ColorBlob { spec, area })
            }
            (None, Some(raw)) => {
                ensure!(
                    args.get("base_size").is_none(),
                    "use native coordinates for template alignment"
                );
                let spec: TemplateAlignSpec = serde_json::from_value(raw.clone())?;
                ensure!(
                    (256..=16384).contains(&spec.size[0].saturating_mul(spec.size[1])),
                    "template size must contain 256..=16384 pixels"
                );
                let [sx, sy, sw, sh] = spec.search_region;
                ensure!(
                    sw >= spec.size[0]
                        && sh >= spec.size[1]
                        && sx.saturating_add(sw) <= frame_size[0]
                        && sy.saturating_add(sh) <= frame_size[1],
                    "template search_region invalid or outside window"
                );
                let scales = spec.scales.clone().unwrap_or_else(|| vec![1.0]);
                ensure!(
                    !scales.is_empty()
                        && scales.len() <= 8
                        && scales
                            .iter()
                            .all(|s| s.is_finite() && (0.5..=2.0).contains(s)),
                    "template.scales must have 1..=8 values in 0.5..=2.0"
                );
                Ok(Self::Template { spec, scales })
            }
            _ => bail!("specify either color_blob or template"),
        }
    }
    pub(super) fn kind_name(&self) -> &'static str {
        match self {
            Self::ColorBlob { .. } => "color_blob",
            Self::Template { .. } => "template",
        }
    }
    pub(super) fn capture_area(&self) -> [u32; 4] {
        match self {
            Self::ColorBlob { area, .. } => *area,
            Self::Template { spec, .. } => spec.search_region,
        }
    }
    pub(super) fn detect(&self, img: &RgbImage) -> Result<Detection> {
        let [x, y, ..] = self.capture_area();
        self.detect_in_frame(img, [x, y])
    }
    pub(super) fn detect_in_frame(&self, img: &RgbImage, origin: [u32; 2]) -> Result<Detection> {
        let [x, y, w, h] = self.capture_area();
        let outside = || format!("{} area outside captured frame", self.kind_name());
        let local = [
            x.checked_sub(origin[0]).with_context(outside)?,
            y.checked_sub(origin[1]).with_context(outside)?,
            w,
            h,
        ];
        match self {
            Self::ColorBlob { spec, .. } => {
                let res = find_color_blob(img, spec, local, origin)?;
                if res.ambiguous {
                    Ok(Detection::Ambiguous {
                        candidates: res.candidates,
                    })
                } else if let Some(blob) = res.blob {
                    Ok(Detection::Matched {
                        centroid: blob.centroid,
                        region: blob.region,
                        area_px: blob.area,
                        metric: f64::from(blob.area),
                    })
                } else {
                    Ok(Detection::Lost)
                }
            }
            Self::Template { spec, scales } => {
                let res = Template::search_template_multiscale(
                    &spec.reference,
                    img,
                    spec.size,
                    local,
                    scales,
                )?;
                if res["ambiguous"] == true {
                    return Ok(Detection::Ambiguous { candidates: 2 });
                }
                if res["matched"] != true {
                    return Ok(Detection::Lost);
                }
                let [rx, ry, rw, rh]: [u32; 4] = serde_json::from_value(res["region"].clone())?;
                let region = [
                    origin[0].saturating_add(rx),
                    origin[1].saturating_add(ry),
                    rw,
                    rh,
                ];
                let centroid = [
                    f64::from(region[0]) + f64::from(rw) / 2.0,
                    f64::from(region[1]) + f64::from(rh) / 2.0,
                ];
                // Navigation needs the footprint, never the match score, to infer distance.
                Ok(Detection::Matched {
                    centroid,
                    region,
                    area_px: rw * rh,
                    metric: res["score"].as_f64().unwrap_or(0.0),
                })
            }
        }
    }
}

pub(super) fn parse_positive_f64(
    args: &Value,
    field: &str,
    default: f64,
    lo: f64,
    hi: f64,
) -> Result<f64> {
    match args.get(field) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => {
            let n = v
                .as_f64()
                .with_context(|| format!("{field} must be a number"))?;
            ensure!(
                n.is_finite() && (lo..=hi).contains(&n),
                "{field} must be in {lo}..={hi}"
            );
            Ok(n)
        }
    }
}
fn scale_point([x, y]: [f64; 2], base: &Value, size: [u32; 2]) -> Result<[f64; 2]> {
    let [w, h]: [u32; 2] = serde_json::from_value(base.clone())?;
    ensure!(
        (8..=8192).contains(&w) && (8..=8192).contains(&h),
        "invalid base_size"
    );
    Ok([
        x * f64::from(size[0]) / f64::from(w),
        y * f64::from(size[1]) / f64::from(h),
    ])
}
pub(super) fn parse_reference_point(args: &Value, frame_size: [u32; 2]) -> Result<[f64; 2]> {
    let Some(raw) = args.get("reference_point") else {
        return Ok(frame_size.map(|d| f64::from(d) / 2.0));
    };
    let mut pt: [f64; 2] =
        serde_json::from_value(raw.clone()).context("reference_point must be [x, y]")?;
    ensure!(
        pt.iter().all(|v| v.is_finite() && *v >= 0.0),
        "reference_point coordinates must be finite and non-negative"
    );
    if let Some(base) = args.get("base_size") {
        pt = scale_point(pt, base, frame_size)?;
    }
    ensure!(
        pt[0] <= f64::from(frame_size[0]) && pt[1] <= f64::from(frame_size[1]),
        "reference_point outside window"
    );
    Ok(pt)
}

#[derive(Clone)]
pub(super) struct RelativeDispatchOpts {
    pub(super) steps: Option<u32>,
    pub(super) step_delay_ms: Option<u64>,
    pub(super) button: Option<String>,
    pub(super) settle_ms: u64,
}
impl RelativeDispatchOpts {
    pub(super) fn parse(args: &Value) -> Result<Self> {
        let steps = match args.get("steps") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let raw = v.as_u64().context("steps must be an integer")?;
                ensure!((1..=100).contains(&raw), "steps must be 1..=100");
                Some(raw as u32)
            }
        };
        let step_delay_ms = match args.get("step_delay_ms") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let raw = v.as_u64().context("step_delay_ms must be an integer")?;
                ensure!(raw <= 200, "step_delay_ms must be 0..=200");
                Some(raw)
            }
        };
        let eff_steps = u64::from(steps.unwrap_or(1));
        let eff_delay = step_delay_ms.unwrap_or(if eff_steps > 1 { 8 } else { 0 });
        ensure!(
            eff_steps.saturating_sub(1).saturating_mul(eff_delay) <= 6000,
            "total move_relative step delay must be <= 6000ms"
        );
        let button = match args.get("button") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let btn = v.as_str().context("button must be a string")?;
                ensure!(
                    matches!(btn, "left" | "right" | "middle"),
                    "button must be left, right, or middle"
                );
                Some(btn.to_owned())
            }
        };
        let settle_ms = match args.get("settle_ms") {
            None | Some(Value::Null) => 0,
            Some(v) => {
                let raw = v.as_u64().context("settle_ms must be an integer")?;
                ensure!(raw <= 500, "settle_ms must be 0..=500");
                raw
            }
        };
        Ok(Self {
            steps,
            step_delay_ms,
            button,
            settle_ms,
        })
    }
}

pub(super) fn dispatch_relative_v2(
    api: &Local,
    guard: &Path,
    t: &Target,
    has_stop: bool,
    dx: i32,
    dy: i32,
    opts: &RelativeDispatchOpts,
) -> Result<Value> {
    let channel_id = &t.channel_id;
    let mut payload = json!({"action":"move_relative", "channel":channel_id, "dx":dx,"dy":dy});
    if let Some(s) = opts.steps {
        payload["steps"] = json!(s);
    }
    if let Some(d) = opts.step_delay_ms {
        payload["step_delay_ms"] = json!(d);
    }
    if let Some(b) = opts.button.as_deref() {
        payload["button"] = json!(b);
    }
    let request = commands::Request::prepare(
        api.protocol()?.input_commands,
        &t.channel_id,
        t.process_exe.as_deref(),
        t.window_ref.as_deref(),
        t.client_origin,
        &payload,
    )?;
    crate::exploration_evidence::request(&payload, true)?;
    request.mark(guard)?;
    match request.send(api) {
        Ok(_) => {
            let _ = fs::remove_file(guard);
            if opts.settle_ms > 0 {
                std::thread::sleep(Duration::from_millis(opts.settle_ms));
            }
            Ok(json!({"action":"move_relative", "dx":dx, "dy":dy, "button":opts.button}))
        }
        Err(err) => {
            if commands::settled_failure(&err) {
                fs::remove_file(guard)?;
            } else if has_stop {
                let _ = api.call(
                    "yomori_stop",
                    json!({"channel":channel_id,"stop_queue":false}),
                );
            }
            Err(err)
        }
    }
}

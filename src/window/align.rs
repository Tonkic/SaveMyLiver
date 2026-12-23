//! Generic visual-servoing camera/target alignment using Yomori's relative mouse input.
//! Purely game-agnostic: locates any caller-specified color blob or edge template on live
//! D3D11/PNG frames and iteratively steers it toward a reference point (default client center).
use super::*;
use crate::recognition::{ColorBlobSpec, Template, find_color_blob};
use anyhow::bail;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AxisMode {
    Xy,
    XOnly,
    YOnly,
}

impl AxisMode {
    pub(super) fn parse(raw: Option<&str>) -> Result<Self> {
        match raw.unwrap_or("xy") {
            "xy" => Ok(Self::Xy),
            "x_only" => Ok(Self::XOnly),
            "y_only" => Ok(Self::YOnly),
            other => bail!("axis must be xy, x_only, or y_only (got {other})"),
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::XOnly => "x_only",
            Self::YOnly => "y_only",
        }
    }

    fn uses_x(self) -> bool {
        matches!(self, Self::Xy | Self::XOnly)
    }

    fn uses_y(self) -> bool {
        matches!(self, Self::Xy | Self::YOnly)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ServoConfig {
    pub reference_point: [f64; 2],
    pub axis: AxisMode,
    pub deadzone_x: f64,
    pub deadzone_y: f64,
    pub gain_x: f64,
    pub gain_y: f64,
    pub invert_x: bool,
    pub invert_y: bool,
    pub max_step_delta: i32,
    pub max_iterations: u32,
    pub stall_limit: u32,
}

#[derive(Debug, Clone)]
pub(crate) enum Detection {
    Matched {
        centroid: [f64; 2],
        region: [u32; 4],
        metric: f64,
    },
    Ambiguous {
        candidates: usize,
    },
    Lost,
}

#[derive(Debug, Clone)]
pub(crate) struct AxisCalibration {
    pub pixel_shift: f64,
    pub recommended_gain: f64,
    pub recommended_invert: bool,
}

pub(crate) fn compute_axis_calibration(
    pulse: i32,
    before: f64,
    after: f64,
) -> Option<AxisCalibration> {
    if pulse == 0 || !before.is_finite() || !after.is_finite() {
        return None;
    }
    let pixel_shift = after - before;
    if pixel_shift.abs() < 2.0 {
        return None;
    }
    // Standard 3D camera: positive mouse delta shifts world targets negatively on screen.
    let recommended_gain = (f64::from(pulse).abs() / pixel_shift.abs()).clamp(0.01, 20.0);
    let recommended_invert = (f64::from(pulse) * pixel_shift) > 0.0;
    Some(AxisCalibration {
        pixel_shift,
        recommended_gain,
        recommended_invert,
    })
}

pub(crate) struct ServoController {
    cfg: ServoConfig,
    prev_err: Option<[f64; 2]>,
    damping: [f64; 2],
}

impl ServoController {
    pub(crate) fn new(cfg: ServoConfig) -> Self {
        Self {
            cfg,
            prev_err: None,
            damping: [1.0, 1.0],
        }
    }

    pub(crate) fn in_deadzone(&self, err: [f64; 2]) -> bool {
        let x_ok = !self.cfg.axis.uses_x() || err[0].abs() <= self.cfg.deadzone_x;
        let y_ok = !self.cfg.axis.uses_y() || err[1].abs() <= self.cfg.deadzone_y;
        x_ok && y_ok
    }

    pub(crate) fn next_delta(&mut self, err: [f64; 2]) -> [i32; 2] {
        let max_step = f64::from(self.cfg.max_step_delta);
        let compute_axis = |idx: usize,
                            active: bool,
                            deadzone: f64,
                            gain: f64,
                            invert: bool,
                            damping: &mut [f64; 2],
                            prev: Option<[f64; 2]>|
         -> i32 {
            if !active || err[idx].abs() <= deadzone {
                return 0;
            }
            if let Some(p) = prev
                && p[idx] * err[idx] < 0.0
            {
                damping[idx] = (damping[idx] * 0.5).max(0.125);
            }
            let sign = if invert { -1.0 } else { 1.0 };
            let raw = sign * err[idx] * gain * damping[idx];
            let clamped = raw.round().clamp(-max_step, max_step) as i32;
            if clamped == 0 {
                if sign * err[idx] > 0.0 { 1 } else { -1 }
            } else {
                clamped
            }
        };
        let prev = self.prev_err;
        let dx = compute_axis(
            0,
            self.cfg.axis.uses_x(),
            self.cfg.deadzone_x,
            self.cfg.gain_x,
            self.cfg.invert_x,
            &mut self.damping,
            prev,
        );
        let dy = compute_axis(
            1,
            self.cfg.axis.uses_y(),
            self.cfg.deadzone_y,
            self.cfg.gain_y,
            self.cfg.invert_y,
            &mut self.damping,
            prev,
        );
        self.prev_err = Some(err);
        [dx, dy]
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ServoReport {
    pub aligned: bool,
    pub reason: &'static str,
    pub iterations: u32,
    pub frames: u32,
    pub final_centroid: Option<[f64; 2]>,
    pub final_region: Option<[u32; 4]>,
    pub final_error: Option<[f64; 2]>,
    pub ambiguous_candidates: Option<usize>,
    pub steps: Vec<Value>,
}

pub(crate) fn run_servo_loop<O, M, C>(
    cfg: ServoConfig,
    mut observe: O,
    mut move_rel: M,
    check_abort: C,
) -> Result<ServoReport>
where
    O: FnMut() -> Result<Detection>,
    M: FnMut(i32, i32) -> Result<()>,
    C: Fn() -> Result<()>,
{
    let mut ctrl = ServoController::new(cfg.clone());
    let mut frames = 0u32;
    let mut iterations = 0u32;
    let mut stall_count = 0u32;
    let mut steps = Vec::new();

    check_abort()?;
    let mut current = observe()?;
    frames += 1;

    loop {
        check_abort()?;
        match current {
            Detection::Lost => {
                return Ok(ServoReport {
                    aligned: false,
                    reason: "target_lost",
                    iterations,
                    frames,
                    final_centroid: None,
                    final_region: None,
                    final_error: None,
                    ambiguous_candidates: None,
                    steps,
                });
            }
            Detection::Ambiguous { candidates } => {
                return Ok(ServoReport {
                    aligned: false,
                    reason: "target_ambiguous",
                    iterations,
                    frames,
                    final_centroid: None,
                    final_region: None,
                    final_error: None,
                    ambiguous_candidates: Some(candidates),
                    steps,
                });
            }
            Detection::Matched {
                centroid,
                region,
                metric,
            } => {
                let err = [
                    centroid[0] - cfg.reference_point[0],
                    centroid[1] - cfg.reference_point[1],
                ];
                if ctrl.in_deadzone(err) {
                    // Dual-frame confirmation without moving: confirm target stays inside deadzone.
                    check_abort()?;
                    let confirm = observe()?;
                    frames += 1;
                    match confirm {
                        Detection::Matched {
                            centroid: c2,
                            region: r2,
                            ..
                        } => {
                            let err2 = [
                                c2[0] - cfg.reference_point[0],
                                c2[1] - cfg.reference_point[1],
                            ];
                            if ctrl.in_deadzone(err2) {
                                return Ok(ServoReport {
                                    aligned: true,
                                    reason: "aligned",
                                    iterations,
                                    frames,
                                    final_centroid: Some(c2),
                                    final_region: Some(r2),
                                    final_error: Some(err2),
                                    ambiguous_candidates: None,
                                    steps,
                                });
                            }
                            current = Detection::Matched {
                                centroid: c2,
                                region: r2,
                                metric,
                            };
                            continue;
                        }
                        other => {
                            current = other;
                            continue;
                        }
                    }
                }
                if iterations >= cfg.max_iterations {
                    return Ok(ServoReport {
                        aligned: false,
                        reason: "max_iterations",
                        iterations,
                        frames,
                        final_centroid: Some(centroid),
                        final_region: Some(region),
                        final_error: Some(err),
                        ambiguous_candidates: None,
                        steps,
                    });
                }
                let [dx, dy] = ctrl.next_delta(err);
                check_abort()?;
                move_rel(dx, dy)?;
                iterations += 1;
                steps.push(json!({
                    "iteration": iterations,
                    "centroid": centroid,
                    "error": err,
                    "dx": dx,
                    "dy": dy,
                    "metric": metric
                }));
                check_abort()?;
                let next = observe()?;
                frames += 1;
                if let Detection::Matched {
                    centroid: next_c,
                    region: next_r,
                    ..
                } = &next
                {
                    let moved = (next_c[0] - centroid[0]).hypot(next_c[1] - centroid[1]);
                    if moved < 1.0 {
                        stall_count += 1;
                        if cfg.stall_limit > 0 && stall_count >= cfg.stall_limit {
                            let next_err = [
                                next_c[0] - cfg.reference_point[0],
                                next_c[1] - cfg.reference_point[1],
                            ];
                            return Ok(ServoReport {
                                aligned: false,
                                reason: "no_camera_response",
                                iterations,
                                frames,
                                final_centroid: Some(*next_c),
                                final_region: Some(*next_r),
                                final_error: Some(next_err),
                                ambiguous_candidates: None,
                                steps,
                            });
                        }
                    } else {
                        stall_count = 0;
                    }
                }
                current = next;
            }
        }
    }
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
                        spec.search_region = Some(recording::map_region(
                            &json!({"region": sr, "base_size": base}),
                            frame_size,
                        )?);
                    }
                    if let Some([rx, ry]) = spec.reference_point {
                        let b: [u32; 2] = serde_json::from_value(base.clone())?;
                        ensure!(
                            (8..=8192).contains(&b[0]) && (8..=8192).contains(&b[1]),
                            "invalid base_size"
                        );
                        spec.reference_point = Some([
                            rx * f64::from(frame_size[0]) / f64::from(b[0]),
                            ry * f64::from(frame_size[1]) / f64::from(b[1]),
                        ]);
                    }
                }
                if spec.reference_point.is_none() {
                    spec.reference_point = Some(reference_point);
                }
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
        let area = self.capture_area();
        self.detect_in_frame(img, [area[0], area[1]])
    }

    pub(super) fn detect_in_frame(&self, img: &RgbImage, origin: [u32; 2]) -> Result<Detection> {
        match self {
            Self::ColorBlob { spec, area } => {
                let lx = area[0]
                    .checked_sub(origin[0])
                    .context("color_blob area outside captured frame")?;
                let ly = area[1]
                    .checked_sub(origin[1])
                    .context("color_blob area outside captured frame")?;
                let local = [lx, ly, area[2], area[3]];
                let res = find_color_blob(img, spec, local, origin)?;
                if res.ambiguous {
                    Ok(Detection::Ambiguous {
                        candidates: res.candidates,
                    })
                } else if let Some(blob) = res.blob {
                    Ok(Detection::Matched {
                        centroid: blob.centroid,
                        region: blob.region,
                        metric: f64::from(blob.area),
                    })
                } else {
                    Ok(Detection::Lost)
                }
            }
            Self::Template { spec, scales } => {
                let area = spec.search_region;
                let lx = area[0]
                    .checked_sub(origin[0])
                    .context("template area outside captured frame")?;
                let ly = area[1]
                    .checked_sub(origin[1])
                    .context("template area outside captured frame")?;
                let local = [lx, ly, area[2], area[3]];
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
                let local_r: [u32; 4] = serde_json::from_value(res["region"].clone())?;
                let region = [
                    origin[0].saturating_add(local_r[0]),
                    origin[1].saturating_add(local_r[1]),
                    local_r[2],
                    local_r[3],
                ];
                let centroid = [
                    f64::from(region[0]) + f64::from(region[2]) / 2.0,
                    f64::from(region[1]) + f64::from(region[3]) / 2.0,
                ];
                let score = res["score"].as_f64().unwrap_or(0.0);
                Ok(Detection::Matched {
                    centroid,
                    region,
                    metric: score,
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

pub(super) fn parse_reference_point(args: &Value, frame_size: [u32; 2]) -> Result<[f64; 2]> {
    let Some(raw) = args.get("reference_point") else {
        return Ok([
            f64::from(frame_size[0]) / 2.0,
            f64::from(frame_size[1]) / 2.0,
        ]);
    };
    let mut pt: [f64; 2] =
        serde_json::from_value(raw.clone()).context("reference_point must be [x, y]")?;
    ensure!(
        pt[0].is_finite() && pt[1].is_finite() && pt[0] >= 0.0 && pt[1] >= 0.0,
        "reference_point coordinates must be finite and non-negative"
    );
    if let Some(base_val) = args.get("base_size") {
        let base: [u32; 2] = serde_json::from_value(base_val.clone())?;
        ensure!(
            (8..=8192).contains(&base[0]) && (8..=8192).contains(&base[1]),
            "invalid base_size"
        );
        pt[0] = pt[0] * f64::from(frame_size[0]) / f64::from(base[0]);
        pt[1] = pt[1] * f64::from(frame_size[1]) / f64::from(base[1]);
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
    channel_id: &str,
    has_stop: bool,
    dx: i32,
    dy: i32,
    opts: &RelativeDispatchOpts,
) -> Result<()> {
    let mut payload = json!({
        "action": "move_relative",
        "channel": channel_id,
        "dx": dx,
        "dy": dy
    });
    if let Some(s) = opts.steps {
        payload["steps"] = json!(s);
    }
    if let Some(d) = opts.step_delay_ms {
        payload["step_delay_ms"] = json!(d);
    }
    if let Some(b) = opts.button.as_deref() {
        payload["button"] = json!(b);
    }
    let marker = File::create_new(guard)?;
    let sync = marker.sync_all();
    drop(marker);
    if let Err(e) = sync {
        let _ = fs::remove_file(guard);
        return Err(e.into());
    }
    match api.call("yomori_input", payload) {
        Ok(_) => {
            let _ = fs::remove_file(guard);
            if opts.settle_ms > 0 {
                std::thread::sleep(Duration::from_millis(opts.settle_ms));
            }
            Ok(())
        }
        Err(err) => {
            if has_stop {
                let _ = api.call(
                    "yomori_stop",
                    json!({"channel":channel_id,"stop_queue":false}),
                );
            }
            Err(err)
        }
    }
}

const MAX_CALIBRATE_SETTLE_FRAMES: u32 = 12;
const MAX_CALIBRATE_SETTLE_MS: u64 = 450;

pub(crate) fn sample_settled_axis_detection<O, C>(
    before_pos: f64,
    axis_idx: usize,
    max_frames: u32,
    max_wait: Duration,
    mut observe: O,
    check_abort: C,
) -> Result<(Detection, u32)>
where
    O: FnMut() -> Result<Detection>,
    C: Fn() -> Result<()>,
{
    let t0 = Instant::now();
    let limit = max_frames.max(1);
    let mut sampled = 0u32;
    let mut prev_pos: Option<f64> = None;
    let mut saw_motion = false;
    let mut last = Detection::Lost;
    while sampled < limit {
        check_abort()?;
        let det = observe()?;
        sampled += 1;
        match &det {
            Detection::Matched { centroid, .. } => {
                let pos = centroid[axis_idx];
                if (pos - before_pos).abs() >= 2.0 {
                    saw_motion = true;
                }
                if saw_motion
                    && let Some(prev) = prev_pos
                    && (pos - prev).abs() <= 1.5
                {
                    return Ok((det, sampled));
                }
                prev_pos = Some(pos);
                last = det;
                if t0.elapsed() >= max_wait {
                    break;
                }
            }
            Detection::Lost | Detection::Ambiguous { .. } => return Ok((det, sampled)),
        }
    }
    Ok((last, sampled))
}

pub(super) fn execute(root: &Path, api: &Local, t: &Target, args: &Value) -> Result<Value> {
    ensure!(
        crate::repair::is_full_access_in(root)?,
        "full access mode required; enable it in Settings or run `savemyliver access-mode full`"
    );
    let stop = root.join("STOP");
    ensure!(!stop.try_exists()?, "stopped");

    let axis = AxisMode::parse(args.get("axis").and_then(Value::as_str))?;
    let reference_point = parse_reference_point(args, t.size)?;
    let matcher = Matcher::parse(args, t.size, reference_point)?;
    let deadzone_x = parse_positive_f64(args, "deadzone", 16.0, 1.0, 500.0)?;
    let deadzone_y = parse_positive_f64(args, "deadzone_y", deadzone_x, 1.0, 500.0)?;
    let base_gain = parse_positive_f64(args, "gain", 0.6, 0.01, 20.0)?;
    let gain_x = parse_positive_f64(args, "gain_x", base_gain, 0.01, 20.0)?;
    let gain_y = parse_positive_f64(args, "gain_y", base_gain, 0.01, 20.0)?;
    let invert_x = args["invert_x"] == true;
    let invert_y = args["invert_y"] == true;
    let max_step_delta = match args.get("max_step_delta") {
        None | Some(Value::Null) => 400i32,
        Some(v) => {
            let raw = v.as_i64().context("max_step_delta must be an integer")?;
            ensure!((1..=4000).contains(&raw), "max_step_delta must be 1..=4000");
            raw as i32
        }
    };
    let max_iterations = match args.get("max_iterations") {
        None | Some(Value::Null) => 12u32,
        Some(v) => {
            let raw = v.as_u64().context("max_iterations must be an integer")?;
            ensure!((1..=60).contains(&raw), "max_iterations must be 1..=60");
            raw as u32
        }
    };
    let timeout_secs = match args.get("timeout_secs") {
        None | Some(Value::Null) => 15u64,
        Some(v) => {
            let raw = v.as_u64().context("timeout_secs must be an integer")?;
            ensure!((1..=60).contains(&raw), "timeout_secs must be 1..=60");
            raw
        }
    };
    let calibrate = args["calibrate"] == true;
    let calibrate_pulse = match args.get("calibrate_pulse") {
        None | Some(Value::Null) => 100i32,
        Some(v) => {
            let raw = v.as_i64().context("calibrate_pulse must be an integer")?;
            ensure!(
                (10..=1000).contains(&raw),
                "calibrate_pulse must be 10..=1000"
            );
            raw as i32
        }
    };
    let dispatch_opts = RelativeDispatchOpts::parse(args)?;

    let auto_connect = args.get("auto_connect").is_none_or(|v| v == true);
    let allow_busy_queue = args.get("allow_busy_queue").is_none_or(|v| v == true);
    if auto_connect {
        crate::channel::prepare_mode(api, &t.channel_id, true)?;
    }
    channel_ready(api, &t.channel_id, !allow_busy_queue, true)?;

    let proto = api.protocol()?;
    ensure!(
        proto.input_v2 && proto.move_relative_v2,
        "game_align requires Yomori v2 yomori_input(action=\"move_relative\") (Yomori 3.2.20+)"
    );

    let _lock = dispatch_lock_for(root, Some(&t.channel_id))?;
    let guard = clear_or_reject_pending(root, &t.channel_id, args["force"] == true)?;

    if proto.window_v2
        && let Some(exe) = t.process_exe.as_deref()
    {
        let _ = api.activate_window(&t.channel_id, exe, t.window_ref.as_deref());
    }

    let area = matcher.capture_area();
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_secs);
    let check_abort = || -> Result<()> {
        ensure!(!stop.try_exists()?, "stopped");
        ensure!(start.elapsed() < deadline, "game_align timed out");
        Ok(())
    };

    let mut out = if calibrate {
        frames::with_source(api, t, true, area, |source| {
            let transport = source.transport_name();
            let mut frames = 0u32;
            let send_and_reopen = |src: &mut frames::Source, dx: i32, dy: i32| -> Result<()> {
                check_abort()?;
                dispatch_relative_v2(
                    api,
                    &guard,
                    &t.channel_id,
                    proto.stop_v2,
                    dx,
                    dy,
                    &dispatch_opts,
                )?;
                src.reopen_after_input()?;
                Ok(())
            };
            let mut cal_x: Option<AxisCalibration> = None;
            let mut cal_y: Option<AxisCalibration> = None;

            if axis.uses_x() {
                check_abort()?;
                let f1 = source.next()?;
                frames += 1;
                let Detection::Matched { centroid: p1, .. } = matcher.detect(&f1.pixels)? else {
                    return Ok(json!({
                        "mode": "calibrate",
                        "calibrated": false,
                        "reason": "target_lost_before_x",
                        "matcher": matcher.kind_name(),
                        "transport": transport,
                        "frames": frames,
                        "elapsed_us": start.elapsed().as_micros(),
                        "rewards_verified": false
                    }));
                };
                send_and_reopen(source, calibrate_pulse, 0)?;
                let (det2, used) = sample_settled_axis_detection(
                    p1[0],
                    0,
                    MAX_CALIBRATE_SETTLE_FRAMES,
                    Duration::from_millis(MAX_CALIBRATE_SETTLE_MS),
                    || {
                        let f = source.next()?;
                        matcher.detect(&f.pixels)
                    },
                    check_abort,
                )?;
                frames += used;
                // Restore X camera position so target stays in view; never swallow uncertain input.
                send_and_reopen(source, -calibrate_pulse, 0)?;
                if axis.uses_y()
                    && let Detection::Matched { centroid: p2, .. } = &det2
                {
                    let (_, restore_used) = sample_settled_axis_detection(
                        p2[0],
                        0,
                        MAX_CALIBRATE_SETTLE_FRAMES,
                        Duration::from_millis(MAX_CALIBRATE_SETTLE_MS),
                        || {
                            let f = source.next()?;
                            matcher.detect(&f.pixels)
                        },
                        check_abort,
                    )?;
                    frames += restore_used;
                }
                if let Detection::Matched { centroid: p2, .. } = det2 {
                    cal_x = compute_axis_calibration(calibrate_pulse, p1[0], p2[0]);
                } else {
                    return Ok(json!({
                        "mode": "calibrate",
                        "calibrated": false,
                        "reason": "target_lost_after_x",
                        "matcher": matcher.kind_name(),
                        "transport": transport,
                        "frames": frames,
                        "elapsed_us": start.elapsed().as_micros(),
                        "rewards_verified": false
                    }));
                }
            }

            if axis.uses_y() {
                check_abort()?;
                let f1 = source.next()?;
                frames += 1;
                let Detection::Matched { centroid: p1, .. } = matcher.detect(&f1.pixels)? else {
                    return Ok(json!({
                        "mode": "calibrate",
                        "calibrated": false,
                        "reason": "target_lost_before_y",
                        "matcher": matcher.kind_name(),
                        "transport": transport,
                        "frames": frames,
                        "elapsed_us": start.elapsed().as_micros(),
                        "rewards_verified": false
                    }));
                };
                send_and_reopen(source, 0, calibrate_pulse)?;
                let (det2, used) = sample_settled_axis_detection(
                    p1[1],
                    1,
                    MAX_CALIBRATE_SETTLE_FRAMES,
                    Duration::from_millis(MAX_CALIBRATE_SETTLE_MS),
                    || {
                        let f = source.next()?;
                        matcher.detect(&f.pixels)
                    },
                    check_abort,
                )?;
                frames += used;
                send_and_reopen(source, 0, -calibrate_pulse)?;
                if let Detection::Matched { centroid: p2, .. } = det2 {
                    cal_y = compute_axis_calibration(calibrate_pulse, p1[1], p2[1]);
                } else {
                    return Ok(json!({
                        "mode": "calibrate",
                        "calibrated": false,
                        "reason": "target_lost_after_y",
                        "matcher": matcher.kind_name(),
                        "transport": transport,
                        "frames": frames,
                        "elapsed_us": start.elapsed().as_micros(),
                        "rewards_verified": false
                    }));
                }
            }

            let calibrated =
                (!axis.uses_x() || cal_x.is_some()) && (!axis.uses_y() || cal_y.is_some());
            let mut reply = json!({
                "mode": "calibrate",
                "calibrated": calibrated,
                "reason": if calibrated { "calibrated" } else { "insufficient_camera_response" },
                "matcher": matcher.kind_name(),
                "axis": axis.as_str(),
                "pulse": calibrate_pulse,
                "target": t.alias,
                "channel_id": t.channel_id,
                "process_exe": t.process_exe,
                "window_size": t.size,
                "search_region": area,
                "transport": transport,
                "frames": frames,
                "elapsed_us": start.elapsed().as_micros(),
                "rewards_verified": false
            });
            if let Some(cx) = cal_x {
                reply["recommended_gain_x"] = json!(cx.recommended_gain);
                reply["recommended_invert_x"] = json!(cx.recommended_invert);
                reply["pixel_shift_x"] = json!(cx.pixel_shift);
            }
            if let Some(cy) = cal_y {
                reply["recommended_gain_y"] = json!(cy.recommended_gain);
                reply["recommended_invert_y"] = json!(cy.recommended_invert);
                reply["pixel_shift_y"] = json!(cy.pixel_shift);
            }
            Ok(reply)
        })?
    } else {
        let cfg = ServoConfig {
            reference_point,
            axis,
            deadzone_x,
            deadzone_y,
            gain_x,
            gain_y,
            invert_x,
            invert_y,
            max_step_delta,
            max_iterations,
            stall_limit: 3,
        };
        frames::with_source(api, t, true, area, |source| {
            let transport = source.transport_name();
            let source_cell = std::cell::RefCell::new(source);
            let report = run_servo_loop(
                cfg,
                || {
                    let frame = source_cell.borrow_mut().next()?;
                    matcher.detect(&frame.pixels)
                },
                |dx, dy| {
                    dispatch_relative_v2(
                        api,
                        &guard,
                        &t.channel_id,
                        proto.stop_v2,
                        dx,
                        dy,
                        &dispatch_opts,
                    )?;
                    source_cell.borrow_mut().reopen_after_input()?;
                    Ok(())
                },
                check_abort,
            )?;
            Ok(json!({
                "mode": "align",
                "aligned": report.aligned,
                "reason": report.reason,
                "matcher": matcher.kind_name(),
                "axis": axis.as_str(),
                "reference_point": reference_point,
                "deadzone": [deadzone_x, deadzone_y],
                "target": t.alias,
                "channel_id": t.channel_id,
                "process_exe": t.process_exe,
                "window_size": t.size,
                "search_region": area,
                "transport": transport,
                "iterations": report.iterations,
                "frames": report.frames,
                "final_centroid": report.final_centroid,
                "final_region": report.final_region,
                "final_error": report.final_error,
                "ambiguous_candidates": report.ambiguous_candidates,
                "steps": report.steps,
                "elapsed_us": start.elapsed().as_micros(),
                "rewards_verified": false
            }))
        })?
    };

    if args["include_image"] == true {
        let shot_args = crate::vision::forward_image_args(args);
        let shot = crate::vision::capture(api, t, &shot_args)?;
        if let Some(image) = shot.get("image") {
            out["image"] = image.clone();
        }
        out["capture"] = json!({
            "transport": shot["transport"],
            "captured_at_ms": shot["captured_at_ms"],
            "image_size": shot["image_size"],
            "format": shot["format"],
            "mean_luma": shot["mean_luma"],
            "image_digest": shot["image_digest"]
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn base_cfg() -> ServoConfig {
        ServoConfig {
            reference_point: [960.0, 540.0],
            axis: AxisMode::Xy,
            deadzone_x: 10.0,
            deadzone_y: 10.0,
            gain_x: 0.5,
            gain_y: 0.5,
            invert_x: false,
            invert_y: false,
            max_step_delta: 400,
            max_iterations: 12,
            stall_limit: 3,
        }
    }

    #[test]
    fn servo_loop_converges_and_confirms_with_dual_frames() -> Result<()> {
        // World sensitivity: +1 mickey shifts target by -2.0 px on screen (exact inverse of gain 0.5).
        let pos = Cell::new([1160.0f64, 440.0f64]);
        let moves = std::cell::RefCell::new(Vec::<(i32, i32)>::new());
        let report = run_servo_loop(
            base_cfg(),
            || {
                let p = pos.get();
                Ok(Detection::Matched {
                    centroid: p,
                    region: [p[0] as u32 - 5, p[1] as u32 - 5, 10, 10],
                    metric: 100.0,
                })
            },
            |dx, dy| {
                moves.borrow_mut().push((dx, dy));
                let mut p = pos.get();
                p[0] -= f64::from(dx) * 2.0;
                p[1] -= f64::from(dy) * 2.0;
                pos.set(p);
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(report.aligned);
        assert_eq!(report.reason, "aligned");
        assert_eq!(report.iterations, 1);
        assert_eq!(report.frames, 3); // initial + post-move + dual-frame confirm
        assert_eq!(moves.borrow().as_slice(), &[(100, -50)]);
        let err = report.final_error.unwrap();
        assert!(err[0].abs() <= 10.0 && err[1].abs() <= 10.0);
        Ok(())
    }

    #[test]
    fn servo_loop_damps_overshoot_when_gain_is_too_high() -> Result<()> {
        // Gain is 1.5 while true inverse sensitivity is 0.5 (3x too high => immediate overshoot).
        let mut cfg = base_cfg();
        cfg.gain_x = 1.5;
        cfg.axis = AxisMode::XOnly;
        cfg.max_iterations = 15;

        let pos = Cell::new([1160.0f64, 700.0f64]);
        let moves = std::cell::RefCell::new(Vec::<(i32, i32)>::new());
        let report = run_servo_loop(
            cfg,
            || {
                let p = pos.get();
                Ok(Detection::Matched {
                    centroid: p,
                    region: [0, 0, 10, 10],
                    metric: 64.0,
                })
            },
            |dx, dy| {
                assert_eq!(dy, 0, "x_only mode must never emit vertical movement");
                moves.borrow_mut().push((dx, dy));
                let mut p = pos.get();
                p[0] -= f64::from(dx) * 2.0;
                pos.set(p);
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(
            report.aligned,
            "damped controller must converge after overshoot"
        );
        assert!(report.iterations <= 10);
        Ok(())
    }

    #[test]
    fn servo_loop_stops_immediately_on_target_lost_and_no_camera_response() -> Result<()> {
        // 1. Target lost after first move
        let frame_idx = Cell::new(0u32);
        let report_lost = run_servo_loop(
            base_cfg(),
            || {
                let idx = frame_idx.get();
                frame_idx.set(idx + 1);
                if idx == 0 {
                    Ok(Detection::Matched {
                        centroid: [1200.0, 540.0],
                        region: [1195, 535, 10, 10],
                        metric: 50.0,
                    })
                } else {
                    Ok(Detection::Lost)
                }
            },
            |_, _| Ok(()),
            || Ok(()),
        )?;
        assert!(!report_lost.aligned);
        assert_eq!(report_lost.reason, "target_lost");
        assert_eq!(report_lost.iterations, 1);

        // 2. Stationary target (game paused / menu open) => stops after stall_limit
        let report_stall = run_servo_loop(
            base_cfg(),
            || {
                Ok(Detection::Matched {
                    centroid: [1200.0, 540.0],
                    region: [1195, 535, 10, 10],
                    metric: 50.0,
                })
            },
            |_, _| Ok(()),
            || Ok(()),
        )?;
        assert!(!report_stall.aligned);
        assert_eq!(report_stall.reason, "no_camera_response");
        assert_eq!(report_stall.iterations, 3);
        Ok(())
    }

    #[test]
    fn servo_loop_already_in_deadzone_sends_zero_inputs() -> Result<()> {
        let moved = Cell::new(false);
        let report = run_servo_loop(
            base_cfg(),
            || {
                Ok(Detection::Matched {
                    centroid: [963.0, 538.0],
                    region: [958, 533, 10, 10],
                    metric: 80.0,
                })
            },
            |_, _| {
                moved.set(true);
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(report.aligned);
        assert_eq!(report.iterations, 0);
        assert_eq!(report.frames, 2);
        assert!(!moved.get());
        Ok(())
    }

    #[test]
    fn calibration_computes_gain_and_inversion_sign_correctly() {
        // Standard 3D camera: +100 mickeys shifts target left by -200 px => gain=0.5, invert=false
        let std_cal = compute_axis_calibration(100, 1160.0, 960.0).unwrap();
        assert!((std_cal.recommended_gain - 0.5).abs() < 1e-6);
        assert!(!std_cal.recommended_invert);

        // Inverted Y camera: +100 mickeys shifts target down by +250 px => gain=0.4, invert=true
        let inv_cal = compute_axis_calibration(100, 400.0, 650.0).unwrap();
        assert!((inv_cal.recommended_gain - 0.4).abs() < 1e-6);
        assert!(inv_cal.recommended_invert);

        // Unresponsive camera (<2px shift) => None
        assert!(compute_axis_calibration(100, 500.0, 500.5).is_none());
    }

    #[test]
    fn settled_axis_detection_waits_for_inertial_camera_convergence() -> Result<()> {
        // Simulates a smoothed 3D camera taking 4 frames to ramp and settle from x=1000 to x=840.
        let seq = [1000.0, 940.0, 880.0, 840.5, 840.0, 840.0];
        let idx = Cell::new(0usize);
        let (det, used) = sample_settled_axis_detection(
            1000.0,
            0,
            12,
            Duration::from_secs(5),
            || {
                let i = idx.get();
                idx.set((i + 1).min(seq.len() - 1));
                Ok(Detection::Matched {
                    centroid: [seq[i], 540.0],
                    region: [0, 0, 10, 10],
                    metric: 100.0,
                })
            },
            || Ok(()),
        )?;
        assert_eq!(used, 5);
        match det {
            Detection::Matched { centroid, .. } => assert!((centroid[0] - 840.0).abs() < 1e-6),
            _ => panic!("expected settled match"),
        }

        // Non-responsive camera stops promptly at max_frames without hanging.
        let (det_still, used_still) = sample_settled_axis_detection(
            1000.0,
            0,
            4,
            Duration::from_secs(5),
            || {
                Ok(Detection::Matched {
                    centroid: [1000.2, 540.0],
                    region: [0, 0, 10, 10],
                    metric: 100.0,
                })
            },
            || Ok(()),
        )?;
        assert_eq!(used_still, 4);
        assert!(matches!(det_still, Detection::Matched { .. }));

        // Target loss exits immediately on frame 1.
        let (det_lost, used_lost) = sample_settled_axis_detection(
            1000.0,
            0,
            12,
            Duration::from_secs(5),
            || Ok(Detection::Lost),
            || Ok(()),
        )?;
        assert_eq!(used_lost, 1);
        assert!(matches!(det_lost, Detection::Lost));
        Ok(())
    }
}

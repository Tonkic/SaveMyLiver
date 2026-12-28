//! Generic closed-loop 3D navigation built on Yomori's relative mouse and atomic key holds.
//! Supports three game-agnostic modes:
//! - `turn_to_heading`: align minimap heading arrow/cone to a target compass bearing (or minimap waypoint),
//!   plus optional `calibrate: true` empirical mickeys-per-degree calibration.
//! - `minimap_approach`: align minimap heading to waypoint bearing and step forward proportionally
//!   until within `arrive_radius_px` (or optional visual `stop_on` condition), with obstacle stuck guard.
//! - `beacon_approach`: steer a 3D screen-space beacon (color_blob or template) toward screen center
//!   and step forward until size/area threshold or optional visual `stop_on` condition is confirmed.
use super::align::{
    AxisMode, Detection, Matcher, RelativeDispatchOpts, ServoConfig, ServoController,
    dispatch_relative_v2, parse_positive_f64, parse_reference_point,
};
use super::*;
use crate::recognition::{
    MAX_COLOR_BLOB_PIXELS, MinimapHeadingSpec, estimate_minimap_heading, normalize_angle_360,
    shortest_angle_diff, union_rect,
};
use anyhow::bail;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavMode {
    TurnToHeading,
    MinimapApproach,
    BeaconApproach,
}

impl NavMode {
    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "turn_to_heading" => Ok(Self::TurnToHeading),
            "minimap_approach" => Ok(Self::MinimapApproach),
            "beacon_approach" => Ok(Self::BeaconApproach),
            other => bail!(
                "mode must be turn_to_heading, minimap_approach, or beacon_approach (got {other})"
            ),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::TurnToHeading => "turn_to_heading",
            Self::MinimapApproach => "minimap_approach",
            Self::BeaconApproach => "beacon_approach",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct HeadingCalibration {
    pub delta_deg: f64,
    pub recommended_deg_gain: f64,
    pub recommended_invert_x: bool,
}

pub(crate) fn compute_heading_calibration(
    pulse: i32,
    before_deg: f64,
    after_deg: f64,
) -> Option<HeadingCalibration> {
    if pulse == 0 || !before_deg.is_finite() || !after_deg.is_finite() {
        return None;
    }
    let delta_deg = shortest_angle_diff(after_deg, before_deg);
    if delta_deg.abs() < 2.0 {
        return None;
    }
    // Standard 3D camera: positive mouse dx rotates clockwise, increasing compass heading (+delta_deg).
    let recommended_deg_gain = (f64::from(pulse).abs() / delta_deg.abs()).clamp(0.05, 50.0);
    let recommended_invert_x = (f64::from(pulse) * delta_deg) < 0.0;
    Some(HeadingCalibration {
        delta_deg,
        recommended_deg_gain,
        recommended_invert_x,
    })
}

#[derive(Debug, Clone)]
pub(crate) struct HeadingServoConfig {
    pub angle_deadzone_deg: f64,
    pub deg_gain: f64,
    pub invert_x: bool,
    pub max_turn_delta: i32,
    pub max_iterations: u32,
    pub turn_stall_limit: u32,
}

pub(crate) struct HeadingController {
    cfg: HeadingServoConfig,
    prev_err: Option<f64>,
    damping: f64,
}

impl HeadingController {
    pub(crate) fn new(cfg: HeadingServoConfig) -> Self {
        Self {
            cfg,
            prev_err: None,
            damping: 1.0,
        }
    }

    pub(crate) fn reset_damping(&mut self) {
        self.prev_err = None;
        self.damping = 1.0;
    }

    pub(crate) fn in_deadzone(&self, turn_err_deg: f64) -> bool {
        turn_err_deg.abs() <= self.cfg.angle_deadzone_deg
    }

    pub(crate) fn next_turn_dx(&mut self, turn_err_deg: f64) -> i32 {
        if self.in_deadzone(turn_err_deg) {
            return 0;
        }
        if let Some(prev) = self.prev_err
            && prev * turn_err_deg < 0.0
        {
            self.damping = (self.damping * 0.5).max(0.125);
        }
        let sign = if self.cfg.invert_x { -1.0 } else { 1.0 };
        let max_step = f64::from(self.cfg.max_turn_delta);
        let raw = sign * turn_err_deg * self.cfg.deg_gain * self.damping;
        let clamped = raw.round().clamp(-max_step, max_step) as i32;
        self.prev_err = Some(turn_err_deg);
        if clamped == 0 {
            if sign * turn_err_deg > 0.0 { 1 } else { -1 }
        } else {
            clamped
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum NavAction {
    Turn { dx: i32, dy: i32 },
    Walk { hold_ms: u64 },
    Strafe { key: String, hold_ms: u64 },
}

#[derive(Debug, Clone)]
pub(crate) struct TurnSample {
    pub heading_deg: Option<f64>,
    pub target_deg: Option<f64>,
    pub target_ambiguous: bool,
    pub stop_matched: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct TurnReport {
    pub reached: bool,
    pub reason: &'static str,
    pub iterations: u32,
    pub frames: u32,
    pub final_heading_deg: Option<f64>,
    pub final_target_deg: Option<f64>,
    pub final_error_deg: Option<f64>,
    pub steps: Vec<Value>,
}

pub(crate) fn run_turn_loop<O, A, C>(
    cfg: HeadingServoConfig,
    mut observe: O,
    mut act: A,
    check_abort: C,
) -> Result<TurnReport>
where
    O: FnMut() -> Result<TurnSample>,
    A: FnMut(NavAction) -> Result<()>,
    C: Fn() -> Result<()>,
{
    let mut ctrl = HeadingController::new(cfg.clone());
    let mut frames = 0u32;
    let mut iterations = 0u32;
    let mut turn_stalls = 0u32;
    let mut steps = Vec::new();

    check_abort()?;
    let mut cur = observe()?;
    frames += 1;

    loop {
        check_abort()?;
        if cur.stop_matched {
            check_abort()?;
            let confirm = observe()?;
            frames += 1;
            if confirm.stop_matched {
                return Ok(TurnReport {
                    reached: true,
                    reason: "stop_condition_matched",
                    iterations,
                    frames,
                    final_heading_deg: confirm.heading_deg,
                    final_target_deg: confirm.target_deg,
                    final_error_deg: confirm
                        .heading_deg
                        .zip(confirm.target_deg)
                        .map(|(h, t)| shortest_angle_diff(t, h)),
                    steps,
                });
            }
            cur = confirm;
            continue;
        }
        if cur.target_ambiguous {
            return Ok(TurnReport {
                reached: false,
                reason: "target_ambiguous",
                iterations,
                frames,
                final_heading_deg: cur.heading_deg,
                final_target_deg: None,
                final_error_deg: None,
                steps,
            });
        }
        let Some(target_deg) = cur.target_deg else {
            return Ok(TurnReport {
                reached: false,
                reason: "target_lost",
                iterations,
                frames,
                final_heading_deg: cur.heading_deg,
                final_target_deg: None,
                final_error_deg: None,
                steps,
            });
        };
        let Some(heading_deg) = cur.heading_deg else {
            return Ok(TurnReport {
                reached: false,
                reason: "heading_lost",
                iterations,
                frames,
                final_heading_deg: None,
                final_target_deg: Some(target_deg),
                final_error_deg: None,
                steps,
            });
        };
        let err = shortest_angle_diff(target_deg, heading_deg);
        if ctrl.in_deadzone(err) {
            check_abort()?;
            let confirm = observe()?;
            frames += 1;
            if let (Some(h2), Some(t2)) = (confirm.heading_deg, confirm.target_deg) {
                let err2 = shortest_angle_diff(t2, h2);
                if ctrl.in_deadzone(err2) {
                    return Ok(TurnReport {
                        reached: true,
                        reason: "aligned",
                        iterations,
                        frames,
                        final_heading_deg: Some(h2),
                        final_target_deg: Some(t2),
                        final_error_deg: Some(err2),
                        steps,
                    });
                }
            }
            cur = confirm;
            continue;
        }
        if iterations >= cfg.max_iterations {
            return Ok(TurnReport {
                reached: false,
                reason: "max_iterations",
                iterations,
                frames,
                final_heading_deg: Some(heading_deg),
                final_target_deg: Some(target_deg),
                final_error_deg: Some(err),
                steps,
            });
        }
        let dx = ctrl.next_turn_dx(err);
        check_abort()?;
        act(NavAction::Turn { dx, dy: 0 })?;
        iterations += 1;
        steps.push(json!({
            "iteration": iterations,
            "action": "turn",
            "heading_deg": heading_deg,
            "target_deg": target_deg,
            "error_deg": err,
            "dx": dx
        }));
        check_abort()?;
        let next = observe()?;
        frames += 1;
        if let Some(next_h) = next.heading_deg {
            if shortest_angle_diff(next_h, heading_deg).abs() < 1.5 {
                turn_stalls += 1;
                if cfg.turn_stall_limit > 0 && turn_stalls >= cfg.turn_stall_limit {
                    return Ok(TurnReport {
                        reached: false,
                        reason: "no_camera_response",
                        iterations,
                        frames,
                        final_heading_deg: Some(next_h),
                        final_target_deg: next.target_deg,
                        final_error_deg: next.target_deg.map(|t| shortest_angle_diff(t, next_h)),
                        steps,
                    });
                }
            } else {
                turn_stalls = 0;
            }
        }
        cur = next;
    }
}

const SCENE_GRID_COLS: usize = 16;
const SCENE_GRID_ROWS: usize = 12;
pub(crate) const SCENE_SIG_LEN: usize = SCENE_GRID_COLS * SCENE_GRID_ROWS * 3;
const DEFAULT_MIN_SCENE_CHANGE: f64 = 0.015;

pub(crate) fn compute_scene_signature(img: &RgbImage, local_rect: [u32; 4]) -> [u8; SCENE_SIG_LEN] {
    let mut sig = [0u8; SCENE_SIG_LEN];
    let [rx, ry, rw, rh] = local_rect;
    let max_w = img.width().saturating_sub(rx).min(rw);
    let max_h = img.height().saturating_sub(ry).min(rh);
    if max_w == 0 || max_h == 0 {
        return sig;
    }
    for row in 0..SCENE_GRID_ROWS {
        let y0 = (row * max_h as usize) / SCENE_GRID_ROWS;
        let y1 = (((row + 1) * max_h as usize) / SCENE_GRID_ROWS)
            .max(y0 + 1)
            .min(max_h as usize);
        for col in 0..SCENE_GRID_COLS {
            let x0 = (col * max_w as usize) / SCENE_GRID_COLS;
            let x1 = (((col + 1) * max_w as usize) / SCENE_GRID_COLS)
                .max(x0 + 1)
                .min(max_w as usize);
            let mut sum = [0u64; 3];
            let mut n = 0u64;
            for ly in y0..y1 {
                let py = ry + ly as u32;
                for lx in x0..x1 {
                    let p = img.get_pixel(rx + lx as u32, py).0;
                    sum[0] += u64::from(p[0]);
                    sum[1] += u64::from(p[1]);
                    sum[2] += u64::from(p[2]);
                    n += 1;
                }
            }
            let base = (row * SCENE_GRID_COLS + col) * 3;
            for (ch, s) in sum.iter().enumerate() {
                if let Some(avg) = s.checked_div(n) {
                    sig[base + ch] = avg as u8;
                }
            }
        }
    }
    sig
}

pub(crate) fn scene_signature_delta(a: &[u8; SCENE_SIG_LEN], b: &[u8; SCENE_SIG_LEN]) -> f64 {
    let sum: u64 = a
        .iter()
        .zip(b.iter())
        .map(|(&x, &y)| u64::from(x.abs_diff(y)))
        .sum();
    (sum as f64) / ((SCENE_SIG_LEN as f64) * 255.0)
}

#[derive(Debug, Clone)]
pub(crate) struct MinimapApproachConfig {
    pub heading: HeadingServoConfig,
    pub arrive_radius_px: f64,
    pub slow_down_radius_px: f64,
    pub rim_radius_px: Option<f64>,
    pub step_hold_ms: u64,
    pub min_step_hold_ms: u64,
    pub min_progress_px: f64,
    pub min_scene_change: f64,
    pub walk_stall_limit: u32,
    pub unstuck_keys: Vec<String>,
    pub unstuck_hold_ms: u64,
    pub max_unstuck_attempts: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct MinimapApproachSample {
    pub heading_deg: Option<f64>,
    pub target_bearing_deg: Option<f64>,
    pub target_distance_px: Option<f64>,
    pub target_ambiguous: bool,
    pub stop_matched: bool,
    pub scene_signature: Option<[u8; SCENE_SIG_LEN]>,
}

#[derive(Debug, Clone)]
pub(crate) struct ApproachReport {
    pub reached: bool,
    pub reason: &'static str,
    pub iterations: u32,
    pub turn_steps: u32,
    pub walk_steps: u32,
    pub frames: u32,
    pub final_heading_deg: Option<f64>,
    pub final_distance_px: Option<f64>,
    pub final_error_deg: Option<f64>,
    pub final_centroid: Option<[f64; 2]>,
    pub final_region: Option<[u32; 4]>,
    pub steps: Vec<Value>,
}

pub(crate) fn compute_walk_hold_ms(
    distance_px: f64,
    slow_down_radius_px: f64,
    step_hold_ms: u64,
    min_step_hold_ms: u64,
) -> u64 {
    let ratio = if slow_down_radius_px > 0.0 {
        (distance_px / slow_down_radius_px).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let scaled = (step_hold_ms as f64 * ratio).round() as u64;
    scaled.clamp(min_step_hold_ms.min(step_hold_ms), step_hold_ms)
}

pub(crate) fn run_minimap_approach_loop<O, A, C>(
    cfg: MinimapApproachConfig,
    mut observe: O,
    mut act: A,
    check_abort: C,
) -> Result<ApproachReport>
where
    O: FnMut() -> Result<MinimapApproachSample>,
    A: FnMut(NavAction) -> Result<()>,
    C: Fn() -> Result<()>,
{
    let mut ctrl = HeadingController::new(cfg.heading.clone());
    let mut frames = 0u32;
    let mut iterations = 0u32;
    let mut turn_steps = 0u32;
    let mut walk_steps = 0u32;
    let mut turn_stalls = 0u32;
    let mut walk_stalls = 0u32;
    let mut estimated_speed: Option<f64> = None;
    let mut unstuck_attempts = 0u32;
    let mut steps = Vec::new();

    check_abort()?;
    let mut cur = observe()?;
    frames += 1;

    loop {
        check_abort()?;
        if cur.stop_matched {
            check_abort()?;
            let confirm = observe()?;
            frames += 1;
            if confirm.stop_matched {
                return Ok(ApproachReport {
                    reached: true,
                    reason: "stop_condition_matched",
                    iterations,
                    turn_steps,
                    walk_steps,
                    frames,
                    final_heading_deg: confirm.heading_deg,
                    final_distance_px: confirm.target_distance_px,
                    final_error_deg: confirm
                        .heading_deg
                        .zip(confirm.target_bearing_deg)
                        .map(|(h, b)| shortest_angle_diff(b, h)),
                    final_centroid: None,
                    final_region: None,
                    steps,
                });
            }
            cur = confirm;
            continue;
        }
        if cur.target_ambiguous {
            return Ok(ApproachReport {
                reached: false,
                reason: "target_ambiguous",
                iterations,
                turn_steps,
                walk_steps,
                frames,
                final_heading_deg: cur.heading_deg,
                final_distance_px: None,
                final_error_deg: None,
                final_centroid: None,
                final_region: None,
                steps,
            });
        }
        let (Some(bearing), Some(dist)) = (cur.target_bearing_deg, cur.target_distance_px) else {
            return Ok(ApproachReport {
                reached: false,
                reason: "target_lost",
                iterations,
                turn_steps,
                walk_steps,
                frames,
                final_heading_deg: cur.heading_deg,
                final_distance_px: None,
                final_error_deg: None,
                final_centroid: None,
                final_region: None,
                steps,
            });
        };
        if dist <= cfg.arrive_radius_px {
            check_abort()?;
            let confirm = observe()?;
            frames += 1;
            if confirm.target_ambiguous || confirm.stop_matched {
                cur = confirm;
                continue;
            }
            if confirm
                .target_distance_px
                .is_some_and(|d| d <= cfg.arrive_radius_px)
            {
                return Ok(ApproachReport {
                    reached: true,
                    reason: "arrived",
                    iterations,
                    turn_steps,
                    walk_steps,
                    frames,
                    final_heading_deg: confirm.heading_deg,
                    final_distance_px: confirm.target_distance_px,
                    final_error_deg: confirm
                        .heading_deg
                        .zip(confirm.target_bearing_deg)
                        .map(|(h, b)| shortest_angle_diff(b, h)),
                    final_centroid: None,
                    final_region: None,
                    steps,
                });
            }
            cur = confirm;
            continue;
        }
        let Some(heading) = cur.heading_deg else {
            return Ok(ApproachReport {
                reached: false,
                reason: "heading_lost",
                iterations,
                turn_steps,
                walk_steps,
                frames,
                final_heading_deg: None,
                final_distance_px: Some(dist),
                final_error_deg: None,
                final_centroid: None,
                final_region: None,
                steps,
            });
        };
        let err = shortest_angle_diff(bearing, heading);
        if iterations >= cfg.heading.max_iterations {
            return Ok(ApproachReport {
                reached: false,
                reason: "max_iterations",
                iterations,
                turn_steps,
                walk_steps,
                frames,
                final_heading_deg: Some(heading),
                final_distance_px: Some(dist),
                final_error_deg: Some(err),
                final_centroid: None,
                final_region: None,
                steps,
            });
        }
        if !ctrl.in_deadzone(err) {
            let dx = ctrl.next_turn_dx(err);
            check_abort()?;
            act(NavAction::Turn { dx, dy: 0 })?;
            iterations += 1;
            turn_steps += 1;
            steps.push(json!({
                "iteration": iterations,
                "action": "turn",
                "heading_deg": heading,
                "bearing_deg": bearing,
                "error_deg": err,
                "distance_px": dist,
                "dx": dx
            }));
            check_abort()?;
            let next = observe()?;
            frames += 1;
            if let Some(next_h) = next.heading_deg {
                if shortest_angle_diff(next_h, heading).abs() < 1.5 {
                    turn_stalls += 1;
                    if cfg.heading.turn_stall_limit > 0
                        && turn_stalls >= cfg.heading.turn_stall_limit
                    {
                        return Ok(ApproachReport {
                            reached: false,
                            reason: "no_camera_response",
                            iterations,
                            turn_steps,
                            walk_steps,
                            frames,
                            final_heading_deg: Some(next_h),
                            final_distance_px: next.target_distance_px,
                            final_error_deg: next
                                .target_bearing_deg
                                .map(|b| shortest_angle_diff(b, next_h)),
                            final_centroid: None,
                            final_region: None,
                            steps,
                        });
                    }
                } else {
                    turn_stalls = 0;
                }
            }
            cur = next;
        } else {
            ctrl.reset_damping();
            turn_stalls = 0;
            let speed = estimated_speed;
            let hold_ms = compute_walk_hold_ms(
                dist,
                cfg.slow_down_radius_px,
                cfg.step_hold_ms,
                cfg.min_step_hold_ms,
            );
            let hold_ms = speed.map_or(hold_ms, |px_per_ms| {
                let predicted = ((dist - cfg.arrive_radius_px * 0.5) / px_per_ms).ceil() as u64;
                hold_ms.min(predicted.max(cfg.min_step_hold_ms))
            });
            check_abort()?;
            act(NavAction::Walk { hold_ms })?;
            iterations += 1;
            walk_steps += 1;
            steps.push(json!({
                "iteration": iterations,
                "action": "walk",
                "heading_deg": heading,
                "bearing_deg": bearing,
                "error_deg": err,
                "distance_px": dist,
                "hold_ms": hold_ms
            }));
            check_abort()?;
            let next = observe()?;
            frames += 1;
            if next.stop_matched
                || next.target_ambiguous
                || next.heading_deg.is_none()
                || next.target_bearing_deg.is_none()
            {
                cur = next;
                continue;
            }
            if let Some(next_d) = next.target_distance_px {
                let rim_clamped = cfg
                    .rim_radius_px
                    .is_some_and(|rim| dist >= rim && next_d >= rim);
                let scene_delta = cur
                    .scene_signature
                    .as_ref()
                    .zip(next.scene_signature.as_ref())
                    .map(|(a, b)| scene_signature_delta(a, b));
                if let Some(sd) = scene_delta
                    && let Some(last) = steps.last_mut().and_then(Value::as_object_mut)
                {
                    last.insert("scene_delta".into(), json!(sd));
                    if rim_clamped {
                        last.insert("rim_clamped".into(), json!(true));
                    }
                }
                let rim_progress =
                    rim_clamped && scene_delta.is_some_and(|d| d >= cfg.min_scene_change);
                let progress = dist - next_d;
                estimated_speed = if !rim_clamped && progress > cfg.min_progress_px && hold_ms > 0 {
                    Some(progress / hold_ms as f64)
                } else {
                    None
                };
                if let Some(step) = steps.last_mut() {
                    step["progress_px"] = json!(progress);
                }
                if dist - next_d < cfg.min_progress_px
                    && next_d > cfg.arrive_radius_px
                    && !rim_progress
                {
                    walk_stalls += 1;
                    if cfg.walk_stall_limit > 0 && walk_stalls >= cfg.walk_stall_limit {
                        if iterations < cfg.heading.max_iterations
                            && unstuck_attempts < cfg.max_unstuck_attempts
                            && !cfg.unstuck_keys.is_empty()
                        {
                            let key = cfg.unstuck_keys
                                [(unstuck_attempts as usize) % cfg.unstuck_keys.len()]
                            .clone();
                            unstuck_attempts += 1;
                            walk_stalls = 0;
                            check_abort()?;
                            act(NavAction::Strafe {
                                key: key.clone(),
                                hold_ms: cfg.unstuck_hold_ms,
                            })?;
                            iterations += 1;
                            steps.push(json!({
                                "iteration": iterations,
                                "action": "unstuck_strafe",
                                "key": key,
                                "hold_ms": cfg.unstuck_hold_ms,
                                "attempt": unstuck_attempts,
                                "distance_px": next_d
                            }));
                            check_abort()?;
                            cur = observe()?;
                            frames += 1;
                            continue;
                        }
                        return Ok(ApproachReport {
                            reached: false,
                            reason: "stuck",
                            iterations,
                            turn_steps,
                            walk_steps,
                            frames,
                            final_heading_deg: next.heading_deg,
                            final_distance_px: Some(next_d),
                            final_error_deg: next
                                .heading_deg
                                .zip(next.target_bearing_deg)
                                .map(|(h, b)| shortest_angle_diff(b, h)),
                            final_centroid: None,
                            final_region: None,
                            steps,
                        });
                    }
                } else {
                    walk_stalls = 0;
                }
            }
            cur = next;
        }
    }
}

const MAX_CALIBRATE_SETTLE_FRAMES: u32 = 12;
const MAX_CALIBRATE_SETTLE_MS: u64 = 450;

pub(crate) fn sample_settled_heading<O, C>(
    before_deg: f64,
    max_frames: u32,
    max_wait: Duration,
    mut observe: O,
    check_abort: C,
) -> Result<(Option<f64>, u32)>
where
    O: FnMut() -> Result<Option<f64>>,
    C: Fn() -> Result<()>,
{
    let t0 = Instant::now();
    let limit = max_frames.max(1);
    let mut sampled = 0u32;
    let mut prev_deg: Option<f64> = None;
    let mut saw_motion = false;
    let mut last: Option<f64> = None;
    while sampled < limit {
        check_abort()?;
        let cur = observe()?;
        sampled += 1;
        let Some(deg) = cur else {
            return Ok((None, sampled));
        };
        if shortest_angle_diff(deg, before_deg).abs() >= 2.0 {
            saw_motion = true;
        }
        if saw_motion
            && let Some(prev) = prev_deg
            && shortest_angle_diff(deg, prev).abs() <= 0.8
        {
            return Ok((Some(deg), sampled));
        }
        prev_deg = Some(deg);
        last = Some(deg);
        if t0.elapsed() >= max_wait {
            break;
        }
    }
    Ok((last, sampled))
}

#[derive(Debug, Clone)]
pub(crate) struct BeaconApproachConfig {
    pub servo: ServoConfig,
    pub step_hold_ms: u64,
    pub arrive_min_area: Option<u32>,
    pub arrive_min_width: Option<u32>,
    pub arrive_min_height: Option<u32>,
    pub min_progress_px: f64,
    pub min_scene_change: f64,
    pub walk_stall_limit: u32,
}

impl BeaconApproachConfig {
    fn arrived(&self, detection: &Detection) -> bool {
        let Detection::Matched {
            region, area_px, ..
        } = detection
        else {
            return false;
        };
        self.arrive_min_area.is_some_and(|a| *area_px >= a)
            || self.arrive_min_width.is_some_and(|w| region[2] >= w)
            || self.arrive_min_height.is_some_and(|h| region[3] >= h)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct BeaconSample {
    pub detection: Detection,
    pub stop_matched: bool,
    pub scene_signature: Option<[u8; SCENE_SIG_LEN]>,
}

pub(crate) fn run_beacon_approach_loop<O, A, C>(
    cfg: BeaconApproachConfig,
    mut observe: O,
    mut act: A,
    check_abort: C,
) -> Result<ApproachReport>
where
    O: FnMut() -> Result<BeaconSample>,
    A: FnMut(NavAction) -> Result<()>,
    C: Fn() -> Result<()>,
{
    let mut ctrl = ServoController::new(cfg.servo.clone());
    let mut frames = 0u32;
    let mut iterations = 0u32;
    let mut turn_steps = 0u32;
    let mut walk_steps = 0u32;
    let mut turn_stalls = 0u32;
    let mut walk_stalls = 0u32;
    let mut steps = Vec::new();

    check_abort()?;
    let mut cur = observe()?;
    frames += 1;

    loop {
        check_abort()?;
        let arrived = cfg.arrived(&cur.detection);
        if cur.stop_matched || arrived {
            let confirm = observe()?;
            frames += 1;
            // A different single-frame hit starts a new pair; never move to confirm it.
            let stopped = cur.stop_matched && confirm.stop_matched;
            if stopped || (arrived && cfg.arrived(&confirm.detection)) {
                let (c, r) = match confirm.detection {
                    Detection::Matched {
                        centroid, region, ..
                    } => (Some(centroid), Some(region)),
                    _ => (None, None),
                };
                return Ok(ApproachReport {
                    reached: true,
                    reason: if stopped {
                        "stop_condition_matched"
                    } else {
                        "arrived"
                    },
                    iterations,
                    turn_steps,
                    walk_steps,
                    frames,
                    final_heading_deg: None,
                    final_distance_px: None,
                    final_error_deg: None,
                    final_centroid: c,
                    final_region: r,
                    steps,
                });
            }
            cur = confirm;
            continue;
        }
        match cur.detection {
            Detection::Lost => {
                return Ok(ApproachReport {
                    reached: false,
                    reason: "target_lost",
                    iterations,
                    turn_steps,
                    walk_steps,
                    frames,
                    final_heading_deg: None,
                    final_distance_px: None,
                    final_error_deg: None,
                    final_centroid: None,
                    final_region: None,
                    steps,
                });
            }
            Detection::Ambiguous { .. } => {
                return Ok(ApproachReport {
                    reached: false,
                    reason: "target_ambiguous",
                    iterations,
                    turn_steps,
                    walk_steps,
                    frames,
                    final_heading_deg: None,
                    final_distance_px: None,
                    final_error_deg: None,
                    final_centroid: None,
                    final_region: None,
                    steps,
                });
            }
            Detection::Matched {
                centroid,
                region,
                area_px,
                metric,
            } => {
                if iterations >= cfg.servo.max_iterations {
                    return Ok(ApproachReport {
                        reached: false,
                        reason: "max_iterations",
                        iterations,
                        turn_steps,
                        walk_steps,
                        frames,
                        final_heading_deg: None,
                        final_distance_px: None,
                        final_error_deg: None,
                        final_centroid: Some(centroid),
                        final_region: Some(region),
                        steps,
                    });
                }
                let err = [
                    centroid[0] - cfg.servo.reference_point[0],
                    centroid[1] - cfg.servo.reference_point[1],
                ];
                if !ctrl.in_deadzone(err) {
                    let [dx, dy] = ctrl.next_delta(err);
                    check_abort()?;
                    act(NavAction::Turn { dx, dy })?;
                    iterations += 1;
                    turn_steps += 1;
                    steps.push(json!({
                        "iteration": iterations,
                        "action": "turn",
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
                    } = &next.detection
                    {
                        if (next_c[0] - centroid[0]).hypot(next_c[1] - centroid[1]) < 1.0 {
                            turn_stalls += 1;
                            if cfg.servo.stall_limit > 0 && turn_stalls >= cfg.servo.stall_limit {
                                return Ok(ApproachReport {
                                    reached: false,
                                    reason: "no_camera_response",
                                    iterations,
                                    turn_steps,
                                    walk_steps,
                                    frames,
                                    final_heading_deg: None,
                                    final_distance_px: None,
                                    final_error_deg: None,
                                    final_centroid: Some(*next_c),
                                    final_region: Some(*next_r),
                                    steps,
                                });
                            }
                        } else {
                            turn_stalls = 0;
                        }
                    }
                    cur = next;
                } else {
                    turn_stalls = 0;
                    check_abort()?;
                    act(NavAction::Walk {
                        hold_ms: cfg.step_hold_ms,
                    })?;
                    iterations += 1;
                    walk_steps += 1;
                    steps.push(json!({
                        "iteration": iterations,
                        "action": "walk",
                        "centroid": centroid,
                        "error": err,
                        "hold_ms": cfg.step_hold_ms,
                        "metric": metric
                    }));
                    check_abort()?;
                    let next = observe()?;
                    frames += 1;
                    if !next.stop_matched
                        && let Detection::Matched {
                            centroid: next_c,
                            region: next_r,
                            area_px: next_area,
                            ..
                        } = &next.detection
                        && !cfg.arrived(&next.detection)
                    {
                        let moved_px = (next_c[0] - centroid[0]).hypot(next_c[1] - centroid[1]);
                        let grew =
                            *next_area > area_px || next_r[2] > region[2] || next_r[3] > region[3];
                        let scene_delta = cur
                            .scene_signature
                            .as_ref()
                            .zip(next.scene_signature.as_ref())
                            .map(|(a, b)| scene_signature_delta(a, b));
                        if let Some(sd) = scene_delta
                            && let Some(last) = steps.last_mut().and_then(Value::as_object_mut)
                        {
                            last.insert("scene_delta".into(), json!(sd));
                        }
                        let scene_moved = scene_delta.is_some_and(|d| d >= cfg.min_scene_change);
                        if moved_px < cfg.min_progress_px && !grew && !scene_moved {
                            walk_stalls += 1;
                            if cfg.walk_stall_limit > 0 && walk_stalls >= cfg.walk_stall_limit {
                                return Ok(ApproachReport {
                                    reached: false,
                                    reason: "stuck",
                                    iterations,
                                    turn_steps,
                                    walk_steps,
                                    frames,
                                    final_heading_deg: None,
                                    final_distance_px: None,
                                    final_error_deg: None,
                                    final_centroid: Some(*next_c),
                                    final_region: Some(*next_r),
                                    steps,
                                });
                            }
                        } else {
                            walk_stalls = 0;
                        }
                    }
                    cur = next;
                }
            }
        }
    }
}

fn dispatch_key_hold_v2(
    api: &Local,
    guard: &Path,
    t: &Target,
    has_stop: bool,
    key: &str,
    hold_ms: u64,
    settle_ms: u64,
) -> Result<Value> {
    let channel_id = &t.channel_id;
    let payload = json!({
        "action": "key",
        "channel": channel_id,
        "key": normalize_key_v2(key),
        "hold_ms": hold_ms
    });
    let request = commands::Request::prepare(
        api.protocol()?.input_commands,
        &t.channel_id,
        t.process_exe.as_deref(),
        t.window_ref.as_deref(),
        t.client_origin,
        &payload,
    )?;
    crate::exploration_evidence::request(&payload, true)?;
    let marker = File::create_new(guard)?;
    let sync = marker.sync_all();
    drop(marker);
    if let Err(e) = sync {
        let _ = fs::remove_file(guard);
        return Err(e.into());
    }
    match request.send(api) {
        Ok(_) => {
            let _ = fs::remove_file(guard);
            if settle_ms > 0 {
                std::thread::sleep(Duration::from_millis(settle_ms));
            }
            Ok(json!({"action":"key", "key":normalize_key_v2(key), "hold_ms":hold_ms}))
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

fn parse_move_key(args: &Value) -> Result<String> {
    let key = args.get("move_key").and_then(Value::as_str).unwrap_or("W");
    ensure!(
        (1..=32).contains(&key.len())
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+')),
        "invalid move_key"
    );
    Ok(key.to_owned())
}

fn parse_optional_stop_matcher(
    args: &Value,
    frame_size: [u32; 2],
    reference_point: [f64; 2],
) -> Result<Option<Matcher>> {
    let Some(raw) = args.get("stop_on") else {
        return Ok(None);
    };
    ensure!(raw.is_object(), "stop_on must be an object");
    let mut wrapped = raw.clone();
    if let Some(base) = args.get("base_size")
        && wrapped.get("base_size").is_none()
        && wrapped.get("color_blob").is_some()
    {
        wrapped["base_size"] = base.clone();
    }
    Ok(Some(Matcher::parse(&wrapped, frame_size, reference_point)?))
}

pub(super) fn execute(root: &Path, api: &Local, t: &Target, args: &Value) -> Result<Value> {
    ensure!(
        crate::repair::is_full_access_in(root)?,
        "full access mode required; enable it in Settings or run `savemyliver access-mode full`"
    );
    let stop = root.join("STOP");
    ensure!(!stop.try_exists()?, "stopped");

    let mode = NavMode::parse(args["mode"].as_str().context("mode required")?)?;
    let move_key = parse_move_key(args)?;
    let dispatch_opts = RelativeDispatchOpts::parse(args)?;
    let reference_point = parse_reference_point(args, t.size)?;
    let stop_matcher = parse_optional_stop_matcher(args, t.size, reference_point)?;

    let timeout_secs = match args.get("timeout_secs") {
        None | Some(Value::Null) => 30u64,
        Some(v) => {
            let raw = v.as_u64().context("timeout_secs must be an integer")?;
            ensure!((1..=120).contains(&raw), "timeout_secs must be 1..=120");
            raw
        }
    };
    let max_iterations = match args.get("max_iterations") {
        None | Some(Value::Null) => 32u32,
        Some(v) => {
            let raw = v.as_u64().context("max_iterations must be an integer")?;
            ensure!((1..=120).contains(&raw), "max_iterations must be 1..=120");
            raw as u32
        }
    };
    let step_hold_ms = match args.get("step_hold_ms") {
        None | Some(Value::Null) => 450u64,
        Some(v) => {
            let raw = v.as_u64().context("step_hold_ms must be an integer")?;
            ensure!((50..=4000).contains(&raw), "step_hold_ms must be 50..=4000");
            raw
        }
    };
    let min_step_hold_ms = match args.get("min_step_hold_ms") {
        None | Some(Value::Null) => 120u64.min(step_hold_ms),
        Some(v) => {
            let raw = v.as_u64().context("min_step_hold_ms must be an integer")?;
            ensure!(
                (30..=step_hold_ms).contains(&raw),
                "min_step_hold_ms must be 30..=step_hold_ms"
            );
            raw
        }
    };
    let invert_x = args["invert_x"] == true;
    let invert_y = args["invert_y"] == true;
    let max_turn_delta = match args
        .get("max_turn_delta")
        .or_else(|| args.get("max_step_delta"))
    {
        None | Some(Value::Null) => 400i32,
        Some(v) => {
            let raw = v.as_i64().context("max_turn_delta must be an integer")?;
            ensure!((1..=4000).contains(&raw), "max_turn_delta must be 1..=4000");
            raw as i32
        }
    };
    let angle_deadzone_deg = parse_positive_f64(args, "angle_deadzone_deg", 8.0, 1.0, 90.0)?;
    let deg_gain = parse_positive_f64(args, "deg_gain", 4.0, 0.05, 50.0)?;
    let calibrate = args["calibrate"] == true;
    let calibrate_pulse = match args.get("calibrate_pulse") {
        None | Some(Value::Null) => 120i32,
        Some(v) => {
            let raw = v.as_i64().context("calibrate_pulse must be an integer")?;
            ensure!(
                (10..=1000).contains(&raw),
                "calibrate_pulse must be 10..=1000"
            );
            raw as i32
        }
    };

    // Pre-validate mode-specific specs before acquiring locks or sending any input.
    let minimap_bundle = if matches!(mode, NavMode::TurnToHeading | NavMode::MinimapApproach) {
        let raw = args
            .get("minimap")
            .context("minimap spec required for turn_to_heading and minimap_approach")?;
        let mut spec: MinimapHeadingSpec = serde_json::from_value(raw.clone())?;
        if let Some(base) = args.get("base_size") {
            scale_minimap_spec(&mut spec, base, t.size)?;
        }
        let validated = spec.validate(t.size)?;
        if mode == NavMode::MinimapApproach {
            ensure!(
                spec.target_blob.is_some(),
                "minimap_approach requires minimap.target_blob"
            );
        } else if !calibrate {
            let has_deg = args.get("target_heading_deg").is_some();
            ensure!(
                has_deg ^ spec.target_blob.is_some(),
                "turn_to_heading requires either target_heading_deg or minimap.target_blob"
            );
        }
        Some((spec, validated))
    } else {
        None
    };

    let fixed_target_deg = match args.get("target_heading_deg") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let deg = v.as_f64().context("target_heading_deg must be a number")?;
            ensure!(deg.is_finite(), "target_heading_deg must be finite");
            Some(normalize_angle_360(deg))
        }
    };

    let min_progress_px = parse_positive_f64(args, "min_progress_px", 1.5, 0.1, 100.0)?;
    let min_scene_change = parse_positive_f64(
        args,
        "min_scene_change",
        DEFAULT_MIN_SCENE_CHANGE,
        0.001,
        0.5,
    )?;
    let walk_stall_limit = match args.get("walk_stall_limit") {
        None | Some(Value::Null) => 4u32,
        Some(v) => {
            let raw = v.as_u64().context("walk_stall_limit must be an integer")?;
            ensure!(raw <= 20, "walk_stall_limit must be 0..=20");
            raw as u32
        }
    };

    let beacon_bundle = if mode == NavMode::BeaconApproach {
        let raw = args
            .get("beacon")
            .context("beacon spec ({color_blob} or {template}) required for beacon_approach")?;
        ensure!(raw.is_object(), "beacon must be an object");
        let mut wrapped = raw.clone();
        if let Some(base) = args.get("base_size")
            && wrapped.get("base_size").is_none()
            && wrapped.get("color_blob").is_some()
        {
            wrapped["base_size"] = base.clone();
        }
        let matcher = Matcher::parse(&wrapped, t.size, reference_point)?;
        let arrive_min_area = args
            .get("arrive_min_area")
            .and_then(Value::as_u64)
            .map(|v| u32::try_from(v).context("arrive_min_area out of range"))
            .transpose()?;
        let arrive_min_width = args
            .get("arrive_min_width")
            .and_then(Value::as_u64)
            .map(|v| u32::try_from(v).context("arrive_min_width out of range"))
            .transpose()?;
        let arrive_min_height = args
            .get("arrive_min_height")
            .and_then(Value::as_u64)
            .map(|v| u32::try_from(v).context("arrive_min_height out of range"))
            .transpose()?;
        ensure!(
            arrive_min_area.is_some()
                || arrive_min_width.is_some()
                || arrive_min_height.is_some()
                || stop_matcher.is_some(),
            "beacon_approach requires at least one arrival threshold (arrive_min_area/width/height) or stop_on"
        );
        let axis = AxisMode::parse(args.get("axis").and_then(Value::as_str).or(Some("x_only")))?;
        let deadzone_x = parse_positive_f64(args, "deadzone", 32.0, 1.0, 500.0)?;
        let deadzone_y = parse_positive_f64(args, "deadzone_y", deadzone_x, 1.0, 500.0)?;
        let base_gain = parse_positive_f64(args, "gain", 0.6, 0.01, 20.0)?;
        let gain_x = parse_positive_f64(args, "gain_x", base_gain, 0.01, 20.0)?;
        let gain_y = parse_positive_f64(args, "gain_y", base_gain, 0.01, 20.0)?;
        let cfg = BeaconApproachConfig {
            servo: ServoConfig {
                reference_point,
                axis,
                deadzone_x,
                deadzone_y,
                gain_x,
                gain_y,
                invert_x,
                invert_y,
                max_step_delta: max_turn_delta,
                max_iterations,
                stall_limit: 3,
            },
            step_hold_ms,
            arrive_min_area,
            arrive_min_width,
            arrive_min_height,
            min_progress_px,
            min_scene_change,
            walk_stall_limit,
        };
        Some((matcher, cfg))
    } else {
        None
    };

    let primary_area = match (&minimap_bundle, &beacon_bundle) {
        (Some((_, v)), None) => v.capture_area,
        (None, Some((m, _))) => m.capture_area(),
        _ => unreachable!(),
    };
    let capture_area = match &stop_matcher {
        Some(sm) => {
            let combined = union_rect(primary_area, sm.capture_area());
            ensure!(
                u64::from(combined[2]) * u64::from(combined[3]) <= MAX_COLOR_BLOB_PIXELS,
                "combined capture area with stop_on exceeds pixel budget"
            );
            combined
        }
        None => primary_area,
    };
    let origin = [capture_area[0], capture_area[1]];

    let auto_connect = args.get("auto_connect").is_none_or(|v| v == true);
    if auto_connect {
        crate::channel::prepare_mode(api, &t.channel_id, true)?;
    }

    let proto = api.protocol()?;
    ensure!(
        proto.input_v2 && proto.move_relative_v2,
        "game_navigate requires Yomori v2 yomori_input(action=\"move_relative\") (Yomori 3.2.20+)"
    );

    let (_lock, guard) = direct_access(root, api, t, args, Some(&proto))?;

    if proto.window_v2
        && let Some(exe) = t.process_exe.as_deref()
    {
        check_activation(&api.activate_window(&t.channel_id, exe, t.window_ref.as_deref())?)?;
    }

    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_secs);
    let check_abort = || -> Result<()> {
        ensure!(!stop.try_exists()?, "stopped");
        ensure!(start.elapsed() < deadline, "game_navigate timed out");
        Ok(())
    };

    let mut motion = MotionLog::default();
    let result = frames::with_source(api, t, true, capture_area, |source| {
        let transport = source.transport_name();
        let check_stop = |pixels: &RgbImage| -> Result<bool> {
            match &stop_matcher {
                Some(sm) => Ok(matches!(
                    sm.detect_in_frame(pixels, origin)?,
                    Detection::Matched { .. }
                )),
                None => Ok(false),
            }
        };

        if mode == NavMode::TurnToHeading && calibrate {
            let (spec, validated) = minimap_bundle.as_ref().unwrap();
            let mut frames = 0u32;
            check_abort()?;
            let f1 = source.next()?;
            frames += 1;
            let r1 = estimate_minimap_heading(&f1.pixels, spec, validated, origin)?;
            let Some(h1) = r1.heading_deg else {
                return Ok(json!({
                    "mode": "turn_to_heading",
                    "calibrate": true,
                    "calibrated": false,
                    "reason": "heading_lost_before_pulse",
                    "transport": transport,
                    "frames": frames,
                    "elapsed_us": start.elapsed().as_micros(),
                    "rewards_verified": false
                }));
            };
            check_abort()?;
            let action = dispatch_relative_v2(
                api,
                &guard,
                t,
                proto.stop_v2,
                calibrate_pulse,
                0,
                &dispatch_opts,
            )?;
            motion.after_dispatch(action, || source.reopen_after_input())?;
            let (h2_opt, used) = sample_settled_heading(
                h1,
                MAX_CALIBRATE_SETTLE_FRAMES,
                Duration::from_millis(MAX_CALIBRATE_SETTLE_MS),
                || {
                    let f = source.next()?;
                    Ok(estimate_minimap_heading(&f.pixels, spec, validated, origin)?.heading_deg)
                },
                check_abort,
            )?;
            frames += used;
            // Restore camera heading; propagate uncertain input error without swallowing.
            check_abort()?;
            let action = dispatch_relative_v2(
                api,
                &guard,
                t,
                proto.stop_v2,
                -calibrate_pulse,
                0,
                &dispatch_opts,
            )?;
            motion.after_dispatch(action, || source.reopen_after_input())?;
            let Some(h2) = h2_opt else {
                return Ok(json!({
                    "mode": "turn_to_heading",
                    "calibrate": true,
                    "calibrated": false,
                    "reason": "heading_lost_after_pulse",
                    "transport": transport,
                    "frames": frames,
                    "elapsed_us": start.elapsed().as_micros(),
                    "rewards_verified": false
                }));
            };
            let cal = compute_heading_calibration(calibrate_pulse, h1, h2);
            let mut reply = json!({
                "mode": "turn_to_heading",
                "calibrate": true,
                "calibrated": cal.is_some(),
                "reason": if cal.is_some() { "calibrated" } else { "insufficient_camera_response" },
                "pulse": calibrate_pulse,
                "before_heading_deg": h1,
                "after_heading_deg": h2,
                "target": t.alias,
                "channel_id": t.channel_id,
                "process_exe": t.process_exe,
                "window_size": t.size,
                "capture_area": capture_area,
                "transport": transport,
                "frames": frames,
                "elapsed_us": start.elapsed().as_micros(),
                "rewards_verified": false
            });
            if let Some(c) = cal {
                reply["delta_deg"] = json!(c.delta_deg);
                reply["recommended_deg_gain"] = json!(c.recommended_deg_gain);
                reply["recommended_invert_x"] = json!(c.recommended_invert_x);
            }
            return Ok(reply);
        }

        let source_cell = std::cell::RefCell::new(source);
        let dispatch_action = |action: NavAction| -> Result<()> {
            let dispatched = match action {
                NavAction::Turn { dx, dy } => {
                    dispatch_relative_v2(api, &guard, t, proto.stop_v2, dx, dy, &dispatch_opts)?
                }
                NavAction::Walk { hold_ms } => dispatch_key_hold_v2(
                    api,
                    &guard,
                    t,
                    proto.stop_v2,
                    &move_key,
                    hold_ms,
                    dispatch_opts.settle_ms,
                )?,
                NavAction::Strafe { key, hold_ms } => dispatch_key_hold_v2(
                    api,
                    &guard,
                    t,
                    proto.stop_v2,
                    &key,
                    hold_ms,
                    dispatch_opts.settle_ms,
                )?,
            };
            motion.after_dispatch(dispatched, || source_cell.borrow_mut().reopen_after_input())
        };

        match mode {
            NavMode::TurnToHeading => {
                let (spec, validated) = minimap_bundle.as_ref().unwrap();
                let h_cfg = HeadingServoConfig {
                    angle_deadzone_deg,
                    deg_gain,
                    invert_x,
                    max_turn_delta,
                    max_iterations,
                    turn_stall_limit: 3,
                };
                let report = run_turn_loop(
                    h_cfg,
                    || {
                        let f = source_cell.borrow_mut().next()?;
                        let stop_matched = check_stop(&f.pixels)?;
                        let r = estimate_minimap_heading(&f.pixels, spec, validated, origin)?;
                        let (target_deg, target_ambiguous) = if let Some(d) = fixed_target_deg {
                            (Some(d), false)
                        } else if let Some(tr) = r.target {
                            (tr.bearing_deg, tr.ambiguous)
                        } else {
                            (None, false)
                        };
                        Ok(TurnSample {
                            heading_deg: r.heading_deg,
                            target_deg,
                            target_ambiguous,
                            stop_matched,
                        })
                    },
                    dispatch_action,
                    check_abort,
                )?;
                Ok(json!({
                    "mode": mode.as_str(),
                    "reached": report.reached,
                    "reason": report.reason,
                    "target": t.alias,
                    "channel_id": t.channel_id,
                    "process_exe": t.process_exe,
                    "window_size": t.size,
                    "capture_area": capture_area,
                    "transport": transport,
                    "iterations": report.iterations,
                    "frames": report.frames,
                    "final_heading_deg": report.final_heading_deg,
                    "final_target_deg": report.final_target_deg,
                    "final_error_deg": report.final_error_deg,
                    "steps": report.steps,
                    "elapsed_us": start.elapsed().as_micros(),
                    "rewards_verified": false
                }))
            }
            NavMode::MinimapApproach => {
                let (spec, validated) = minimap_bundle.as_ref().unwrap();
                let arrive_radius_px =
                    parse_positive_f64(args, "arrive_radius_px", 14.0, 2.0, 300.0)?;
                let slow_down_radius_px = parse_positive_f64(
                    args,
                    "slow_down_radius_px",
                    (arrive_radius_px * 3.0).max(40.0),
                    arrive_radius_px,
                    1000.0,
                )?;
                let default_rim = (spec
                    .target_max_radius
                    .unwrap_or_else(|| f64::from(spec.region[2].min(spec.region[3])) / 2.0)
                    - 8.0)
                    .max(arrive_radius_px + 4.0);
                let rim_radius_px = match args.get("rim_radius_px") {
                    None | Some(Value::Null) => Some(default_rim),
                    Some(v) => {
                        let r = v.as_f64().context("rim_radius_px must be a number")?;
                        ensure!(
                            r.is_finite() && r >= arrive_radius_px && r <= 1000.0,
                            "rim_radius_px must be in arrive_radius_px..=1000"
                        );
                        Some(r)
                    }
                };
                let minimap_local = [
                    spec.region[0].saturating_sub(origin[0]),
                    spec.region[1].saturating_sub(origin[1]),
                    spec.region[2],
                    spec.region[3],
                ];
                let unstuck_keys: Vec<String> = match args.get("unstuck_keys") {
                    None | Some(Value::Null) => vec!["A".to_owned(), "D".to_owned()],
                    Some(v) => {
                        let arr = v
                            .as_array()
                            .context("unstuck_keys must be an array of key names")?;
                        ensure!(
                            (1..=4).contains(&arr.len()),
                            "unstuck_keys must have 1..=4 entries"
                        );
                        let mut ks = Vec::with_capacity(arr.len());
                        for item in arr {
                            let k = item
                                .as_str()
                                .context("unstuck_keys entries must be strings")?;
                            ensure!(
                                (1..=32).contains(&k.len())
                                    && k.bytes()
                                        .all(|b| b.is_ascii_alphanumeric()
                                            || matches!(b, b'_' | b'-')),
                                "invalid unstuck key name"
                            );
                            ks.push(normalize_key_v2(k));
                        }
                        ks
                    }
                };
                let unstuck_hold_ms = match args.get("unstuck_hold_ms") {
                    None | Some(Value::Null) => 450u64,
                    Some(v) => {
                        let ms = v.as_u64().context("unstuck_hold_ms must be an integer")?;
                        ensure!(
                            (50..=3000).contains(&ms),
                            "unstuck_hold_ms must be 50..=3000"
                        );
                        ms
                    }
                };
                let max_unstuck_attempts = match args.get("max_unstuck_attempts") {
                    None | Some(Value::Null) => {
                        if args.get("unstuck_keys").is_some_and(|v| !v.is_null()) {
                            2u32
                        } else {
                            0u32
                        }
                    }
                    Some(v) => {
                        let n = v
                            .as_u64()
                            .context("max_unstuck_attempts must be an integer")?;
                        ensure!(n <= 6, "max_unstuck_attempts must be 0..=6");
                        n as u32
                    }
                };
                let app_cfg = MinimapApproachConfig {
                    heading: HeadingServoConfig {
                        angle_deadzone_deg,
                        deg_gain,
                        invert_x,
                        max_turn_delta,
                        max_iterations,
                        turn_stall_limit: 3,
                    },
                    arrive_radius_px,
                    slow_down_radius_px,
                    rim_radius_px,
                    step_hold_ms,
                    min_step_hold_ms,
                    min_progress_px,
                    min_scene_change,
                    walk_stall_limit,
                    unstuck_keys,
                    unstuck_hold_ms,
                    max_unstuck_attempts,
                };
                let report = run_minimap_approach_loop(
                    app_cfg,
                    || {
                        let f = source_cell.borrow_mut().next()?;
                        let stop_matched = check_stop(&f.pixels)?;
                        let r = estimate_minimap_heading(&f.pixels, spec, validated, origin)?;
                        let (bearing, dist, amb) = match r.target {
                            Some(tr) => (tr.bearing_deg, tr.distance_px, tr.ambiguous),
                            None => (None, None, false),
                        };
                        let scene_signature =
                            Some(compute_scene_signature(&f.pixels, minimap_local));
                        Ok(MinimapApproachSample {
                            heading_deg: r.heading_deg,
                            target_bearing_deg: bearing,
                            target_distance_px: dist,
                            target_ambiguous: amb,
                            stop_matched,
                            scene_signature,
                        })
                    },
                    dispatch_action,
                    check_abort,
                )?;
                Ok(json!({
                    "mode": mode.as_str(),
                    "reached": report.reached,
                    "reason": report.reason,
                    "move_key": move_key,
                    "target": t.alias,
                    "channel_id": t.channel_id,
                    "process_exe": t.process_exe,
                    "window_size": t.size,
                    "capture_area": capture_area,
                    "transport": transport,
                    "iterations": report.iterations,
                    "turn_steps": report.turn_steps,
                    "walk_steps": report.walk_steps,
                    "frames": report.frames,
                    "final_heading_deg": report.final_heading_deg,
                    "final_distance_px": report.final_distance_px,
                    "final_error_deg": report.final_error_deg,
                    "steps": report.steps,
                    "elapsed_us": start.elapsed().as_micros(),
                    "rewards_verified": false
                }))
            }
            NavMode::BeaconApproach => {
                let (matcher, cfg) = beacon_bundle.as_ref().unwrap();
                let axis_str = cfg.servo.axis.as_str();
                let beacon_area = matcher.capture_area();
                let beacon_local = [
                    beacon_area[0].saturating_sub(origin[0]),
                    beacon_area[1].saturating_sub(origin[1]),
                    beacon_area[2],
                    beacon_area[3],
                ];
                let report = run_beacon_approach_loop(
                    cfg.clone(),
                    || {
                        let f = source_cell.borrow_mut().next()?;
                        let stop_matched = check_stop(&f.pixels)?;
                        let detection = matcher.detect_in_frame(&f.pixels, origin)?;
                        let scene_signature =
                            Some(compute_scene_signature(&f.pixels, beacon_local));
                        Ok(BeaconSample {
                            detection,
                            stop_matched,
                            scene_signature,
                        })
                    },
                    dispatch_action,
                    check_abort,
                )?;
                Ok(json!({
                    "mode": mode.as_str(),
                    "matcher": matcher.kind_name(),
                    "axis": axis_str,
                    "move_key": move_key,
                    "reached": report.reached,
                    "reason": report.reason,
                    "target": t.alias,
                    "channel_id": t.channel_id,
                    "process_exe": t.process_exe,
                    "window_size": t.size,
                    "capture_area": capture_area,
                    "transport": transport,
                    "iterations": report.iterations,
                    "turn_steps": report.turn_steps,
                    "walk_steps": report.walk_steps,
                    "frames": report.frames,
                    "final_centroid": report.final_centroid,
                    "final_region": report.final_region,
                    "steps": report.steps,
                    "elapsed_us": start.elapsed().as_micros(),
                    "rewards_verified": false
                }))
            }
        }
    });
    motion.finish(result, mode.as_str(), |sent| {
        motion_image(api, t, args, sent)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    fn heading_cfg() -> HeadingServoConfig {
        HeadingServoConfig {
            angle_deadzone_deg: 5.0,
            deg_gain: 4.0,
            invert_x: false,
            max_turn_delta: 400,
            max_iterations: 20,
            turn_stall_limit: 3,
        }
    }

    #[test]
    fn turn_to_heading_handles_360_wrap_overshoot_and_calibration() -> Result<()> {
        // 1. Calibration math: +180 mickeys turns clockwise +45 deg => deg_gain=4.0, invert_x=false
        let c1 = compute_heading_calibration(180, 350.0, 35.0).unwrap();
        assert!((c1.delta_deg - 45.0).abs() < 1e-6);
        assert!((c1.recommended_deg_gain - 4.0).abs() < 1e-6);
        assert!(!c1.recommended_invert_x);

        // Inverted X: +180 mickeys turns counter-clockwise -30 deg => deg_gain=6.0, invert_x=true
        let c2 = compute_heading_calibration(180, 10.0, 340.0).unwrap();
        assert!((c2.delta_deg + 30.0).abs() < 1e-6);
        assert!((c2.recommended_deg_gain - 6.0).abs() < 1e-6);
        assert!(c2.recommended_invert_x);
        assert!(compute_heading_calibration(180, 10.0, 11.0).is_none());

        // 2. Closed loop crossing 350 -> 20 with gain 2.5x too high (tests overshoot damping!)
        let mut cfg = heading_cfg();
        cfg.deg_gain = 10.0; // true inverse is 4.0 mickeys/deg (0.25 deg/mickey)
        let heading = Cell::new(350.0f64);
        let actions = RefCell::new(Vec::<i32>::new());
        let rep = run_turn_loop(
            cfg,
            || {
                Ok(TurnSample {
                    heading_deg: Some(heading.get()),
                    target_deg: Some(20.0),
                    target_ambiguous: false,
                    stop_matched: false,
                })
            },
            |act| {
                if let NavAction::Turn { dx, .. } = act {
                    actions.borrow_mut().push(dx);
                    heading.set(normalize_angle_360(heading.get() + f64::from(dx) * 0.25));
                }
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(
            rep.reached,
            "damped heading servo must converge across 0/360 wrap"
        );
        assert_eq!(rep.reason, "aligned");
        assert!(rep.final_error_deg.unwrap().abs() <= 5.0);
        // First turn must be positive (clockwise across 360 -> 20, NOT left -330 deg!)
        assert!(actions.borrow()[0] > 0);
        Ok(())
    }

    #[test]
    fn minimap_approach_turns_walks_arrives_and_detects_obstacles() -> Result<()> {
        // 1. Successful approach: starts at (0, 0) facing North (0 deg), waypoint at East (50, 0)
        let state = Cell::new((0.0f64, 0.0f64, 0.0f64)); // (x, y, heading_deg)
        let target = (50.0f64, 0.0f64);
        let app_cfg = MinimapApproachConfig {
            heading: heading_cfg(),
            arrive_radius_px: 8.0,
            slow_down_radius_px: 30.0,
            rim_radius_px: Some(72.0),
            step_hold_ms: 400,
            min_step_hold_ms: 100,
            min_progress_px: 1.5,
            min_scene_change: DEFAULT_MIN_SCENE_CHANGE,
            walk_stall_limit: 4,
            unstuck_keys: vec!["A".into(), "D".into()],
            unstuck_hold_ms: 400,
            max_unstuck_attempts: 0,
        };
        let rep = run_minimap_approach_loop(
            app_cfg.clone(),
            || {
                let (x, y, h) = state.get();
                let dx = target.0 - x;
                let dy = target.1 - y;
                let dist = dx.hypot(dy);
                let bearing = crate::recognition::compass_bearing_deg([x, y], [target.0, target.1]);
                Ok(MinimapApproachSample {
                    heading_deg: Some(h),
                    target_bearing_deg: Some(bearing),
                    target_distance_px: Some(dist),
                    target_ambiguous: false,
                    stop_matched: false,
                    scene_signature: None,
                })
            },
            |act| {
                let (mut x, mut y, mut h) = state.get();
                match act {
                    NavAction::Turn { dx, .. } => {
                        h = normalize_angle_360(h + f64::from(dx) * 0.25);
                    }
                    NavAction::Walk { hold_ms } => {
                        // Speed: 0.04 px/ms => 400ms moves 16 px in heading direction
                        let step = (hold_ms as f64) * 0.04;
                        let rad = h.to_radians();
                        x += rad.sin() * step;
                        y -= rad.cos() * step;
                    }
                    NavAction::Strafe { .. } => {}
                }
                state.set((x, y, h));
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(rep.reached);
        assert_eq!(rep.reason, "arrived");
        assert!(rep.turn_steps >= 1);
        assert!(rep.walk_steps >= 2);
        assert!(
            rep.steps
                .iter()
                .any(|step| step["progress_px"].as_f64().is_some_and(|d| d > 0.0))
        );
        assert!(rep.final_distance_px.unwrap() <= 8.0);

        // 2. Obstacle stuck guard: heading already aligned, walking yields zero distance reduction
        let stuck_rep = run_minimap_approach_loop(
            app_cfg.clone(),
            || {
                Ok(MinimapApproachSample {
                    heading_deg: Some(90.0),
                    target_bearing_deg: Some(90.0),
                    target_distance_px: Some(40.0),
                    target_ambiguous: false,
                    stop_matched: false,
                    scene_signature: None,
                })
            },
            |_| Ok(()),
            || Ok(()),
        )?;
        assert!(!stuck_rep.reached);
        assert_eq!(stuck_rep.reason, "stuck");
        assert_eq!(stuck_rep.walk_steps, 4);

        // 3. Rim-clamped target: distance stays pinned at rim (76 px >= 72 px) while minimap scrolls,
        //    must NOT falsely report stuck before stop_on triggers.
        let rim_steps = Cell::new(0u32);
        let rim_rep = run_minimap_approach_loop(
            app_cfg.clone(),
            || {
                let s = rim_steps.get();
                let sig = [((s * 25) % 255) as u8; SCENE_SIG_LEN];
                Ok(MinimapApproachSample {
                    heading_deg: Some(90.0),
                    target_bearing_deg: Some(90.0),
                    target_distance_px: Some(76.0),
                    target_ambiguous: false,
                    stop_matched: s >= 6,
                    scene_signature: Some(sig),
                })
            },
            |_| {
                rim_steps.set(rim_steps.get() + 1);
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(rim_rep.reached);
        assert_eq!(rim_rep.reason, "stop_condition_matched");
        assert_eq!(rim_rep.walk_steps, 6);

        // 4. Rim-clamped target against a real wall: minimap stops scrolling -> must still report stuck.
        let rim_stuck = run_minimap_approach_loop(
            app_cfg.clone(),
            || {
                Ok(MinimapApproachSample {
                    heading_deg: Some(90.0),
                    target_bearing_deg: Some(90.0),
                    target_distance_px: Some(76.0),
                    target_ambiguous: false,
                    stop_matched: false,
                    scene_signature: Some([42u8; SCENE_SIG_LEN]),
                })
            },
            |_| Ok(()),
            || Ok(()),
        )?;
        assert!(!rim_stuck.reached);
        assert_eq!(rim_stuck.reason, "stuck");
        assert_eq!(rim_stuck.walk_steps, 4);

        // 5. Optional obstacle unstuck strafe: sidesteps around obstacle and then arrives cleanly
        let mut unstuck_cfg = app_cfg;
        unstuck_cfg.walk_stall_limit = 2;
        unstuck_cfg.max_unstuck_attempts = 2;
        let cleared = Cell::new(false);
        let dist = Cell::new(30.0f64);
        let strafed = RefCell::new(Vec::<String>::new());
        let unstuck_rep = run_minimap_approach_loop(
            unstuck_cfg,
            || {
                Ok(MinimapApproachSample {
                    heading_deg: Some(90.0),
                    target_bearing_deg: Some(90.0),
                    target_distance_px: Some(dist.get()),
                    target_ambiguous: false,
                    stop_matched: false,
                    scene_signature: None,
                })
            },
            |act| {
                match act {
                    NavAction::Walk { .. } => {
                        if cleared.get() {
                            dist.set((dist.get() - 12.0).max(4.0));
                        }
                    }
                    NavAction::Strafe { key, .. } => {
                        strafed.borrow_mut().push(key);
                        cleared.set(true);
                    }
                    NavAction::Turn { .. } => {}
                }
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(unstuck_rep.reached);
        assert_eq!(unstuck_rep.reason, "arrived");
        assert_eq!(strafed.borrow().as_slice(), &["A"]);
        Ok(())
    }

    fn beacon_cfg() -> BeaconApproachConfig {
        BeaconApproachConfig {
            servo: ServoConfig {
                reference_point: [960.0, 540.0],
                axis: AxisMode::XOnly,
                deadzone_x: 20.0,
                deadzone_y: 20.0,
                gain_x: 0.5,
                gain_y: 0.5,
                invert_x: false,
                invert_y: false,
                max_step_delta: 400,
                max_iterations: 15,
                stall_limit: 3,
            },
            step_hold_ms: 400,
            arrive_min_area: Some(250),
            arrive_min_width: None,
            arrive_min_height: None,
            min_progress_px: 1.5,
            min_scene_change: DEFAULT_MIN_SCENE_CHANGE,
            walk_stall_limit: 3,
        }
    }

    #[test]
    fn beacon_area_uses_scaled_template_bounds_and_actual_blob_pixels() -> Result<()> {
        let patch = RgbImage::from_fn(16, 16, |x, y| {
            image::Rgb([((x * 73 + y * 97 + x * y * 17) % 256) as u8; 3])
        });
        let reference = crate::recognition::observe(&patch, &patch, None)?;
        for (side, threshold) in [(16, 128), (32, 1024)] {
            let frame =
                image::imageops::resize(&patch, side, side, image::imageops::FilterType::Nearest);
            let center = [f64::from(side) / 2.0; 2];
            let matcher = Matcher::parse(
                &json!({"template":{
                    "reference":reference["template"],"size":[16,16],
                    "search_region":[0,0,side,side],"scales":[1.0,2.0]
                }}),
                [side, side],
                center,
            )?;
            let mut cfg = beacon_cfg();
            cfg.servo.reference_point = center;
            cfg.arrive_min_area = Some(threshold);
            let report = run_beacon_approach_loop(
                cfg,
                || {
                    let detection = matcher.detect_in_frame(&frame, [0, 0])?;
                    assert!(
                        matches!(detection, Detection::Matched { metric, .. } if metric <= 1.001)
                    );
                    Ok(BeaconSample {
                        detection,
                        stop_matched: false,
                        scene_signature: None,
                    })
                },
                |_| panic!("already at the beacon"),
                || Ok(()),
            )?;
            assert!(report.reached);
            assert_eq!(report.reason, "arrived");
            assert_eq!(report.frames, 2);
            assert_eq!(report.final_region, Some([0, 0, side, side]));
        }

        // A 16x16 outline has only 60 matching pixels, not 256.
        let outline = RgbImage::from_fn(16, 16, |x, y| {
            image::Rgb(
                [if x == 0 || y == 0 || x == 15 || y == 15 {
                    255
                } else {
                    0
                }; 3],
            )
        });
        let matcher = Matcher::parse(
            &json!({"color_blob":{
                "rgb_min":[255,255,255],"rgb_max":[255,255,255],"min_area":4
            }}),
            [16, 16],
            [8.0, 8.0],
        )?;
        let detection = matcher.detect(&outline)?;
        let mut cfg = beacon_cfg();
        cfg.arrive_min_area = Some(61);
        assert!(!cfg.arrived(&detection));
        cfg.arrive_min_area = Some(60);
        assert!(cfg.arrived(&detection));
        Ok(())
    }

    #[test]
    fn beacon_needs_two_consecutive_hits_of_the_same_condition() -> Result<()> {
        let arrival = (true, false);
        let stop = (false, true);
        let both = (true, true);
        let lost = (false, false);
        for (sequence, reason) in [
            (vec![arrival, stop, lost], "target_lost"),
            (vec![stop, arrival, lost], "target_lost"),
            (vec![arrival, stop, stop], "stop_condition_matched"),
            (vec![stop, arrival, arrival], "arrived"),
            (vec![arrival, both], "arrived"),
            (vec![both, arrival], "arrived"),
            (vec![both, both], "stop_condition_matched"),
        ] {
            let mut frames = sequence.iter();
            let report = run_beacon_approach_loop(
                beacon_cfg(),
                || {
                    let &(arrived, stop_matched) = frames.next().expect("unexpected extra frame");
                    let detection = if arrived {
                        Detection::Matched {
                            centroid: [960.0, 540.0],
                            region: [952, 532, 16, 16],
                            area_px: 256,
                            metric: 0.99,
                        }
                    } else {
                        Detection::Lost
                    };
                    Ok(BeaconSample {
                        detection,
                        stop_matched,
                        scene_signature: None,
                    })
                },
                |_| panic!("confirmation must not move"),
                || Ok(()),
            )?;
            assert_eq!(report.reason, reason, "{sequence:?}");
            assert_eq!(report.reached, reason != "target_lost");
            assert_eq!(report.frames as usize, sequence.len());
        }
        Ok(())
    }

    #[test]
    fn beacon_approach_centers_walks_and_stops_on_visual_trigger() -> Result<()> {
        // Beacon starts off-center at x=1160 with area 40; walking grows area and triggers stop_on.
        let state = Cell::new((1160.0f64, 40.0f64));
        let cfg = beacon_cfg();
        let rep = run_beacon_approach_loop(
            cfg.clone(),
            || {
                let (x, area) = state.get();
                Ok(BeaconSample {
                    detection: Detection::Matched {
                        centroid: [x, 540.0],
                        region: [x as u32 - 5, 535, 10, 10],
                        area_px: area as u32,
                        metric: area,
                    },
                    stop_matched: area >= 180.0,
                    scene_signature: None,
                })
            },
            |act| {
                let (mut x, mut area) = state.get();
                match act {
                    NavAction::Turn { dx, .. } => x -= f64::from(dx) * 2.0,
                    NavAction::Walk { .. } => area += 70.0,
                    NavAction::Strafe { .. } => {}
                }
                state.set((x, area));
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(rep.reached);
        assert_eq!(rep.reason, "stop_condition_matched");
        assert_eq!(rep.turn_steps, 1);
        assert_eq!(rep.walk_steps, 2);

        // 2. Obstacle stuck guard: centered constant-size HUD beacon with frozen background stops cleanly
        let mut stuck_cfg = cfg.clone();
        stuck_cfg.arrive_min_area = Some(1200);
        let stuck_rep = run_beacon_approach_loop(
            stuck_cfg.clone(),
            || {
                Ok(BeaconSample {
                    detection: Detection::Matched {
                        centroid: [960.0, 250.0],
                        region: [930, 215, 60, 70],
                        area_px: 915,
                        metric: 915.0,
                    },
                    stop_matched: false,
                    scene_signature: Some([80u8; SCENE_SIG_LEN]),
                })
            },
            |_| Ok(()),
            || Ok(()),
        )?;
        assert!(!stuck_rep.reached);
        assert_eq!(stuck_rep.reason, "stuck");
        assert_eq!(stuck_rep.walk_steps, 3);

        // 3. Fixed-size HUD quest beacon while 3D world moves: scene_delta prevents false stuck until stop_on matches
        let hud_steps = Cell::new(0u32);
        let hud_rep = run_beacon_approach_loop(
            stuck_cfg,
            || {
                let s = hud_steps.get();
                let sig = [((s * 30) % 255) as u8; SCENE_SIG_LEN];
                Ok(BeaconSample {
                    detection: Detection::Matched {
                        centroid: [960.0, 250.0],
                        region: [930, 215, 60, 70],
                        area_px: 915,
                        metric: 915.0,
                    },
                    stop_matched: s >= 5,
                    scene_signature: Some(sig),
                })
            },
            |_| {
                hud_steps.set(hud_steps.get() + 1);
                Ok(())
            },
            || Ok(()),
        )?;
        assert!(hud_rep.reached);
        assert_eq!(hud_rep.reason, "stop_condition_matched");
        assert_eq!(hud_rep.walk_steps, 5);
        Ok(())
    }

    #[test]
    fn settled_heading_waits_for_inertial_rotation_across_zero() -> Result<()> {
        // Simulates inertial camera rotating across 350 -> 25 deg and stabilizing on consecutive frames.
        let seq = [350.0, 355.0, 10.0, 24.6, 25.0, 25.0];
        let idx = Cell::new(0usize);
        let (h, used) = sample_settled_heading(
            350.0,
            12,
            Duration::from_secs(5),
            || {
                let i = idx.get();
                idx.set((i + 1).min(seq.len() - 1));
                Ok(Some(seq[i]))
            },
            || Ok(()),
        )?;
        assert_eq!(used, 5);
        assert!((h.unwrap() - 25.0).abs() < 1e-6);

        // Unresponsive heading stops at max_frames cleanly.
        let (h_still, used_still) = sample_settled_heading(
            350.0,
            3,
            Duration::from_secs(5),
            || Ok(Some(350.1)),
            || Ok(()),
        )?;
        assert_eq!(used_still, 3);
        assert!((h_still.unwrap() - 350.1).abs() < 1e-6);
        Ok(())
    }
}

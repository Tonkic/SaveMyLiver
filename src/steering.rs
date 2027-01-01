//! Convert a measured offset into a bounded correction. No frame source or input authority.
use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AxisMode {
    Xy,
    XOnly,
    YOnly,
}
impl AxisMode {
    pub(crate) fn parse(raw: Option<&str>) -> Result<Self> {
        match raw.unwrap_or("xy") {
            "xy" => Ok(Self::Xy),
            "x_only" => Ok(Self::XOnly),
            "y_only" => Ok(Self::YOnly),
            other => bail!("axis must be xy, x_only, or y_only (got {other})"),
        }
    }
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Xy => "xy",
            Self::XOnly => "x_only",
            Self::YOnly => "y_only",
        }
    }
    pub(crate) fn uses_x(self) -> bool {
        self != Self::YOnly
    }
    pub(crate) fn uses_y(self) -> bool {
        self != Self::XOnly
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

pub(crate) fn correction(
    err: f64,
    previous: Option<f64>,
    damping: &mut f64,
    gain: f64,
    invert: bool,
    limit: i32,
) -> i32 {
    if previous.is_some_and(|p| p * err < 0.0) {
        *damping = (*damping * 0.5).max(0.125);
    }
    let signed = if invert { -err } else { err };
    let bound = f64::from(limit);
    let step = (signed * gain * *damping).round().clamp(-bound, bound) as i32;
    if step != 0 {
        step
    } else if signed > 0.0 {
        1
    } else {
        -1
    }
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
            damping: [1.0; 2],
        }
    }
    fn active(&self, err: [f64; 2]) -> [bool; 2] {
        [
            self.cfg.axis.uses_x() && err[0].abs() > self.cfg.deadzone_x,
            self.cfg.axis.uses_y() && err[1].abs() > self.cfg.deadzone_y,
        ]
    }
    pub(crate) fn in_deadzone(&self, err: [f64; 2]) -> bool {
        self.active(err) == [false; 2]
    }
    pub(crate) fn next_delta(&mut self, err: [f64; 2]) -> [i32; 2] {
        let active = self.active(err);
        let cfg = &self.cfg;
        let delta = std::array::from_fn(|i| {
            if !active[i] {
                return 0;
            }
            correction(
                err[i],
                self.prev_err.map(|p| p[i]),
                &mut self.damping[i],
                [cfg.gain_x, cfg.gain_y][i],
                [cfg.invert_x, cfg.invert_y][i],
                cfg.max_step_delta,
            )
        });
        // Screen observations update both axes, including an axis inside its dead zone.
        self.prev_err = Some(err);
        delta
    }
}

#[test]
fn correction_damps_only_reversals_and_preserves_direction_at_limits() {
    let mut damping = 1.0;
    assert_eq!(correction(20.0, None, &mut damping, 2.0, false, 9), 9);
    for step in [8, 4, 2, 2] {
        assert_eq!(
            correction(-16.0, Some(1.0), &mut damping, 1.0, true, 9),
            step
        );
    }
    assert_eq!(
        correction(-0.1, Some(-1.0), &mut damping, 0.01, false, 9),
        -1
    );
}

//! Closed-loop arrow-key steering for applications that explicitly accept window messages.
//! Do not synthesize relative mouse movement, switch windows, or retry a key.
use super::guided::Port;
use crate::{
    recognition::{self, ColorBlobSpec, MinimapHeadingSpec, shortest_angle_diff},
    session_agent::Action,
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug)]
struct Decision {
    key: Option<u8>,
    error: f64,
    point: Option<[f64; 2]>,
}
impl Decision {
    fn agrees(self, next: Self, tolerance: f64) -> Result<()> {
        ensure!(
            self.key == next.key,
            "direction or arrival changed; no key sent"
        );
        if let (Some(a), Some(b)) = (self.point, next.point) {
            ensure!(
                (a[0] - b[0]).hypot(a[1] - b[1]) <= tolerance,
                "visual target moved"
            );
        }
        Ok(())
    }
}
fn steering(error: f64, zone: f64, distance: Option<(f64, f64)>) -> Decision {
    let (key, error) = match distance {
        Some((d, r)) if d <= r => (None, d),
        _ if error.abs() > zone => (Some(if error > 0.0 { 39 } else { 37 }), error.abs()),
        Some((d, _)) => (Some(b'W'), d),
        None => (None, error.abs()),
    };
    Decision {
        key,
        error,
        point: None,
    }
}
fn scalar(a: &Value, key: &str, default: f64, min: f64, max: f64) -> Result<f64> {
    a.get(key)
        .map_or(Some(default), Value::as_f64)
        .filter(|n| (min..=max).contains(n))
        .with_context(|| format!("invalid {key}"))
}
fn pair(name: &str, args: &Value, a: &RgbImage, b: &RgbImage) -> Result<Decision> {
    ensure!(a.dimensions() == b.dimensions(), "window resized");
    let size = a.dimensions().into();
    if name == "game_align" {
        let spec: ColorBlobSpec = serde_json::from_value(args["color_blob"].clone())?;
        let area = spec.validate(size)?;
        let zone = scalar(args, "deadzone", 5., 1., 500.)?;
        let sample = |img| -> Result<Decision> {
            let hit = recognition::find_color_blob(img, &spec, area, [0, 0])?;
            ensure!(
                hit.matched && !hit.ambiguous && hit.candidates == 1,
                "expected a unique color target"
            );
            let p = hit.blob.context("target lost")?.centroid;
            let dx = p[0] - f64::from(a.width()) / 2.;
            let dy = p[1] - f64::from(a.height()) / 2.;
            let key = if dx.abs().max(dy.abs()) <= zone {
                None
            } else if dx.abs() >= dy.abs() {
                Some(if dx > 0. { 39 } else { 37 })
            } else {
                Some(if dy > 0. { 40 } else { 38 })
            };
            Ok(Decision {
                key,
                error: dx.hypot(dy),
                point: Some(p),
            })
        };
        let first = sample(a)?;
        let last = sample(b)?;
        first.agrees(last, spec.max_drift_px.min(8.))?;
        return Ok(last);
    }
    let spec: MinimapHeadingSpec = serde_json::from_value(args["minimap"].clone())?;
    let validated = spec.validate(size)?;
    let zone = scalar(args, "angle_deadzone_deg", 6., 1., 90.)?;
    let approach = match args["mode"].as_str() {
        Some("turn_to_heading") => false,
        Some("minimap_approach") => true,
        _ => bail!("unsupported native navigation mode"),
    };
    let fixed = args
        .get("target_heading_deg")
        .map(|v| {
            v.as_f64()
                .filter(|v| (0.0..360.0).contains(v))
                .context("invalid heading")
        })
        .transpose()?;
    ensure!(
        fixed.is_some() != spec.target_blob.is_some()
            && (!approach || fixed.is_none())
            && (approach || args.get("arrive_radius_px").is_none()),
        "choose either a waypoint or a fixed turn angle"
    );
    let radius = scalar(args, "arrive_radius_px", 8., 2., 300.)?;
    let sample = |img| -> Result<(f64, Decision)> {
        let r = recognition::estimate_minimap_heading(img, &spec, &validated, [0, 0])?;
        let heading = r.heading_deg.context("no minimap heading")?;
        if let Some(target) = fixed {
            return Ok((
                heading,
                steering(shortest_angle_diff(target, heading), zone, None),
            ));
        }
        let t = r
            .target
            .filter(|t| t.matched && !t.ambiguous && t.candidates == 1)
            .context("missing or ambiguous waypoint")?;
        let mut d = steering(
            t.turn_error_deg.context("no bearing")?,
            zone,
            approach.then_some((t.distance_px.context("no distance")?, radius)),
        );
        d.point = Some(t.centroid.context("missing waypoint position")?);
        Ok((heading, d))
    };
    let (ha, first) = sample(a)?;
    let (hb, last) = sample(b)?;
    ensure!(
        shortest_angle_diff(ha, hb).abs() <= spec.max_drift_deg.min(8.),
        "heading changed"
    );
    first.agrees(
        last,
        spec.target_blob
            .as_ref()
            .map_or(0., |s| s.max_drift_px.min(8.)),
    )?;
    Ok(last)
}

pub(super) fn run(name: &str, args: &Value, io: &mut impl Port) -> Result<Value> {
    ensure!(
        args["confirm_input"] == true && args["review_steps"] == true,
        "native step review required"
    );
    let limit = args
        .get("max_iterations")
        .map_or(Some(4), Value::as_u64)
        .filter(|v| (1..=12).contains(v))
        .context("expected 1..=12 steps")?;
    let hold = args
        .get("step_hold_ms")
        .map_or(Some(120), Value::as_u64)
        .filter(|v| (50..=500).contains(v))
        .context("expected a short step")? as u16;
    let mut previous: Option<Decision> = None;
    for count in 0..=limit {
        let decision = pair(name, args, &io.frame()?, &io.frame()?)?;
        let Some(vk) = decision.key else {
            return Ok(
                json!({"reason":if name=="game_align" || args["mode"]=="turn_to_heading" {"aligned"}else{"arrived"},"steps":count,"confirmed_frames":2,"input_authorized":false}),
            );
        };
        ensure!(count < limit, "navigation step budget exhausted");
        if let Some(old) = previous {
            ensure!(
                old.key != decision.key || old.error - decision.error >= 0.5,
                "no measurable progress"
            );
            ensure!(
                !matches!(
                    (old.key, decision.key),
                    (Some(37), Some(39))
                        | (Some(39), Some(37))
                        | (Some(38), Some(40))
                        | (Some(40), Some(38))
                ),
                "direction reversed; inspect the view"
            );
        }
        io.send(
            Action::Key {
                vk,
                hold_ms: if vk == b'W' { hold } else { 60 },
            },
            |a, b| {
                let rechecked = pair(name, args, a, b)?;
                decision.agrees(rechecked, 8.)?;
                ensure!(
                    (rechecked.error - decision.error).abs() <= 8.,
                    "target changed after review"
                );
                Ok(())
            },
        )?;
        io.record(name, "key")?;
        previous = Some(decision);
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake {
        reads: usize,
        sent: usize,
        changed: bool,
        stalls: bool,
    }
    fn frame(x: u32) -> RgbImage {
        let mut img = RgbImage::new(64, 64);
        for y in 30..34 {
            for i in x..x + 4 {
                img.put_pixel(i, y, image::Rgb([255, 0, 0]));
            }
        }
        img
    }
    impl Port for Fake {
        fn frame(&mut self) -> Result<RgbImage> {
            self.reads += 1;
            Ok(frame(if self.sent == 0 || self.stalls {
                46
            } else {
                30
            }))
        }
        fn send(
            &mut self,
            key: Action,
            validate: impl FnOnce(&RgbImage, &RgbImage) -> Result<()>,
        ) -> Result<()> {
            assert_eq!(
                key,
                Action::Key {
                    vk: 39,
                    hold_ms: 60
                }
            );
            validate(&frame(46), &frame(if self.changed { 30 } else { 46 }))?;
            self.sent += 1;
            Ok(())
        }
        fn record(&mut self, _: &str, _: &str) -> Result<()> {
            Ok(())
        }
        fn repeated(&mut self, _: &str, _: Option<&str>) -> bool {
            false
        }
    }
    #[test]
    fn two_frames_before_and_after_move_and_no_blind_repeat() -> Result<()> {
        let args = json!({"review_steps":true,"confirm_input":true,"color_blob":{"rgb_min":[240,0,0],"rgb_max":[255,10,10],"min_area":8}});
        for (changed, stalls) in [(false, false), (true, false), (false, true)] {
            let mut f = Fake {
                reads: 0,
                sent: 0,
                changed,
                stalls,
            };
            let result = run("game_align", &args, &mut f);
            assert_eq!(f.sent, usize::from(!changed));
            if changed || stalls {
                assert!(result.is_err())
            } else {
                assert_eq!(result?["reason"], "aligned");
                assert_eq!(f.reads, 4);
            }
        }
        let mut ambiguous = frame(10);
        for y in 30..34 {
            for x in 48..52 {
                ambiguous.put_pixel(x, y, image::Rgb([255, 0, 0]));
            }
        }
        assert!(pair("game_align", &args, &ambiguous, &ambiguous).is_err());
        Ok(())
    }
    #[test]
    fn north_wrap_waypoint_stopping_and_disagreement() {
        assert_eq!(
            steering(shortest_angle_diff(3., 355.), 3., None).key,
            Some(39)
        );
        assert_eq!(
            steering(shortest_angle_diff(355., 3.), 3., None).key,
            Some(37)
        );
        let arrived = steering(35., 5., Some((3., 4.)));
        let walk = steering(1., 5., Some((5., 4.)));
        assert_eq!(arrived.key, None);
        assert_eq!(walk.key, Some(b'W'));
        assert!(walk.agrees(arrived, 8.).is_err());
    }
}

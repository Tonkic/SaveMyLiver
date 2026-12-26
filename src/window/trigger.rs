//! The source validates control identity and frame return before this detector runs.
use super::*;
use crate::event::sequence::{Gate, Test};
use crate::recognition::{self, OcrEngineMode};
#[derive(Default)]
struct Detector {
    seq: u64,
    baseline: Option<String>,
    previous: Option<f64>,
    streak: usize,
}
impl Detector {
    fn observe(&mut self, gate: &Gate, image: &RgbImage, seq: u64, age: u64) -> Result<bool> {
        ensure!(seq > self.seq && age <= gate.max_age_ms, "stale gate frame");
        self.seq = seq;
        let local = [0, 0, image.width(), image.height()];
        let matched = match &gate.test {
            Test::Anchor { sha256, absent } => {
                (anchor(image, local, false, None)?.as_ref() == Some(sha256)) != *absent
            }
            Test::Template { template, .. } => template.matches(image, local)?,
            Test::Text { label } => recognition::ocr_contains_in_frame(
                image,
                "multi",
                false,
                [0, 0],
                None,
                std::slice::from_ref(label),
                None,
                OcrEngineMode::Auto,
            )?
            .is_some(),
            Test::Stable { changed } => {
                let hash = crate::analysis::digest(image);
                let hit = self
                    .baseline
                    .as_ref()
                    .is_some_and(|b| (b != &hash) == *changed);
                if self.baseline.is_none() || !changed {
                    self.baseline = Some(hash);
                }
                hit
            }
            Test::Crossing {
                color,
                axis,
                line,
                increasing,
                band,
            } => {
                let outcome = recognition::find_color_blob(image, color, local, [0, 0])?;
                ensure!(!outcome.ambiguous, "ambiguous moving target");
                let Some(blob) = outcome.blob else {
                    ensure!(self.previous.is_none(), "moving target lost");
                    return Ok(false);
                };
                let sign = if *increasing { 1.0 } else { -1.0 };
                let distance = (blob.centroid[*axis] - f64::from(*line)) * sign;
                let Some(last) = self.previous.replace(distance) else {
                    return Ok(false);
                };
                let delta = distance - last;
                ensure!(
                    (0.0..=color.max_drift_px).contains(&delta),
                    "trajectory lost"
                );
                return Ok(last < 0.0 && distance >= 0.0 && distance <= f64::from(*band));
            }
        };
        self.streak = if matched { self.streak + 1 } else { 0 };
        Ok(self.streak >= 2)
    }
}
pub(super) fn age(meta: &Value) -> Result<u64> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_millis() as u64;
    now.checked_sub(
        meta["capturedAtMs"]
            .as_u64()
            .context("missing capture time")?,
    )
    .context("capture clock changed")
}
impl sequence::Sequence<'_> {
    pub(super) fn gate(
        &mut self,
        input: &mut Input<impl Backend>,
        source: &mut frames::Source,
        gate: &Gate,
        end: Instant,
        check: &impl Fn() -> Result<()>,
    ) -> Result<Value> {
        let deadline = end.min(Instant::now() + Duration::from_millis(gate.timeout_ms));
        let area = recognition::union_rect(self.area, gate.region);
        source.set_area(area)?;
        let mut detector = Detector::default();
        let [x, y, w, h] = gate.region;
        loop {
            check()?;
            ensure!(Instant::now() < deadline, "visual deadline");
            let f = input.frame(source)?;
            *self.frames += 1;
            ensure!(
                hit(self.graph, &f.pixels, area)?.id == self.node.id,
                "lost static guard"
            );
            let crop =
                image::imageops::crop_imm(&f.pixels, x - area[0], y - area[1], w, h).to_image();
            let found = detector.observe(
                gate,
                &crop,
                f.meta["sourceSeq"]
                    .as_u64()
                    .context("missing source sequence")?,
                age(&f.meta)?,
            )?;
            check()?;
            ensure!(
                Instant::now() < deadline && age(&f.meta)? <= gate.max_age_ms,
                "late visual result"
            );
            if found {
                source.set_area(self.area)?;
                return Ok(f.meta);
            }
        }
    }
}
#[test]
fn synthetic_crossings_are_directional_fresh_and_single_shot() -> Result<()> {
    let gate: Gate = serde_json::from_value(
        json!({"region":[0,0,48,16],"timeout_ms":200,"max_age_ms":30,"test":{"kind":"crossing","axis":0,"line":24,"band":4,"increasing":true,"color":{"rgb_min":[245,0,0],"rgb_max":[255,5,5],"select":"unique","min_fill_ratio":0.8,"min_area":8,"max_drift_px":8.0}}}),
    )?;
    let frame = |x: u32| {
        RgbImage::from_fn(48, 16, |a, b| {
            image::Rgb(if a.abs_diff(x) <= 1 && (5..=9).contains(&b) {
                [255, 0, 0]
            } else {
                [0, 0, 0]
            })
        })
    };
    for speed in [1, 2, 4] {
        let mut d = Detector::default();
        let mut hits = 0;
        for (i, x) in (8..42).step_by(speed).enumerate() {
            hits += usize::from(d.observe(&gate, &frame(x), i as u64 + 1, 5)?);
        }
        assert_eq!(hits, 1);
        assert!(d.observe(&gate, &frame(42), d.seq, 5).is_err());
    }
    let mut d = Detector::default();
    assert!(d.observe(&gate, &frame(12), 1, 31).is_err());
    assert!(!d.observe(&gate, &frame(16), 2, 0)?);
    assert!(d.observe(&gate, &frame(14), 3, 0).is_err());
    Ok(())
}

#[test]
fn synthetic_press_and_release_use_feedback_not_a_schedule() -> Result<()> {
    use std::cell::Cell;
    struct Fake(Cell<usize>);
    impl Backend for Fake {
        fn call(&self, _: &str, a: Value) -> Result<Value> {
            if a["action"] == "key_up" {
                self.0.set(self.0.get() + 1);
            }
            Ok(json!({"channelId":"c","sessionGeneration":"g","leaseId":"l","action":a["action"]}))
        }
    }
    let gate = |line: u32| {
        serde_json::from_value::<Gate>(
            json!({"region":[0,0,64,16],"timeout_ms":500,"max_age_ms":20,"test":{"kind":"crossing","axis":0,"line":line,"band":5,"increasing":true,"color":{"rgb_min":[240,0,0],"rgb_max":[255,10,10],"min_area":8,"max_drift_px":6,"select":"unique","min_fill_ratio":0.8}}}),
        )
    };
    let tmp = tempfile::tempdir()?;
    let api = Fake(Cell::new(0));
    let marker = tmp.path().join("pending");
    let mut results = Vec::new();
    for line in [18, 24] {
        let mut hits = 0;
        let mut errors = vec![];
        let mut injected_drops = 0;
        let mut timing_errors = vec![];
        let mut holds = vec![];
        for (step, end) in [(2, 28), (3, 48), (4, 48)] {
            let mut d = Detector::default();
            let mut release = Detector::default();
            let press = gate(line)?;
            let up = gate(end)?;
            let picture = |x: u32| {
                RgbImage::from_fn(64, 16, |u, v| {
                    image::Rgb(if u.abs_diff(x) <= 1 && (5..=9).contains(&v) {
                        [255, 0, 0]
                    } else {
                        [0, 0, 0]
                    })
                })
            };
            let meta = json!({"channelId":"c","sessionGeneration":"g","capturedAtMs":SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()});
            with_input(&api, &marker, |input| {
                input.acquire(&meta)?;
                // The fixture clock advances 12 ms per generated frame, including lost frames.
                for (tick, x) in (6..55).step_by(step).enumerate() {
                    if tick == 1 && step == 2 {
                        injected_drops += 1;
                        continue;
                    }
                    if d.observe(&press, &picture(x), u64::from(x), 1)? {
                        hits += usize::from(x.abs_diff(24) <= 4);
                        errors.push(x.abs_diff(24));
                        let expected_ms = 18 * 12 / step as i64;
                        timing_errors.push(tick as i64 * 12 - expected_ms);
                        return sequence::keys(input, &meta, &["space".into()], &|| Ok(()), |_| {
                            for (held, y) in (x..61).step_by(step).enumerate() {
                                if release.observe(&up, &picture(y), u64::from(y), 1)? {
                                    holds.push(held * 12);
                                    return Ok(());
                                }
                            }
                            anyhow::bail!("release gate missed")
                        });
                    }
                }
                anyhow::bail!("press gate missed")
            })?;
            assert!(!marker.exists());
        }
        assert_eq!(injected_drops, 1);
        assert!(holds[0] < holds[1]);
        results.push(json!({"hits":hits,"attempts":3,"offset_px":errors,"simulated_error_ms":timing_errors,"simulated_hold_ms":holds,"injected_drops":injected_drops}));
    }
    assert_eq!(api.0.get(), 6);
    assert_eq!(results[1]["hits"], 3);
    assert_eq!(results[1]["simulated_error_ms"], json!([0, 0, 6]));
    let meta = json!({"channelId":"c","sessionGeneration":"g","capturedAtMs":SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()});
    for reason in ["timeout", "target lost", "cancelled"] {
        let result = with_input(&api, &marker, |input| {
            input.acquire(&meta)?;
            sequence::keys(input, &meta, &["space".into()], &|| Ok(()), |_| {
                anyhow::bail!("{reason}")
            })
        });
        assert!(result.is_err());
        assert!(!marker.exists());
    }
    assert_eq!(api.0.get(), 9);
    assert!(results[0]["hits"].as_u64() < results[1]["hits"].as_u64());
    Ok(())
}

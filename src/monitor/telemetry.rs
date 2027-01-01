use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, RgbImage};
use std::{collections::VecDeque, io::Cursor, sync::Mutex};

struct Shot {
    id: Value,
    target: Value,
    n: u32,
    pixels: RgbImage,
}
static RING: Mutex<VecDeque<Shot>> = Mutex::new(VecDeque::new());

pub fn cached(run: &Value, frame: &Value, annotate: bool) -> Result<Value> {
    let item = run["frame_ring"]
        .as_array()
        .context("missing ring")?
        .iter()
        .find(|v| v["frame"] == *frame && v["cached"] == true)
        .context("frame unavailable")?;
    let mut pixels = RING
        .lock()
        .map_err(|_| anyhow::anyhow!("cache unavailable"))?
        .iter()
        .find(|s| s.id == run["id"] && s.target == run["target"] && *frame == s.n)
        .context("frame expired; use the original MCP process")?
        .pixels
        .clone();
    if annotate {
        pixels = crate::vision::overlay(
            pixels,
            &item["focus"],
            serde_json::from_value(run["area"].clone())?,
        )?;
    }
    let mut bytes = Cursor::new(vec![]);
    DynamicImage::ImageRgb8(pixels).write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(
        json!({"input_authorized":false,"historical":true,"run_id":run["id"],"area":run["area"],"frame":frame,"focus":item["focus"],"diagnosis":run["diagnosis"],"image":{"type":"image","mimeType":"image/png","data":STANDARD.encode(bytes.into_inner())}}),
    )
}
impl Run {
    pub fn area(&mut self, r: [u32; 4]) {
        self.data["area"] = json!(r);
    }
    pub fn focus(&mut self, node: &crate::event::Node) {
        let anchors: Vec<_> = node
            .anchors
            .iter()
            .chain(node.any_anchors.iter())
            .map(|a| a.region)
            .collect();
        let focus = json!({"region":node.region,"point":node.click,"anchors":anchors});
        self.data["focus"] = focus.clone();
        if let Some(last) = self.data["frame_ring"]
            .as_array_mut()
            .and_then(|v| v.last_mut())
        {
            last["focus"] = focus;
        }
    }
    pub fn frame_image(&mut self, n: u32, image: &RgbImage) -> Result<()> {
        self.data["frames"] = json!(n);
        let enabled = self.data["cache_frames"] == true;
        if enabled {
            let pixels = if image.width() <= 960 && image.height() <= 540 {
                image.clone()
            } else {
                let factor = (960.0 / image.width() as f64).min(540.0 / image.height() as f64);
                image::imageops::resize(
                    image,
                    ((factor * image.width() as f64) as u32).max(1),
                    ((factor * image.height() as f64) as u32).max(1),
                    image::imageops::FilterType::Nearest,
                )
            };
            let mut ring = RING
                .lock()
                .map_err(|_| anyhow::anyhow!("cache unavailable"))?;
            if ring.len() == 8 {
                ring.pop_front();
            }
            ring.push_back(Shot {
                id: self.data["id"].clone(),
                target: self.data["target"].clone(),
                n,
                pixels,
            });
        }
        let item = json!({"frame":n,"at_ms":self.start.elapsed().as_millis(),"cached":enabled,"focus":self.data["focus"]});
        let ring = self.data["frame_ring"]
            .as_array_mut()
            .context("missing ring")?;
        if ring.len() == 8 {
            ring.remove(0);
        }
        ring.push(item);
        if self.last.elapsed() >= Duration::from_millis(250) {
            self.publish()?;
        }
        Ok(())
    }
    pub fn timed<T>(&mut self, phase: &str, work: impl FnOnce() -> Result<T>) -> Result<T> {
        let start = Instant::now();
        let result = work();
        let us = start.elapsed().as_micros() as u64;
        let sum = &mut self.data["timings_us"][phase];
        *sum = json!(sum.as_u64().unwrap_or_default() + us);
        if result.is_err() {
            self.data["failed_phase"] = json!(phase);
        }
        if phase == "capture"
            && result.is_ok()
            && let Some(last) = self.data["timeline"]
                .as_array_mut()
                .and_then(|a| a.last_mut())
            && last["kind"] == phase
        {
            last["data"]["duration_us"] =
                json!(last["data"]["duration_us"].as_u64().unwrap_or_default() + us);
            last["data"]["count"] = json!(last["data"]["count"].as_u64().unwrap_or(1) + 1);
        } else {
            self.event(phase,json!({"duration_us":us,"ok":result.is_ok(),"at_us":start.duration_since(self.start).as_micros()}));
        }
        result
    }
    fn history_path(&self) -> PathBuf {
        self.path.with_extension(format!(
            "{:x}.history",
            Sha256::digest(json!([self.data["pack"], self.data["digest"]]).to_string())
        ))
    }
    pub(super) fn resume_history(&mut self) -> Result<()> {
        self.data["history"] = json!([]);
        let p = self.history_path();
        if self.data["mode"] == "event_execute" && p.try_exists()? {
            let meta = crate::local_paths::plain(&p)?;
            ensure!(
                meta.is_file() && meta.len() < 65536,
                "invalid action history"
            );
            let mut h: Vec<Value> = serde_json::from_slice(&fs::read(p)?)?;
            ensure!(h.len() <= 16, "invalid history");
            h.retain(|a| now().saturating_sub(a["at"].as_u64().unwrap_or_default()) < 300_000);
            self.data["history"] = json!(h);
        }
        Ok(())
    }
    pub(super) fn remember(&mut self, a: &Value) -> Result<()> {
        if self.data["mode"] != "event_execute" {
            return Ok(());
        }
        let item = json!({"node":a["node"],"skill":a["skill"],"at":now(),"id":self.data["id"]});
        let h = self.data["history"].as_array_mut().unwrap();
        if h.len() == 16 {
            h.remove(0);
        }
        h.push(item);
        crate::local_paths::atomic(
            &self.history_path(),
            &serde_json::to_vec(&self.data["history"])?,
        )
    }
    pub(super) fn cross_loop(&mut self, node: &str, skill: Option<&str>) -> bool {
        let Some(h) = self.data["history"].as_array() else {
            return false;
        };
        for period in 1..=h.len() / 2 {
            let (old, new) = h[h.len() - period * 2..].split_at(period);
            if new[0]["node"] == node
                && new[0]["skill"].as_str() == skill
                && old
                    .iter()
                    .zip(new)
                    .all(|(a, b)| a["node"] == b["node"] && a["skill"] == b["skill"])
            {
                if old[0]["id"] != self.data["id"] {
                    self.data["cross_run_loop"] =
                        json!({"period":period,"node":node,"skill":skill});
                }
                return true;
            }
        }
        false
    }
    pub(super) fn diagnose(&mut self, result: &Result<Value>) -> Result<()> {
        let reason = self.data["reason"].as_str().unwrap_or_default();
        let code = match reason {
            "confirmed" => "terminal_confirmed",
            "before_click" | "before_key" | "before_sequence" => "preview",
            "after_key_handoff" | "after_click_handoff" => {
                if result.as_ref().is_ok_and(|v| v["screen_changed"] == true) {
                    "changed_unconfirmed"
                } else {
                    "source_still_visible"
                }
            }
            r if r.contains("release unconfirmed") => "release_uncertain",
            r if r.contains("pointer") || r.contains("after move") => "target_moved",
            r if r.contains("repeated") => "loop_blocked",
            r if r.contains("ambiguous") => "ambiguous_screen",
            r if r.contains("unknown screen") => "unknown_screen",
            r if r.contains("unstable") || r.contains("returned") => "unstable_screen",
            r if r.contains("unexpected state") => "unexpected_successor",
            r if r.contains("cancelled") => "cancelled",
            _ if matches!(self.data["failed_phase"].as_str(), Some("input" | "move")) => {
                "delivery_unconfirmed"
            }
            _ if self.data["failed_phase"]
                .as_str()
                .is_some_and(|p| p.ends_with("capture")) =>
            {
                "capture_failed"
            }
            r if r.contains("timeout")
                && self.data["transition"]["old_frames"]
                    .as_u64()
                    .unwrap_or_default()
                    > 0
                && self.data["transition"]["transient_frames"] == 0 =>
            {
                "source_timeout"
            }
            r if r.contains("timeout") => "confirmation_timeout",
            _ => "stopped",
        };
        self.data["diagnosis"] =
            json!({"code":code,"failed_phase":self.data["failed_phase"],"auto_retry":false});
        self.event("finish", self.data["diagnosis"].clone());
        if self.data["mode"] == "event_execute" {
            if code == "terminal_confirmed" {
                self.data["history"] = json!([]);
            }
            crate::local_paths::atomic(
                &self.history_path(),
                &serde_json::to_vec(&self.data["history"])?,
            )?;
        }
        Ok(())
    }
}
#[test]
fn transition_timeout_distinguishes_unrecognized_frames() {
    for (old, unknown, code) in [
        (1, 125, "confirmation_timeout"),
        (0, 0, "confirmation_timeout"),
        (8, 0, "source_timeout"),
    ] {
        let mut run = Run {
            path: PathBuf::new(),
            start: Instant::now(),
            last: Instant::now(),
            transition: None,
            data: json!({"timeline":[],"reason":"transition timeout; handoff",
                "transition":{"old_frames":old,"transient_frames":unknown}}),
        };
        run.diagnose(&Ok(Value::Null)).unwrap();
        assert_eq!(run.data["diagnosis"]["code"], code);
        assert_eq!(run.data["diagnosis"]["auto_retry"], false);
    }
}

#[test]
fn ring_and_history() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut run = Run {
        path: dir.path().join("run.json"),
        data: json!({"id":"one","target":"t","mode":"event_execute","pack":"p","digest":"d","timeline":[],"frame_ring":[],"actions":[]}),
        start: Instant::now(),
        last: Instant::now(),
        transition: None,
    };
    run.resume_history()?;
    run.area([0, 0, 16, 16]);
    let image = RgbImage::new(16, 16);
    run.frame_image(1, &image)?;
    assert!(cached(&run.data, &json!(1), false).is_err());
    run.timed("capture", || Ok(()))?;
    run.finish(&Err(anyhow::anyhow!("unknown screen; handoff")))?;
    assert_eq!(run.data["diagnosis"]["code"], "unknown_screen");
    assert!(run.data["timings_us"]["capture"].is_number());
    run.data["focus"] = json!({"region":[1,1,10,10],"point":[5,5]});
    run.set_cache_frames(true);
    for n in 2..=10 {
        run.frame_image(n, &image)?;
    }
    assert!(cached(&run.data, &json!(2), false).is_err());
    for n in 3..=10 {
        assert_eq!(cached(&run.data, &json!(n), true)?["historical"], true);
    }
    let reply = crate::vision::content(cached(&run.data, &json!(10), true)?);
    assert_eq!(reply["content"][1]["mimeType"], "image/png");
    assert!(
        reply["content"][1]["data"]
            .as_str()
            .unwrap()
            .starts_with("iVBOR")
    );
    assert_eq!(reply["structuredContent"]["input_authorized"], false);
    for (phase, expected) in [
        ("input", "delivery_unconfirmed"),
        ("post_capture", "capture_failed"),
        ("confirmation", "confirmation_timeout"),
    ] {
        run.data["failed_phase"] = json!(phase);
        run.finish(&Err(anyhow::anyhow!("timeout")))?;
        assert_eq!(run.data["diagnosis"]["code"], expected);
    }
    run.data["failed_phase"] = Value::Null;
    for id in ["one", "two"] {
        run.data["id"] = json!(id);
        run.resume_history()?;
        assert!(!run.cross_loop("x", Some("click")));
        run.node("x".into());
        run.action(Some("click"), 1, None)?;
        run.resume_history()?;
        assert_eq!(
            run.data["history"].as_array().unwrap().last().unwrap()["id"],
            id
        );
        run.finish(&Ok(
            json!({"reason":"after_click_handoff","screen_changed":false}),
        ))?;
    }
    run.data["id"] = json!("three");
    run.resume_history()?;
    assert!(run.cross_loop("x", Some("click")));
    assert!(!run.cross_loop("y", Some("click")));
    run.data["digest"] = json!("new");
    run.resume_history()?;
    assert!(!run.cross_loop("x", Some("click")));
    Ok(())
}

#[test]
fn overlay_scales_crop() -> Result<()> {
    let scaled = crate::vision::overlay(
        RgbImage::new(32, 32),
        &json!({"region":[10,20,60,60],"point":[42,52]}),
        [10, 20, 64, 64],
    )?;
    assert_eq!(scaled.get_pixel(16, 16).0, [255, 210, 0]);
    assert_eq!(scaled.get_pixel(0, 0).0, [0, 220, 90]);
    Ok(())
}

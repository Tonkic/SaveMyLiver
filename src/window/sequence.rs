//! Bounded actions under the caller's channel lock, control stream and lease.
use super::{
    input::{Input, send},
    trigger,
};
use crate::{
    event::{
        Graph, Node,
        sequence::{Command, Gate},
    },
    frames,
    modules::scene::hit,
    yomori::Backend,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
#[cfg(test)]
use {
    super::input::with_input,
    std::time::{SystemTime, UNIX_EPOCH},
};

pub(super) fn preflight(p: &crate::modules::Program, lease: bool, confirmed: bool) -> Result<()> {
    for a in p
        .graphs
        .values()
        .flat_map(|g| &g.nodes)
        .flat_map(|n| &n.sequence)
    {
        ensure!(
            lease && confirmed,
            "sequence needs a control lease, digest and explicit confirmation"
        );
        ensure!(
            !matches!(a.command, Command::MoveRelative { .. }),
            "relative motion lacks a frame-bound lease receipt"
        );
    }
    Ok(())
}
fn until(end: Instant, check: &impl Fn() -> Result<()>) -> Result<()> {
    loop {
        check()?;
        let Some(left) = end.checked_duration_since(Instant::now()) else {
            return Ok(());
        };
        std::thread::sleep(left.min(Duration::from_millis(8)));
    }
}
// Attempt every release even when the corresponding down receipt was lost.
pub(super) fn keys<B: Backend>(
    input: &mut Input<B>,
    meta: &Value,
    keys: &[String],
    check: &impl Fn() -> Result<()>,
    hold: impl FnOnce(&mut Input<B>) -> Result<()>,
) -> Result<()> {
    let lease = input.lease.as_ref().context("no lease")?.0.clone();
    let mut attempted = 0;
    let result = (|| {
        for (i, k) in keys.iter().enumerate() {
            check()?;
            attempted = i + 1;
            input.uncertain = true;
            send(
                input.api,
                meta,
                "key_down",
                json!({"lease_id":lease,"key":k}),
            )?;
            input.uncertain = false;
        }
        hold(input)
    })();
    let mut released = true;
    for k in keys[..attempted].iter().rev() {
        released &= send(input.api, meta, "key_up", json!({"lease_id":lease,"key":k})).is_ok();
    }
    input.uncertain |= !released;
    ensure!(released, "sequence release unconfirmed");
    result
}
pub(super) struct Sequence<'a> {
    pub node: &'a Node,
    pub graph: &'a Graph,
    pub area: [u32; 4],
    pub frames: &'a mut u32,
}
impl Sequence<'_> {
    fn gate(
        &mut self,
        input: &mut Input<impl Backend>,
        source: &mut frames::Source,
        gate: &Gate,
        end: Instant,
        check: &impl Fn() -> Result<()>,
    ) -> Result<Value> {
        let deadline = end.min(Instant::now() + Duration::from_millis(gate.timeout_ms));
        let area = crate::recognition::union_rect(self.area, gate.region);
        source.set_area(area)?;
        let mut detector = trigger::Detector::default();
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
                trigger::age(&f.meta)?,
            )?;
            check()?;
            ensure!(
                Instant::now() < deadline && trigger::age(&f.meta)? <= gate.max_age_ms,
                "late visual result"
            );
            if found {
                source.set_area(self.area)?;
                return Ok(f.meta);
            }
        }
    }

    fn confirm(
        &mut self,
        input: &mut Input<impl Backend>,
        source: &mut frames::Source,
        check: &impl Fn() -> Result<()>,
    ) -> Result<Value> {
        let mut meta = Value::Null;
        for _ in 0..2 {
            check()?;
            let f = input.frame(source)?;
            *self.frames += 1;
            ensure!(
                hit(self.graph, &f.pixels, self.area)?.id == self.node.id,
                "sequence state changed"
            );
            meta = f.meta;
        }
        check()?;
        Ok(meta)
    }
    pub fn execute(
        &mut self,
        input: &mut Input<impl Backend>,
        source: &mut frames::Source,
        check: impl Fn() -> Result<()>,
        ready: impl Fn() -> Result<()>,
    ) -> Result<Value> {
        ensure!(
            source.transport_name() == "d3d11" && input.v2.is_none(),
            "sequence needs D3D11 lease"
        );
        let start = Instant::now();
        let mut samples = vec![];
        let check = || {
            check()?;
            crate::exploration_evidence::check()?;
            ensure!(
                start.elapsed() < Duration::from_secs(11),
                "sequence timeout"
            );
            Ok(())
        };
        for a in &self.node.sequence {
            let target = start + Duration::from_millis(a.at_ms);
            until(target, &check)?;
            let mut meta = self.confirm(input, source, &check)?;
            let mut scheduled = target;
            if let Some(gate) = &a.when {
                meta = self.gate(input, source, gate, start + Duration::from_secs(10), &check)?;
                scheduled = Instant::now();
            }
            input.acquire(&meta)?;
            input.fence = None;
            if let Command::Drag { from, .. } = &a.command {
                ready()?;
                check()?;
                ensure!(
                    target.elapsed() <= Duration::from_millis(a.tolerance()),
                    "late preposition"
                );
                input.position(&meta, *from, false)?;
                meta = self.confirm(input, source, &check)?;
            }
            ready()?;
            check()?;
            if let Some(gate) = &a.when {
                ensure!(trigger::age(&meta)? <= gate.max_age_ms, "expired trigger");
            }
            let late = scheduled.elapsed();
            ensure!(
                late <= Duration::from_millis(a.tolerance()),
                "sequence deadline missed; verify completed steps and current state"
            );
            match &a.command {
                Command::Keys {
                    keys: chord,
                    hold_ms,
                } => keys(input, &meta, chord, &check, |input| {
                    let end = Instant::now() + Duration::from_millis(*hold_ms);
                    if let Some(gate) = &a.release_when {
                        self.gate(input, source, gate, end, &check)?;
                        Ok(())
                    } else {
                        until(end, &check)
                    }
                })?,
                Command::Drag {
                    from,
                    to,
                    steps,
                    hold_ms,
                } => {
                    let lease = input.lease.as_ref().context("no lease")?.0.clone();
                    input.uncertain = true;
                    let movement = send(
                        input.api,
                        &meta,
                        "mouse_down",
                        json!({"lease_id":lease,"button":"left","x":from[0],"y":from[1]}),
                    )
                    .and_then(|_| {
                        input.uncertain = false;
                        let down = Instant::now();
                        for j in 1..=*steps {
                            let due = down
                                + Duration::from_millis(
                                    *hold_ms * u64::from(j) / u64::from(*steps),
                                );
                            until(due, &check)?;
                            ensure!(
                                due.elapsed() <= Duration::from_millis(a.tolerance()),
                                "late drag"
                            );
                            let axis = |i: usize| (from[i] * (*steps - j) + to[i] * j) / *steps;
                            input.position(&meta, [axis(0), axis(1)], false)?;
                        }
                        Ok(())
                    });
                    let release = send(
                        input.api,
                        &meta,
                        "mouse_up",
                        json!({"lease_id":lease,"button":"left"}),
                    );
                    input.uncertain |= release.is_err();
                    release?;
                    movement?;
                }
                Command::MoveRelative { .. } => anyhow::bail!("relative motion unavailable"),
            }
            samples.push(json!({"planned_ms":a.at_ms,"local_late_us":late.as_micros(),"release_ack":true,"cost":a.cost(),"visual_trigger":a.when.is_some(),"conditional_release":a.release_when.is_some(),"dropped_frames":"unknown"}));
        }
        Ok(json!({"sequence":samples,"backend_timing":"unknown"}))
    }
}
#[test]
fn lost_second_down_releases_both_in_reverse() -> Result<()> {
    use std::cell::RefCell;
    struct Fake(RefCell<Vec<String>>);
    impl Backend for Fake {
        fn call(&self, _: &str, a: Value) -> Result<Value> {
            let op = a["action"].as_str().unwrap();
            let key = a["key"].as_str().unwrap_or("");
            self.0.borrow_mut().push(format!("{op}:{key}"));
            ensure!(op != "key_down" || key != "space", "lost");
            Ok(json!({"channelId":"c","sessionGeneration":"g","action":op,"leaseId":"l"}))
        }
    }
    let api = Fake(RefCell::new(vec![]));
    let tmp = tempfile::tempdir()?;
    let guard = tmp.path().join("pending");
    let meta = json!({"channelId":"c","sessionGeneration":"g","capturedAtMs":SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()});
    assert!(
        with_input(&api, &guard, |input| {
            input.acquire(&meta)?;
            keys(
                input,
                &meta,
                &["left".into(), "space".into()],
                &|| Ok(()),
                |_| Ok(()),
            )
        })
        .is_err()
    );
    assert_eq!(
        &api.0.borrow()[3..],
        &["key_up:space", "key_up:left", "close:"]
    );
    assert!(guard.exists());
    Ok(())
}

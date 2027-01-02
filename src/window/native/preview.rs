//! The native graph adapter can read only the pinned frame. Its only executable step is wait.
use crate::{
    event::Node,
    modules::{
        Cursor, Program,
        execution::{self, Action, Delivery, Dispatch, Observation, Outcome, Rules, Step},
        scene,
    },
    session_agent::{Request, Target},
};
use anyhow::{Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

struct Preview<'a> {
    size: [u32; 2],
    read: &'a mut dyn FnMut() -> Result<(u64, RgbImage)>,
    check: &'a dyn Fn() -> Result<()>,
    deadline: Option<Instant>,
    frames: u32,
    seq: u64,
}
impl Preview<'_> {
    fn ready(&self) -> Result<()> {
        (self.check)()?;
        ensure!(
            self.deadline.is_none_or(|d| Instant::now() < d),
            "transition timeout; handoff"
        );
        Ok(())
    }
    fn next(&mut self) -> Result<RgbImage> {
        self.ready()?;
        let (stamp, img) = (self.read)()?;
        self.ready()?;
        ensure!(
            stamp > self.seq && img.dimensions() == (self.size[0], self.size[1]),
            "stale or resized native frame"
        );
        self.seq = stamp;
        self.frames += 1;
        Ok(img)
    }
}
impl Observation for Preview<'_> {
    type Binding = ();
    fn observe<'a>(
        &mut self,
        cursor: &Cursor<'a>,
        previous: Option<&'a Node>,
    ) -> Result<(Step<'a>, ())> {
        let area = [0, 0, self.size[0], self.size[1]];
        let graph = cursor.graph();
        loop {
            let a = self.next()?;
            if scene::previous_only(graph, previous, &a, area)? {
                continue;
            }
            let node = scene::hit(graph, &a, area)?;
            ensure!(cursor.accepts(&node.id), "unexpected state; handoff");
            drop(a);
            scene::confirm(graph, previous, node, &self.next()?, area)?;
            self.ready()?;
            self.deadline = None;
            return Ok((
                Step {
                    node,
                    previous,
                    area,
                },
                (),
            ));
        }
    }
    fn observed(&mut self, _: &str) {}
    fn decision(&mut self, _: bool, _: &str, _: &Node, _: bool) -> Result<()> {
        Ok(())
    }
    fn advanced(&mut self, _: &str) {}
}
impl Dispatch for Preview<'_> {
    type Applied = Duration;
    fn dispatch(
        &mut self,
        step: &Step<'_>,
        _: &Cursor<'_>,
        _: (),
        action: Action<'_>,
    ) -> Result<Delivery<Duration>> {
        ensure!(
            matches!(action, Action::Wait),
            "unsupported native event action"
        );
        Ok(Delivery::Applied(Duration::from_millis(
            step.node.transition_ms.unwrap_or(15000),
        )))
    }
    fn record(&mut self, node: &Node, _: &Duration) -> Result<()> {
        ensure!(
            node.skill.as_deref() == Some("wait"),
            "unsupported native event action"
        );
        Ok(())
    }
    fn transition(&mut self, timeout: Duration, _: Value) {
        self.deadline = Some(Instant::now() + timeout);
    }
    fn restart(&mut self, _: &Node) -> Result<()> {
        bail!("native preview cannot restart control")
    }
    fn post_check(&mut self, _: &Node, _: &Duration, _: bool) -> Result<([bool; 2], bool)> {
        bail!("native preview cannot confirm input")
    }
    fn receipt(_: Duration) -> Option<Value> {
        None
    }
}

pub(super) fn observe(
    program: &Program,
    live: bool,
    check: impl Fn() -> Result<()>,
    mut read: impl FnMut(Request) -> Result<(u64, RgbImage)>,
    target: &Target,
) -> Result<Value> {
    let start = Instant::now();
    let mut frame = || {
        read(Request::Frame {
            target: target.clone(),
        })
    };
    let mut view = Preview {
        size: target.size,
        read: &mut frame,
        check: &check,
        deadline: None,
        frames: 0,
        seq: 0,
    };
    let rules = Rules {
        live,
        segments: 1,
        root_budget: program.graphs[&program.name].budget,
        ignore_loop: false,
        reviewed_entry: None,
    };
    let report = execution::drive(Cursor::new(program)?, None, rules, &mut view)?;
    let mut out = json!({"mode":if live {"live"} else {"watch"},"transport":"d3d11","trace":report.trace,"frames":view.frames,
        "elapsed_us":start.elapsed().as_micros(),"pack":program.name,"digest":program.digest,"input_authorized":false,"input_dispatched":false,"rewards_verified":false});
    match report.outcome {
        Outcome::Confirmed { terminal, .. } => {
            out["node"] = json!(terminal);
            out["graph_terminal"] = json!(terminal);
            out["reason"] = json!("confirmed");
        }
        Outcome::Preview {
            label,
            node,
            reason,
        } => {
            out["node"] = json!(label);
            out["reason"] = json!(reason);
            if let Some(point) = node.click {
                out["click"] = json!(point);
                out["atomic_click"] = json!(node.atomic_click);
                out["preposition"] = json!(node.preposition);
            } else if let Some(key) = &node.key {
                out["key"] = json!(key);
            } else {
                out["cost"] = json!(node.cost());
            }
        }
        _ => bail!("unsupported native event action"),
    }
    Ok(out)
}

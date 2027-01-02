//! A confirmed step still needs an independent approval and a new pair of frames.
use super::entry::key_code;
use crate::{
    event::Node,
    modules::{
        Cursor, Program,
        execution::{self, Action, Delivery, Dispatch, Observation, Outcome, Rules, Step},
        scene,
    },
    session_agent::Action as Stroke,
};
use anyhow::{Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(super) trait Port {
    fn frame(&mut self) -> Result<RgbImage>;
    fn send(
        &mut self,
        action: Stroke,
        validate: impl FnOnce(&RgbImage, &RgbImage) -> Result<()>,
    ) -> Result<()>;
    fn record(&mut self, label: &str, skill: &str) -> Result<()>;
    fn repeated(&mut self, label: &str, skill: Option<&str>) -> bool;
}
struct Live<'a, P> {
    port: &'a mut P,
    area: [u32; 4],
    deadline: Option<Instant>,
    label: String,
    sent: usize,
}
impl<P: Port> Live<'_, P> {
    fn check(&self) -> Result<()> {
        ensure!(
            self.deadline.is_none_or(|t| Instant::now() < t),
            "transition timeout; handoff"
        );
        Ok(())
    }
    fn next(&mut self) -> Result<RgbImage> {
        self.check()?;
        let img = self.port.frame()?;
        self.check()?;
        Ok(img)
    }
}
impl<P: Port> Observation for Live<'_, P> {
    type Binding = ();
    fn observe<'a>(
        &mut self,
        cursor: &Cursor<'a>,
        previous: Option<&'a Node>,
    ) -> Result<(Step<'a>, ())> {
        let graph = cursor.graph();
        loop {
            let a = self.next()?;
            if scene::previous_only(graph, previous, &a, self.area)? {
                continue;
            }
            let node = scene::hit(graph, &a, self.area)?;
            ensure!(cursor.accepts(&node.id), "unexpected state; handoff");
            drop(a);
            scene::confirm(graph, previous, node, &self.next()?, self.area)?;
            self.check()?;
            self.deadline = None;
            return Ok((
                Step {
                    node,
                    previous,
                    area: self.area,
                },
                (),
            ));
        }
    }
    fn observed(&mut self, label: &str) {
        self.label = label.into();
    }
    fn decision(&mut self, permitted: bool, label: &str, node: &Node, _: bool) -> Result<()> {
        ensure!(permitted, "budget exhausted");
        ensure!(
            !self.port.repeated(label, node.skill.as_deref()),
            "repeated action; handoff"
        );
        Ok(())
    }
    fn advanced(&mut self, _: &str) {}
}
impl<P: Port> Dispatch for Live<'_, P> {
    type Applied = (Instant, Duration);
    fn dispatch(
        &mut self,
        step: &Step<'_>,
        cursor: &Cursor<'_>,
        _: (),
        action: Action<'_>,
    ) -> Result<Delivery<Self::Applied>> {
        let stroke = match action {
            Action::Wait => None,
            Action::Key(key) => Some(Stroke::Key {
                vk: key_code(key)?,
                hold_ms: 60,
            }),
            Action::Click([x, y]) => Some(Stroke::Click { x, y }),
            Action::Sequence => bail!("unsupported native sequence"),
        };
        let limit = if let Some(stroke) = stroke {
            self.port.send(stroke, |a, b| {
                for img in [a, b] {
                    scene::confirm(cursor.graph(), step.previous, step.node, img, step.area)?;
                }
                Ok(())
            })?;
            self.sent += 1;
            2000
        } else {
            15000
        };
        Ok(Delivery::Applied((
            Instant::now(),
            Duration::from_millis(step.node.transition_ms.unwrap_or(limit)),
        )))
    }
    fn record(&mut self, node: &Node, _: &Self::Applied) -> Result<()> {
        self.port
            .record(&self.label, node.skill.as_deref().unwrap_or_default())
    }
    fn restart(&mut self, _: &Node) -> Result<()> {
        Ok(())
    }
    fn post_check(
        &mut self,
        node: &Node,
        applied: &Self::Applied,
        _: bool,
    ) -> Result<([bool; 2], bool)> {
        self.deadline = Some(applied.0 + applied.1);
        let mut visible = [false; 2];
        for matched in &mut visible {
            *matched = scene::matches_node(node, &self.next()?, self.area)?;
        }
        self.check()?;
        Ok((visible, false))
    }
    fn receipt(_: Self::Applied) -> Option<Value> {
        None
    }
    fn transition(&mut self, applied: Self::Applied, _: Value) {
        self.deadline = Some(applied.0 + applied.1);
    }
}

pub(super) fn execute(program: &Program, size: [u32; 2], port: &mut impl Port) -> Result<Value> {
    let mut io = Live {
        port,
        area: [0, 0, size[0], size[1]],
        deadline: None,
        label: String::new(),
        sent: 0,
    };
    let report = execution::drive(
        Cursor::new(program)?,
        None,
        Rules {
            live: true,
            segments: 1,
            root_budget: program.graphs[&program.name].budget,
            ignore_loop: false,
            reviewed_entry: None,
        },
        &mut io,
    )?;
    let mut out = json!({"mode":"live","trace":report.trace,"input_dispatched":io.sent>0,"dispatched_actions":io.sent,"rewards_verified":false,"progress_confirmed":false,"input_authorized":false});
    match report.outcome {
        Outcome::Confirmed { terminal, .. } => {
            out["reason"] = json!("confirmed");
            out["graph_terminal"] = json!(terminal);
            out["node"] = json!(terminal);
        }
        Outcome::Handoff { key, visible, .. } => {
            out["reason"] = json!(if key {
                "after_key_handoff"
            } else {
                "after_click_handoff"
            });
            out["handoff"] = json!(true);
            out["source_matches"] = json!(visible);
            out["screen_changed"] = json!(visible == [false, false]);
        }
        _ => bail!("unexpected native graph result"),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake {
        a: RgbImage,
        b: RgbImage,
        reads: usize,
        changed: bool,
        sent: usize,
        recorded: usize,
    }
    impl Port for Fake {
        fn frame(&mut self) -> Result<RgbImage> {
            self.reads += 1;
            Ok(if self.reads <= 2 {
                self.a.clone()
            } else {
                self.b.clone()
            })
        }
        fn send(
            &mut self,
            action: Stroke,
            validate: impl FnOnce(&RgbImage, &RgbImage) -> Result<()>,
        ) -> Result<()> {
            assert_eq!(action, Stroke::Click { x: 3, y: 4 });
            validate(&self.a, if self.changed { &self.b } else { &self.a })?;
            self.sent += 1;
            Ok(())
        }
        fn record(&mut self, label: &str, skill: &str) -> Result<()> {
            assert_eq!((label, skill), ("start", "click"));
            self.recorded += 1;
            Ok(())
        }
        fn repeated(&mut self, _: &str, _: Option<&str>) -> bool {
            false
        }
    }
    #[test]
    fn changed_after_approval_never_clicks_and_success_confirms_successor() -> Result<()> {
        let a = RgbImage::new(32, 24);
        let b = RgbImage::from_pixel(32, 24, image::Rgb([80; 3]));
        let hash = |img| crate::anchors::fingerprint(img, [0, 0, 16, 16]);
        let p = Program::from_reader("demo", |_| {
            Ok(json!({"size":[32,24],"entry":"start","budget":1,"nodes":[
            {"id":"start","region":[0,0,16,16],"sha256":hash(&a)?,"skill":"click","click":[3,4],"next":["end"]},
            {"id":"end","region":[0,0,16,16],"sha256":hash(&b)?,"next":[]}]}))
        })?;
        for changed in [true, false] {
            let mut f = Fake {
                a: a.clone(),
                b: b.clone(),
                changed,
                reads: 0,
                sent: 0,
                recorded: 0,
            };
            let out = execute(&p, [32, 24], &mut f);
            if changed {
                assert!(out.is_err());
                assert_eq!(f.sent, 0);
            } else {
                let out = out?;
                assert_eq!(out["graph_terminal"], "end");
                assert_eq!(out["rewards_verified"], false);
                assert_eq!(f.sent, 1);
                assert_eq!(f.reads, 4);
            }
            assert_eq!(f.sent, f.recorded);
        }
        Ok(())
    }
}

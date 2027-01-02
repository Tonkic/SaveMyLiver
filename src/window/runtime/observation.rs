//! Only a stable pair in the current transition can provide the next control binding.
use super::Session;
use crate::{
    event::Node,
    modules::{
        Cursor,
        execution::{Observation, Step},
        scene,
    },
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

pub(super) struct Confirmed(pub(super) Value);

impl Observation for Session<'_, '_, '_> {
    type Binding = Confirmed;

    fn observe<'a>(
        &mut self,
        cursor: &Cursor<'a>,
        previous: Option<&'a Node>,
    ) -> Result<(Step<'a>, Confirmed)> {
        let monitor = &mut *self.monitor;
        let transport = self.source.transport_name();
        loop {
            (self.check)()?;
            self.progress.observing = self.eligible && transport == "d3d11";
            let mut area = cursor.step_area(previous)?;
            if self.trial
                && let Some(authorized) = crate::exploration_evidence::area()
            {
                area = crate::recognition::union_rect(area, authorized);
            }
            self.source.set_area(area)?;
            monitor.area(area);
            monitor.position(cursor.position());
            monitor.check_transition()?;
            let a = monitor.timed("capture", || self.input.frame(self.source))?;
            if let Some(saved) = self.saved {
                saved.frame(&a.meta, transport)?;
            } else if self.progress.observing && self.frames == 0 {
                self.progress.generation = a.meta["sessionGeneration"].clone();
            }
            if self.needs_hold {
                self.input.ensure_hold_observation(&a.meta)?;
                self.needs_hold = false;
            }
            self.frames += 1;
            monitor.frame_image(self.frames, &a.pixels)?;
            (self.check)()?;
            monitor.check_transition()?;
            let graph = cursor.graph();
            if scene::previous_only(graph, previous, &a.pixels, area)? {
                ensure!(
                    self.saved.is_none() || monitor.in_transition(),
                    "previous screen returned; handoff"
                );
                monitor.old_frame();
                continue;
            }
            let node = match monitor.timed("recognition", || scene::hit(graph, &a.pixels, area)) {
                Ok(node) => node,
                Err(err)
                    if monitor.in_transition() && err.to_string() == "unknown screen; handoff" =>
                {
                    monitor.transient_frame();
                    continue;
                }
                Err(err) => return Err(err),
            };
            drop(a);
            monitor.focus(node);
            ensure!(cursor.accepts(&node.id), "unexpected state; handoff");
            monitor.check_transition()?;
            let b = monitor.timed("capture", || self.input.frame(self.source))?;
            if let Some(saved) = self.saved {
                saved.frame(&b.meta, transport)?;
            }
            self.frames += 1;
            monitor.frame_image(self.frames, &b.pixels)?;
            (self.check)()?;
            monitor.check_transition()?;
            monitor.timed("confirmation", || {
                scene::confirm(graph, previous, node, &b.pixels, area)
            })?;
            (self.check)()?;
            monitor.confirm_transition(cursor.label(node))?;
            self.progress.observing = false;
            if self.saved.is_some() {
                super::lifecycle::verify_return(self.input.api, self.target)?;
                (self.check)()?;
            }
            monitor.node(cursor.label(node));
            return Ok((
                Step {
                    node,
                    previous,
                    area,
                },
                Confirmed(b.meta),
            ));
        }
    }

    fn observed(&mut self, label: &str) {
        self.monitor
            .event("recognition", json!({"node":label,"frame":self.frames}));
    }
    fn decision(
        &mut self,
        permitted: bool,
        label: &str,
        node: &Node,
        ignore_loop: bool,
    ) -> Result<()> {
        self.monitor.timed("decision", || {
            ensure!(permitted, "budget exhausted");
            Ok(())
        })?;
        ensure!(
            ignore_loop
                || !self
                    .monitor
                    .should_stop_for_loop(label, node.skill.as_deref()),
            "repeated action; handoff"
        );
        if crate::exploration_evidence::active() {
            crate::exploration_evidence::node(label.to_owned());
        }
        Ok(())
    }
    fn advanced(&mut self, id: &str) {
        if self.eligible {
            self.progress.path.push(id.to_owned());
        }
    }
}

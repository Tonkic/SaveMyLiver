//! Apply one confirmed step. Do not decide the next graph state or retry a command.
use super::super::input::{require_atomic, send};
use super::{Session, observation::Confirmed, sequence};
use crate::{
    channel::channel_ready,
    event::Node,
    modules::{
        self, Cursor,
        execution::{Action, Delivery, Dispatch, Step},
        scene,
    },
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(super) struct Applied {
    at: Instant,
    timeout_ms: u64,
    receipt: Option<Value>,
}

impl Dispatch for Session<'_, '_, '_> {
    type Applied = Applied;
    fn dispatch(
        &mut self,
        step: &Step<'_>,
        cursor: &Cursor<'_>,
        Confirmed(mut control): Confirmed,
        action: Action<'_>,
    ) -> Result<Delivery<Applied>> {
        let node = step.node;
        let api = self.input.api;
        let target = self.target;
        let check = self.check;
        let access = self.access;
        let ready = || channel_ready(api, &target.channel_id, access);
        let input = &mut *self.input;
        let source = &mut *self.source;
        let monitor = &mut *self.monitor;
        let mut receipt = None;
        let limit = match action {
            Action::Sequence => {
                let mut seq = sequence::Sequence {
                    node,
                    graph: cursor.graph(),
                    area: step.area,
                    frames: &mut self.frames,
                };
                receipt =
                    Some(monitor.timed("input", || seq.execute(input, source, check, ready))?);
                2000
            }
            Action::Click(point) => {
                ready()?;
                check()?;
                if node.preposition {
                    if node.atomic_click && input.v2.is_none() {
                        let caps = send(api, &control, "capabilities", json!({}))?;
                        require_atomic(&caps, &target.transport)?;
                        check()?;
                    }
                    monitor.timed("move", || {
                        input.acquire(&control)?;
                        check()?;
                        input.position(&control, point, node.atomic_click)
                    })?;
                    if input.v2.is_some()
                        && let Err(error) =
                            monitor.timed("post_capture", || source.reopen_after_input())
                    {
                        return Ok(Delivery::PrepositionLost(error));
                    }
                    for _ in 0..2 {
                        check()?;
                        let hover = match monitor.timed("hover_capture", || input.frame(source)) {
                            Ok(frame) => frame,
                            Err(error) => return Ok(Delivery::PrepositionLost(error)),
                        };
                        if let Some(saved) = self.saved {
                            saved.frame(&hover.meta, source.transport_name())?;
                        }
                        self.frames += 1;
                        monitor.frame_image(self.frames, &hover.pixels)?;
                        check()?;
                        if let Some(last) = step.previous {
                            ensure!(
                                !scene::matches_node(last, &hover.pixels, step.area)?,
                                "previous screen returned; handoff"
                            );
                        }
                        ensure!(
                            monitor
                                .timed("hover_check", || scene::hit(
                                    cursor.graph(),
                                    &hover.pixels,
                                    step.area
                                ))?
                                .id
                                == node.id,
                            "target changed after move; no click"
                        );
                        control = hover.meta;
                    }
                    ready()?;
                    check()?;
                }
                if node.atomic_click {
                    receipt = Some(monitor.timed("input", || input.atomic(&control, point))?);
                } else {
                    input.fence = None;
                    monitor.timed("input", || {
                        input.acquire(&control)?;
                        check()?;
                        input.press(&control, point)
                    })?;
                }
                2000
            }
            Action::Key(key) => {
                ready()?;
                check()?;
                input.fence = None;
                monitor.timed("input", || {
                    input.acquire(&control)?;
                    check()?;
                    input.tap(&control, key)
                })?;
                2000
            }
            Action::Wait => 15000,
        };
        Ok(Delivery::Applied(Applied {
            at: Instant::now(),
            timeout_ms: node.transition_ms.unwrap_or(limit),
            receipt,
        }))
    }

    fn record(&mut self, node: &Node, applied: &Applied) -> Result<()> {
        if let Err(error) =
            self.monitor
                .action(node.skill.as_deref(), self.frames, applied.receipt.as_ref())
        {
            self.input.uncertain = true;
            return Err(error.context("action journal failed; verify action outcome"));
        }
        Ok(())
    }
    fn restart(&mut self, _: &Node) -> Result<()> {
        if self.input.v2.is_some() {
            self.monitor
                .timed("post_capture", || self.source.reopen_after_input())?;
        }
        Ok(())
    }
    fn post_check(
        &mut self,
        node: &Node,
        applied: &Applied,
        can_resume: bool,
    ) -> Result<([bool; 2], bool)> {
        let area = modules::nodes_area([node])?;
        self.source.set_area(area)?;
        self.monitor.area(area);
        let mut visible = [false; 2];
        let limit = Duration::from_millis(applied.timeout_ms);
        loop {
            for matched in &mut visible {
                (self.check)()?;
                let post = self
                    .monitor
                    .timed("post_capture", || self.input.frame(self.source))
                    .map_err(|error| {
                        anyhow::anyhow!(
                            "input released; post-action observation failed; use game_view: {error}"
                        )
                    })?;
                if let Some(saved) = self.saved {
                    saved.frame(&post.meta, self.source.transport_name())?;
                }
                self.frames += 1;
                self.monitor.frame_image(self.frames, &post.pixels)?;
                *matched = self.monitor.timed("post_check", || {
                    scene::matches_node(node, &post.pixels, area)
                })?;
            }
            let in_time = applied.at.elapsed() < limit;
            if !can_resume || visible == [false, false] || !in_time {
                return Ok((visible, in_time));
            }
        }
    }
    fn receipt(applied: Applied) -> Option<Value> {
        applied.receipt
    }
    fn transition(&mut self, applied: Applied, position: Value) {
        self.monitor
            .start_transition(applied.at, applied.timeout_ms, position);
    }
}

//! Read-only frame adapter: never grant a control lease, including for OCR with an image.
use super::observe::{self, Screens, Stream};
use crate::{
    frames::{self, Frame, Target},
    yomori::Local,
};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::Path;

struct Bound<'a> {
    root: &'a Path,
    api: &'a Local,
    target: &'a Target,
    snapshot: &'a Value,
}

impl Stream for frames::Source<'_> {
    fn next(&mut self) -> Result<Frame> {
        frames::Source::next(self)
    }
    fn transport_name(&self) -> &'static str {
        frames::Source::transport_name(self)
    }
}

impl Screens for Bound<'_> {
    fn size(&self) -> [u32; 2] {
        self.target.size
    }
    fn read(
        &self,
        area: [u32; 4],
        work: impl FnOnce(&mut dyn Stream) -> Result<Value>,
    ) -> Result<Value> {
        frames::with_source(self.api, self.target, false, area, |source| work(source))
    }
    fn image(&self, frame: Frame, transport: &str, area: [u32; 4], args: &Value) -> Result<Value> {
        crate::vision::encode_existing_frame(
            frame.pixels,
            self.target,
            transport,
            frame.meta["capturedAtMs"].clone(),
            area,
            args,
        )
    }
    fn status(&self) -> Result<Value> {
        let state = crate::local_state::snapshot(self.root, self.api.port)?;
        let t = self.target;
        let status = self.snapshot;
        let channel = status["channels"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == t.channel_id))
            .context("missing channel")?;
        Ok(
            json!({"admin":state,"channel_id":t.channel_id,"process_exe":t.process_exe,"state":channel["state"],"agent_online":channel["agentOnline"],"ready":channel["mcpReady"],"client_mode":channel["clientMode"],"queue_running":status["queue"]["isRunning"],"control_allowed":status["controlAllowed"]}),
        )
    }
}

pub(super) fn execute(
    root: &Path,
    api: &Local,
    target: &Target,
    snapshot: &Value,
    args: &Value,
) -> Result<Value> {
    observe::analyze(
        &Bound {
            root,
            api,
            target,
            snapshot,
        },
        args,
    )
}

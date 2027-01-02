//! A short-lived continuation belongs to this MCP process, not to caller-supplied JSON.
use crate::{
    event::Node,
    modules::{Cursor, Program},
    monitor, queue,
};
use crate::{frames::Target, window_identity::WindowIdentity};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(super) struct Saved {
    pub run: String,
    target: Target,
    port: u16,
    pack: String,
    digest: String,
    generation: Value,
    until: Instant,
    pub deadline: Instant,
    path: Vec<String>,
    reviewed: bool,
    recent: Vec<Value>,
}

fn slots() -> &'static Mutex<HashMap<String, Saved>> {
    static PENDING: OnceLock<Mutex<HashMap<String, Saved>>> = OnceLock::new();
    PENDING.get_or_init(Mutex::default)
}

fn bound(t: &Target) -> bool {
    t.process_exe.is_some()
        && t.window_ref.is_some()
        && t.window_identity
            .as_ref()
            .is_some_and(WindowIdentity::has_binding)
}

impl Saved {
    pub(super) fn link(&self, monitor: &mut monitor::Run) {
        monitor.resume_from(&self.run, &self.recent);
    }

    fn current(&self) -> Result<Value> {
        let latest = crate::repair::latest(&self.target.alias)?;
        self.verify_record(&latest)?;
        Ok(latest)
    }

    fn verify_record(&self, latest: &Value) -> Result<()> {
        ensure!(
            latest["id"] == self.run
                && latest["state"] == "handoff"
                && latest["route"] == "slow"
                && latest["mode"] == "event_execute"
                && latest["digest"] == self.digest
                && latest["pack"] == self.pack
                && latest["proposal"].is_null()
                && latest["proposal_unavailable"] != true,
            "activity run superseded"
        );
        Ok(())
    }

    pub(super) fn claim(&self) -> Result<std::fs::File> {
        let decision = crate::journal::live::decision_lock(&self.target.alias)?;
        self.current()?;
        let mut map = slots()
            .lock()
            .map_err(|_| anyhow::anyhow!("checkpoint store unavailable"))?;
        consume(
            &mut map,
            &json!({"target":self.target.alias,"run_id":self.run,"pack":self.pack,"digest":self.digest}),
        )?;
        Ok(decision)
    }
    pub(super) fn verify(&self, t: &Target, port: u16, program: &Program) -> Result<()> {
        ensure!(
            Instant::now() < self.until
                && port == self.port
                && bound(t)
                && self.target.alias == t.alias
                && self.target.channel_id == t.channel_id
                && self.target.process_exe == t.process_exe
                && self.target.size == t.size
                && self.target.client_origin == t.client_origin
                && self.target.adapter_luid == t.adapter_luid
                && self.target.window_identity == t.window_identity
                && self.pack == program.name
                && self.digest == program.digest,
            "expired or changed activity binding"
        );
        self.current()?;
        Ok(())
    }

    pub(super) fn frame(&self, meta: &Value, transport: &str) -> Result<()> {
        super::fresh(meta)?;
        ensure!(
            transport == "d3d11" && meta["sessionGeneration"] == self.generation,
            "activity capture generation changed"
        );
        Ok(())
    }
}

// Reconstruct the stack, every remaining budget and call count by running ONLY
// cursor transitions. No frame or action is supplied by the agent or replayed.
pub(super) fn restore<'a>(cursor: &mut Cursor<'a>, path: &[String]) -> Result<Option<&'a Node>> {
    let mut previous = None;
    for id in path {
        ensure!(cursor.accepts(id), "invalid saved branch");
        let node = cursor
            .graph()
            .nodes
            .iter()
            .find(|n| n.id == *id)
            .context("missing saved node")?;
        if node.skill.is_none() {
            ensure!(!cursor.finish()?, "completed activity cannot resume");
            previous = None;
        } else {
            ensure!(!node.next.is_empty(), "cannot replay a terminal action");
            cursor.advance(node)?;
            previous = Some(node);
        }
    }
    Ok(previous)
}

pub(super) fn restore_saved<'a>(
    cursor: &mut Cursor<'a>,
    saved: &Saved,
) -> Result<Option<&'a Node>> {
    restore(cursor, &saved.path)
}

#[derive(Default)]
pub(super) struct Progress {
    pub path: Vec<String>,
    pub observing: bool,
    pub generation: Value,
}

impl Progress {
    pub(super) fn offer(self, output: &mut Value, target: &Target, port: u16, deadline: Instant) {
        let now = Instant::now();
        if !self.observing
            || !bound(target)
            || now >= deadline
            || output["route"] != "slow"
            || output["mode"] != "live"
            || !matches!(
                output["reason"].as_str(),
                Some(
                    "unknown screen; handoff"
                        | "unexpected state; handoff"
                        | "transition timeout; handoff"
                        | "unstable screen; handoff"
                        | "previous screen returned; handoff"
                )
            )
            || !(self.generation.is_u64()
                || self.generation.as_str().is_some_and(|s| !s.is_empty()))
        {
            return;
        }
        let (Ok(run), Ok(pack), Some(digest)) = (
            queue::id(&output["run_id"]),
            queue::id(&output["pack"]),
            output["digest"].as_str(),
        ) else {
            return;
        };
        let Ok(mut map) = slots().lock() else { return };
        map.retain(|_, v| v.until > now && v.target.channel_id != target.channel_id);
        if map.len() >= 64 {
            return;
        }
        let until = deadline.min(now + Duration::from_secs(120));
        let Some(actions) = output["actions"].as_array() else {
            return;
        };
        let recent = actions[actions.len().saturating_sub(3)..].to_vec();
        let item = Saved {
            run: run.into(),
            target: target.clone(),
            port,
            pack: pack.into(),
            digest: digest.into(),
            generation: self.generation,
            until,
            deadline,
            path: self.path,
            reviewed: false,
            recent,
        };
        let hint = json!({"tool":"ai_takeover","action":"inspect","kind":"event","target":target.alias,"run_id":run,"pack":pack,"digest":digest});
        map.insert(run.into(), item);
        output["takeover"] = hint;
        output["checkpoint_ttl_ms"] = json!(until.duration_since(now).as_millis());
        output["instruction"] = json!(
            "仅在原授权内处理阻塞，核实原窗口、新画面、动作结果与输入释放。ai_takeover 检查后才可交还；不重放、不重开根图。需要改图时改用 event_repair，不复用本断点。"
        );
    }
}

fn matches(item: &Saved, a: &Value) -> bool {
    item.until > Instant::now()
        && a["run_id"] == item.run
        && a["target"] == item.target.alias
        && a["digest"] == item.digest
        && a["pack"] == item.pack
}

pub(crate) fn inspect(a: &Value) -> Result<Value> {
    let id = queue::id(&a["run_id"])?;
    let mut map = slots()
        .lock()
        .map_err(|_| anyhow::anyhow!("checkpoint store unavailable"))?;
    let item = map
        .get_mut(id)
        .filter(|item| matches(item, a))
        .context("no matching live checkpoint; do not restart")?;
    let run = item.current()?;
    let root = crate::packs::home()?;
    let channel = &item.target.channel_id;
    item.reviewed = false;
    ensure!(
        !root.join("STOP").try_exists()?
            && !crate::dispatch::patrol_path(&root, channel).try_exists()?,
        "stopped or unresolved patrol"
    );
    let _guard = super::dispatch_guard_for(&root, Some(channel))?;
    crate::dispatch::require_update_settled(&root)?;
    item.reviewed = true;
    Ok(
        json!({"run_id":item.run,"target":item.target.alias,"channel_id":channel,"process_exe":item.target.process_exe,
        "pack":item.pack,"digest":item.digest,"position":run["position"],"reason":run["reason"],
        "checkpoint_ttl_ms":item.until.saturating_duration_since(Instant::now()).as_millis(),
        "input_authorized":false,"next":"verify_outcome_release_and_live_window"}),
    )
}

fn consume(map: &mut HashMap<String, Saved>, a: &Value) -> Result<Saved> {
    let id = queue::id(&a["run_id"])?;
    ensure!(
        map.get(id)
            .is_some_and(|item| item.reviewed && matches(item, a)),
        "inspect the original live checkpoint; do not restart"
    );
    map.remove(id).context("checkpoint consumed")
}

pub(crate) fn resume(a: &Value) -> Result<Value> {
    ensure!(
        a["confirm_released"] == true
            && a["confirm_resolved"] == true
            && a["confirm_input"] == true,
        "verify outcome, release and input authority"
    );
    let saved = {
        let map = slots()
            .lock()
            .map_err(|_| anyhow::anyhow!("checkpoint store unavailable"))?;
        map.get(queue::id(&a["run_id"])?)
            .filter(|item| item.reviewed && matches(item, a))
            .context("inspect the original live checkpoint; do not restart")?
            .clone()
    };
    let request = json!({"target":saved.target.alias,"channel_id":saved.target.channel_id,"process_exe":saved.target.process_exe,
        "auto_connect":false,"pack":saved.pack,"digest":saved.digest,"confirm_input":true});
    super::run_inner("event_execute", &request, None, Some(saved))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reconstruct_nested_path_without_restarting_or_resetting_budgets() -> Result<()> {
        let child = json!({"entry":"first","budget":1,"nodes":[{"id":"first","skill":"wait","next":["done"]},{"id":"done","next":[]}]});
        let digest = crate::event::validate(&child)?.1;
        let root = json!({"entry":"sub","budget":2,"nodes":[{"id":"sub","call":{"pack":"child","digest":digest},"next":["last"]},{"id":"last","skill":"wait","next":["end"]},{"id":"end","next":[]}]});
        let program = Program::from_reader("root", |id| {
            Ok(if id == "root" {
                root.clone()
            } else {
                child.clone()
            })
        })?;
        let mut cursor = Cursor::new(&program)?;
        let previous = restore(&mut cursor, &["first".into()])?.unwrap();
        assert_eq!(previous.id, "first");
        assert!(cursor.accepts("done") && !cursor.available());
        assert!(restore(&mut cursor, &["first".into()]).is_err());
        let mut cursor = Cursor::new(&program)?;
        assert!(restore(&mut cursor, &["first".into(), "done".into()])?.is_none());
        assert!(cursor.accepts("last"));
        assert_eq!(cursor.position()["remaining"], 1);
        Ok(())
    }

    #[test]
    fn only_the_original_binding_can_consume_once() -> Result<()> {
        let target = Target {
            alias: "game".into(),
            channel_id: "lane".into(),
            process_exe: Some("game.exe".into()),
            adapter_luid: None,
            size: [64, 64],
            client_origin: [0, 0],
            transport: super::super::Transport::D3d11,
            approved: Default::default(),
            window_ref: Some("w".into()),
            window_identity: None,
        };
        let until = Instant::now() + Duration::from_secs(5);
        let mut map = HashMap::from([(
            "run".into(),
            Saved {
                run: "run".into(),
                target,
                port: 1,
                pack: "demo".into(),
                digest: "hash".into(),
                generation: json!(1),
                until,
                deadline: until,
                path: vec![],
                reviewed: false,
                recent: vec![],
            },
        )]);
        let mut args = json!({"target":"game","pack":"demo","run_id":"run","digest":"other"});
        assert!(consume(&mut map, &args).is_err());
        args["digest"] = json!("hash");
        assert!(consume(&mut map, &args).is_err());
        map.get_mut("run").unwrap().reviewed = true;
        let saved = consume(&mut map, &args)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis();
        let mut frame = json!({"capturedAtMs":now,"sessionGeneration":1});
        saved.frame(&frame, "d3d11")?;
        frame["sessionGeneration"] = json!(2);
        assert_eq!(
            saved.frame(&frame, "d3d11").unwrap_err().to_string(),
            "activity capture generation changed"
        );
        let mut record = json!({"id":"run","state":"handoff","route":"slow","mode":"event_execute","digest":"hash","pack":"demo"});
        saved.verify_record(&record)?;
        record["proposal"] = json!("pending");
        assert!(saved.verify_record(&record).is_err());
        record["proposal"] = Value::Null;
        record["proposal_unavailable"] = json!(true);
        assert!(saved.verify_record(&record).is_err());
        assert!(consume(&mut map, &args).is_err());
        Ok(())
    }
}

//! One reviewed scope per local operation. The controller owns the atomic dispatch.
use crate::{
    queue::{self, TOOL},
    repair,
    yomori::Backend,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub struct Journal {
    pub root: PathBuf,
    pub port: u16,
}
fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_reader(File::open(path)?)?)
}
fn create(path: &Path, value: &Value) -> Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(&serde_json::to_vec(value)?)?;
    file.sync_all()?;
    Ok(())
}
impl Journal {
    fn dir(&self) -> PathBuf {
        self.root.join("runs/rust-daily")
    }
    fn approved(&self, snapshot: &Value) -> Result<Value> {
        if repair::is_full_access_in(&self.root)? {
            let mut games = vec![];
            for row in snapshot["scopes"].as_array().context("missing scopes")? {
                for task in row["tasks"].as_array().context("missing tasks")? {
                    let game = queue::id(&task["task_id"])?;
                    ensure!(!games.contains(&game), "duplicate task id");
                    games.push(game);
                }
            }
            return Ok(json!(games));
        }
        let policy =
            read(&self.root.join("local/reviewed-daily.json")).context("local review required")?;
        ensure!(
            policy["port"] == self.port
                && policy["controller_id"] == snapshot["controller_id"]
                && policy["finish_policy"] == "keep",
            "different controller or policy"
        );
        let mut games = vec![];
        for row in snapshot["scopes"].as_array().context("missing scopes")? {
            let ch = queue::id(&row["scope_channel"])?;
            let allowed = policy["channels"][ch]
                .as_array()
                .context("channel not reviewed")?;
            let tasks = row["tasks"].as_array().context("missing tasks")?;
            ensure!(allowed.len() == tasks.len(), "task count changed");
            for (a, t) in allowed.iter().zip(tasks) {
                let game = queue::id(&a["alias"])?;
                ensure!(
                    !games.contains(&game)
                        && ["task_id", "task_ref", "binding_digest"]
                            .iter()
                            .all(|k| a[*k] == t[*k]),
                    "duplicate alias or changed binding"
                );
                games.push(game);
            }
        }
        Ok(json!(games))
    }
    fn idle(&self, api: &impl Backend, channels: &Value) -> Result<()> {
        ensure!(
            !self.dir().join("input.pending").try_exists()?,
            "verify previous window input release"
        );
        ensure!(
            !self
                .root
                .join("runs/daily/pending-scope.json")
                .try_exists()?
                && !self.dir().join("pending.json").try_exists()?,
            "pending operation; inspect daily_pending"
        );
        let s = api.call("yomori_status", json!({"log_lines":0}))?;
        ensure!(
            s["controlAllowed"] == true
                && s["queue"]["isRunning"] == false
                && s["queue"]["hasAbnormal"] == false,
            "queue or control unavailable"
        );
        for ch in channels.as_array().context("channels required")? {
            let list = s["channels"].as_array().context("missing channels")?;
            let mut selected = list.iter().filter(|c| c["id"] == *ch);
            let c = selected.next().context("channel missing")?;
            ensure!(
                selected.next().is_none()
                    && c["state"] == "Connected"
                    && c["agentOnline"] == true
                    && c["mcpReady"] == true,
                "channel not ready"
            );
        }
        Ok(())
    }
    pub fn plan(&self, api: &impl Backend, channels: &Value) -> Result<Value> {
        let snapshot = queue::snapshot(api, channels)?;
        let mut plan =
            json!({"snapshot":snapshot,"channels":channels,"port":self.port,"ready":false});
        let games = match self.approved(&snapshot).and_then(|g| {
            self.idle(api, channels)?;
            Ok(g)
        }) {
            Ok(g) => g,
            Err(e) => {
                plan["blocker"] = json!(e.to_string());
                return Ok(plan);
            }
        };
        let key = Uuid::new_v4().to_string();
        plan["games"] = games;
        plan["ready"] = json!(true);
        plan["plan_id"] = json!(key);
        plan["created"] = json!(now()?);
        fs::create_dir_all(self.dir())?;
        create(&self.dir().join(format!("{key}.json")), &plan)?;
        Ok(plan)
    }

    pub fn run(&self, api: &impl Backend, args: &Value) -> Result<Value> {
        let full = repair::is_full_access_in(&self.root)?;
        let confirm = |key: &str| match args.get(key) {
            Some(v) => v == &json!(true),
            None => full,
        };
        ensure!(
            confirm("confirm_scope") && confirm("confirm_finish"),
            "confirm scope and finish"
        );
        let key = Uuid::parse_str(queue::id(&args["plan_id"])?)?.to_string();
        let dir = self.dir();
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("dispatch.lock"))?;
        lock.try_lock()?;
        let plan = read(&dir.join(format!("{key}.json")))?;
        ensure!(
            plan["plan_id"] == key && plan["port"] == self.port && plan["ready"] == true,
            "wrong plan"
        );
        self.idle(api, &plan["channels"])?;
        let snap = queue::snapshot(api, &plan["channels"])?;
        ensure!(
            snap == plan["snapshot"] && self.approved(&snap)? == plan["games"],
            "plan changed"
        );
        let mut ops = vec![];
        let mut keys = vec![];
        for row in snap["scopes"].as_array().context("missing scopes")? {
            let mut op = row.clone();
            op["controller_id"] = snap["controller_id"].clone();
            op["contract"] = snap["contract"].clone();
            op["operation_id"] = json!(Uuid::new_v4().to_string());
            for task in op["tasks"].as_array_mut().context("missing tasks")? {
                task.as_object_mut().context("task")?.remove("task_ref");
            }
            keys.push(
                json!({"controller_id":op["controller_id"],"operation_id":op["operation_id"]}),
            );
            ops.push(op);
        }
        let request = if ops.len() == 1 {
            let mut op = ops.remove(0);
            op["action"] = json!("start");
            op
        } else {
            json!({"action":"group_start","operations":ops})
        };
        let pending = json!({"plan_id":key,"port":self.port,"operations":keys});
        ensure!(
            now()?
                .checked_sub(plan["created"].as_u64().context("invalid date")?)
                .is_some_and(|age| age < 180),
            "expired plan"
        );
        create(&dir.join(format!("{key}.used")), &pending)?;
        create(&dir.join("pending.json"), &pending)?;
        // Ignore the start response as evidence. Never retry; reconcile by exact operation.
        let acknowledged = api.call(TOOL, request).is_ok();
        Ok(
            json!({"rpc_returned":acknowledged,"pending":pending,"next":"daily_pending","rewards_verified":false}),
        )
    }
    pub fn pending(&self, api: &impl Backend) -> Result<Value> {
        let dir = self.dir();
        let path = dir.join("pending.json");
        if !path.try_exists()? {
            return Ok(json!({"pending":false,"rewards_verified":false}));
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .open(dir.join("dispatch.lock"))?;
        lock.try_lock()?;
        let p = read(&path)?;
        ensure!(p["port"] == self.port, "wrong endpoint");
        let key = Uuid::parse_str(queue::id(&p["plan_id"])?)?.to_string();
        ensure!(
            read(&dir.join(format!("{key}.used")))? == p,
            "journal mismatch"
        );
        let mut reports = vec![];
        for op in p["operations"].as_array().context("missing operations")? {
            let mut query = op.clone();
            let pin = dir.join(format!(
                "{}.run",
                Uuid::parse_str(queue::id(&op["operation_id"])?)?
            ));
            let pinned = pin.try_exists()?;
            if pinned {
                query["run_id"] = read(&pin)?;
            }
            let r = queue::report(api, query, false)?;
            if !pinned && !r["run_id"].is_null() {
                create(&pin, &r["run_id"])?;
            }
            reports.push(r);
        }
        let done = !reports.is_empty() && reports.iter().all(|r| r["terminal"] == true);
        let result =
            json!({"pending":!done,"plan_id":key,"reports":reports,"rewards_verified":false});
        if done {
            let out = dir.join(format!("{key}.final.json"));
            if out.try_exists()? {
                ensure!(read(&out)? == result, "conflicting terminal")
            } else {
                create(&out, &result)?;
            }
            fs::remove_file(path)?;
        }
        Ok(result)
    }
}

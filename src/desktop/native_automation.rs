//! Shared scripts/monitor state. Rendering alone never opens an agent connection.
use super::{Ui, controls, egui, mpsc, primary, surface};
use crate::{
    script_engine::{ProgramReview, Store, Task, inspect},
    scripts::providers::execute,
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Panel {
    tasks: Vec<Task>,
    loaded: bool,
    connection: Option<Connection>,
    preview: Option<Preview>,
    program: Option<ProgramDraft>,
    review: Option<Review>,
    run: Option<Run>,
    selection: Option<Vec<Task>>,
    weekday: Option<usize>,
    calendar_message: String,
    job: Option<Job>,
    message: String,
    locked: bool,
    next_check: Option<Instant>,
}

struct Connection {
    session: Value,
    approved: Vec<Value>,
    frames: bool,
}

impl Connection {
    fn permits(&self, task: &Task) -> bool {
        self.approved
            .iter()
            .any(|row| row["task_id"] == task.task_id && row["digest"] == task.digest)
    }
}

struct ProgramDraft {
    exe: PathBuf,
    args: String,
    review: Option<ProgramReview>,
}

struct Preview {
    previous: Option<String>,
    dir: PathBuf,
    task: Task,
    trusted: String,
}

enum Review {
    Start(Value, Task),
    Queue(Value, Vec<Task>),
    Disable(Task),
}

struct Run {
    name: String,
    session: Value,
    id: String,
    state: String,
    released: bool,
    queue: Option<Progress>,
}

impl Run {
    fn queued(session: Value, tasks: Vec<Task>, reply: &Value) -> Result<Self> {
        let mut run = Self {
            name: String::new(),
            session,
            id: crate::queue::batch_id(&reply["batch_id"])?.into(),
            state: String::new(),
            released: false,
            queue: Some(Progress {
                tasks,
                position: 0,
                run_id: String::new(),
            }),
        };
        ensure!(reply["position"] == 1 && reply["state"] == "running");
        run.update(reply)?;
        Ok(run)
    }
    fn update(&mut self, reply: &Value) -> Result<()> {
        if let Some(q) = &mut self.queue {
            ensure!(
                !self.released
                    && reply["session"] == self.session
                    && reply["batch_id"] == self.id
                    && reply["total"] == q.tasks.len()
            );
            let pos = reply["position"].as_u64().unwrap_or(0) as usize;
            ensure!((1..=q.tasks.len()).contains(&pos) && pos >= q.position);
            let task = &q.tasks[pos - 1];
            let run_id = crate::queue::id(&reply["run_id"])?;
            ensure!(
                reply["task_id"] == task.task_id
                    && reply["digest"] == task.digest
                    && (q.position == pos) == (run_id == q.run_id)
            );
            let state = reply["state"].as_str().unwrap_or_default();
            let released = matches!(state, "ended" | "failed" | "stopped" | "blocked");
            ensure!(
                (released || matches!(state, "running" | "stopping" | "awaiting_release"))
                    && reply["released"] == released
                    && reply["release"] == if released { "verified" } else { "held" }
            );
            q.position = pos;
            q.run_id = run_id.into();
            self.name = format!("{pos}/{} · {}", q.tasks.len(), task.name);
            self.state = state.into();
            self.released = released;
            return Ok(());
        }
        ensure!(reply["session"] == self.session && reply["run_id"] == self.id);
        let state = reply["state"].as_str().unwrap_or_default();
        ensure!(matches!(state, "running" | "stopping" | "ended" | "failed"));
        ensure!(
            reply["release"] == "held"
                || (reply["release"] == "verified" && matches!(state, "ended" | "failed"))
        );
        self.state = state.into();
        self.released = reply["release"] == "verified";
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Work {
    List,
    Connect,
    Inspect,
    InspectProgram,
    Change,
    Start,
    Track,
    Stop,
}
struct Job {
    kind: Work,
    rx: mpsc::Receiver<Result<Reply>>,
}
enum Reply {
    List(Vec<Task>),
    Connected(Connection, Vec<Task>),
    Preview(Preview),
    Program(ProgramReview),
    Started(Run),
    Status(Value),
}

impl Panel {
    fn start(
        &mut self,
        kind: Work,
        ctx: &egui::Context,
        job: impl FnOnce() -> Result<Reply> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.job = Some(Job { kind, rx });
        self.message.clear();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn choose_queue(&mut self, ctx: &egui::Context, session: Value, tasks: Vec<Task>) {
        self.selection = None;
        self.start(Work::Start, ctx, move || {
            let items: Vec<_> = tasks
                .iter()
                .map(|task| json!({"task_id":task.task_id,"digest":task.digest}))
                .collect();
            let request = json!({
                "provider":"builtin", "session":session, "action":"queue",
                "items":items, "confirm_input":true
            });
            let value = execute("script_run", &request)?;
            Ok(Reply::Started(Run::queued(session, tasks, &value)?))
        });
    }

    fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|r| !r.released)
    }
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
            || self.review.is_some()
            || self.selection.is_some()
            || self.preview.is_some()
            || self.program.is_some()
            || self.running()
            || self.locked
    }
    pub(super) fn writing(&self) -> bool {
        if self.running() && !self.locked {
            return true;
        }
        self.job.as_ref().is_some_and(|j| {
            matches!(
                j.kind,
                Work::Start | Work::Change | Work::Stop | Work::Track
            )
        })
    }

    fn failed(&mut self, kind: Work) {
        self.message = match kind {
            Work::Start | Work::Stop | Work::Track => {
                self.locked = true;
                "无法确认任务状态。请在分身中核对，不要重复启动。"
            }
            Work::Connect => {
                self.connection = None;
                "尚未连接。请在分身里确认授权。如未弹出授权窗口，可双击护肝酱，选「启用自动化」。"
            }
            Work::Inspect => "无法读取脚本包。请选择包含任务、配置和程序的完整目录。",
            Work::InspectProgram => "无法核对程序。请选择本地 x64 助手 EXE，检查文件和固定参数。",
            Work::Change => "更改未确认。请刷新清单，核对脚本版本和来源。",
            Work::List => "无法读取本机脚本，请稍后刷新。",
        }
        .into();
    }

    fn poll(&mut self) {
        let Some(job) = &self.job else { return };
        let reply = match job.rx.try_recv() {
            Ok(reply) => reply,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("任务检查中断")),
        };
        let kind = job.kind;
        self.job = None;
        match reply {
            Ok(Reply::List(tasks)) => {
                self.tasks = tasks;
                self.selection = None;
                if matches!(kind, Work::Change) {
                    self.preview = None;
                    self.program = None;
                    self.connection = None;
                    self.message = "清单已更新。新增或升级的脚本需在分身中重新授权。".into();
                }
            }
            Ok(Reply::Connected(connection, tasks)) => {
                self.tasks = tasks;
                self.selection = None;
                self.weekday = None;
                self.calendar_message.clear();
                self.connection = Some(connection);
            }
            Ok(Reply::Preview(preview)) => self.preview = Some(preview),
            Ok(Reply::Program(review)) => {
                if let Some(draft) = &mut self.program {
                    draft.review = Some(review);
                }
            }
            Ok(Reply::Started(run)) => self.run = Some(run),
            Ok(Reply::Status(value)) => {
                if !self
                    .run
                    .as_mut()
                    .is_some_and(|run| run.update(&value).is_ok())
                {
                    self.failed(kind);
                }
            }
            Err(_) => self.failed(kind),
        }
        if self.running() && !self.locked {
            self.next_check = Some(Instant::now() + Duration::from_secs(3));
        }
    }

    pub(super) fn tick(&mut self, ctx: &egui::Context, active: Option<u32>, visible: bool) {
        self.poll();
        if self.running() && !self.locked {
            if self.job.is_none() && self.next_check.is_some_and(|time| time <= Instant::now()) {
                self.status(ctx, false);
            }
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if !visible
            || self
                .connection
                .as_ref()
                .is_some_and(|c| c.session["session_id"].as_u64() != active.map(u64::from))
        {
            self.connection = None;
            self.review = None;
            self.selection = None;
            self.weekday = None;
            self.calendar_message.clear();
        }
        // The local AI can update the catalog while the scripts page is closed.
        if !visible {
            self.loaded = false;
        }
        if visible && !self.loaded && !self.busy() {
            self.load(ctx);
        }
    }

    fn load(&mut self, ctx: &egui::Context) {
        self.loaded = true;
        self.start(Work::List, ctx, || Ok(Reply::List(Store::open()?.list()?)));
    }

    fn connect(&mut self, ctx: &egui::Context, id: u32) {
        self.connection = None;
        self.start(Work::Connect, ctx, move || {
            let runtime = serde_json::to_value(crate::native_session::discover_runtime()?)?;
            let session = runtime["session"].clone();
            ensure!(session["session_id"] == id && session["backend"] == "native");
            let ops = runtime["available"]
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("无法读取授权"))?;
            let frames = ops.iter().any(|v| v == "d3d11");
            let approved = if ops.iter().any(|v| v["task_list"] == "builtin") {
                let list = execute(
                    "script_tasks",
                    &json!({"provider":"builtin","session":session,"action":"list"}),
                )?;
                ensure!(list["session"] == session);
                serde_json::from_value(list["tasks"].clone())?
            } else {
                Vec::new()
            };
            Ok(Reply::Connected(
                Connection {
                    session,
                    approved,
                    frames,
                },
                Store::open()?.list()?,
            ))
        });
    }

    fn status(&mut self, ctx: &egui::Context, stop: bool) {
        let Some(run) = self.run.as_ref().filter(|r| !r.released && !self.locked) else {
            return;
        };
        let mut args = if run.queue.is_some() {
            json!({"provider":"builtin","session":run.session,"batch_id":run.id,"action":if stop {"queue_stop"} else {"queue_status"}})
        } else {
            json!({"provider":"builtin","session":run.session,"run_id":run.id,"action":if stop {"stop"} else {"track"}})
        };
        if stop {
            args["confirm_input"] = json!(true);
        }
        self.start(
            if stop { Work::Stop } else { Work::Track },
            ctx,
            move || execute("script_run", &args).map(Reply::Status),
        );
    }

    fn confirm(&mut self, ctx: &egui::Context, full: bool) {
        if self.job.is_some() || self.running() || self.locked {
            return;
        }
        match self.review.take() {
            Some(Review::Queue(session, tasks))
                if full
                    && (1..=16).contains(&tasks.len())
                    && self.connection.as_ref().is_some_and(|c| {
                        c.session == session
                            && tasks.iter().all(|t| c.permits(t) && self.tasks.contains(t))
                    }) =>
            {
                self.choose_queue(ctx, session, tasks)
            }
            Some(Review::Start(session, task))
                if full
                    && self
                        .connection
                        .as_ref()
                        .is_some_and(|c| c.session == session && c.permits(&task)) =>
            {
                self.start(Work::Start, ctx, move || {
                    let value = execute("script_run", &json!({"provider":"builtin","action":"start","session":session,"task_id":task.task_id,"digest":task.digest,"confirm_input":true}))?;
                    let mut run = Run {name:task.name, session, id:crate::queue::id(&value["run_id"])?.into(), state:String::new(), released:false,queue:None};
                    run.update(&value)?;
                    Ok(Reply::Started(run))
                });
            }
            Some(Review::Disable(task)) => self.start(Work::Change, ctx, move || {
                let store = Store::open()?;
                store.disable(&task.task_id, &task.digest)?;
                Ok(Reply::List(store.list()?))
            }),
            _ => self.message = "授权已变化，请重新连接分身。".into(),
        }
    }

    fn install(&mut self, ctx: &egui::Context) {
        let Some(preview) = &self.preview else { return };
        let expected = preview.trusted.trim().to_ascii_lowercase();
        if expected != preview.task.digest {
            self.message = "校验码不匹配，未安装。请向发布者核对。".into();
            return;
        }
        let dir = preview.dir.clone();
        let previous = preview.previous.clone();
        self.start(Work::Change, ctx, move || {
            let store = Store::open()?;
            store.install(&dir, &expected, previous.as_deref())?;
            Ok(Reply::List(store.list()?))
        });
    }
}

mod program;
#[cfg(test)]
mod tests;
mod view;

#[cfg(test)]
impl Panel {
    pub(super) fn example(&mut self) {
        let task = Task {
            task_id: "local-demo".into(),
            name: "每日任务".into(),
            version: 1,
            digest: "a".repeat(64),
            program_sha256: String::new(),
            config_sha256: String::new(),
        };
        self.connection = Some(Connection {
            session: json!({"session_id":3}),
            approved: vec![json!({"task_id":task.task_id,"digest":task.digest})],
            frames: true,
        });
        self.tasks = vec![task];
    }
}

struct Progress {
    tasks: Vec<Task>,
    position: usize,
    run_id: String,
}

impl Progress {
    // The receipt identifies the last task that started, even when the next start was blocked.
    fn rows(&self, state: &str) -> impl Iterator<Item = (&Task, &'static str)> {
        use std::cmp::Ordering::{Equal, Greater, Less};
        self.tasks.iter().enumerate().map(move |(index, task)| {
            let position = index + 1;
            let status = match (position.cmp(&self.position), state) {
                (Less, _) | (Equal, "ended" | "blocked") => "已释放",
                (Equal, "running") => "运行中",
                (Equal, "awaiting_release") => "待确认释放",
                (Equal, "stopping") => "正在停止",
                (Equal, "stopped") => "已停止",
                (Equal, "failed") => "运行失败",
                (Equal, _) => "待核对",
                (Greater, "running" | "awaiting_release") => "排队中",
                (Greater, "blocked") if position == self.position + 1 => "未能启动",
                (Greater, _) => "未启动",
            };
            (task, status)
        })
    }
}

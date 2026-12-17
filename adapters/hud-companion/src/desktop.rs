//! One background worker for the installed pet. The menu never waits for Python or network I/O.
use crate::state::{AgentStatus, SharedState, UiNotifier};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Default, Deserialize)]
pub struct Settings {
    pub channels: BTreeMap<String, String>,
    pub current: BTreeMap<String, String>,
}

pub enum Action {
    Refresh,
    Bind(&'static str, String),
    Copy,
    Guide,
    Daily,
    Folder,
    Download,
}

struct Desktop {
    tx: mpsc::SyncSender<Action>,
    view: Mutex<(String, Settings)>,
    daily_pending: AtomicBool,
}
static DESKTOP: OnceLock<Desktop> = OnceLock::new();

impl Desktop {
    fn request(&self, action: Action) {
        let daily = matches!(action, Action::Daily);
        // Keep the guard while the worker is busy, including the time spent
        // waiting for a human to review a plan or acknowledge an unknown result.
        if daily && self.daily_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        if self.tx.try_send(action).is_err() && daily {
            self.daily_pending.store(false, Ordering::Release);
        }
    }
}

pub fn status() -> Option<String> {
    Some(DESKTOP.get()?.view.lock().ok()?.0.clone())
}

pub fn snapshot() -> Option<(String, Settings)> {
    Some(DESKTOP.get()?.view.lock().ok()?.clone())
}

pub fn request(action: Action) {
    if let Some(app) = DESKTOP.get() {
        app.request(action);
    }
}

fn query(root: &Path, action: &Action, first: bool) -> Result<Option<Settings>, ()> {
    let mode = match action {
        Action::Refresh if first => "startup",
        Action::Refresh => "refresh",
        Action::Bind(..) => "save",
        Action::Copy => "copy",
        Action::Guide => "guide",
        Action::Daily => "daily",
        Action::Folder => "folder",
        Action::Download => "download",
    };
    let mut child = Command::new(root.join("runtime/python.exe"))
        .current_dir(root)
        .creation_flags(0x08000000)
        .args(["-B", "-X", "utf8", "configure.py", mode])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| ())?;
    if let Action::Bind(game, id) = action {
        let body = serde_json::to_vec(&BTreeMap::from([(*game, id)])).map_err(|_| ())?;
        child
            .stdin
            .take()
            .ok_or(())?
            .write_all(&body)
            .map_err(|_| ())?;
    }
    let output = child.wait_with_output().map_err(|_| ())?;
    if !output.status.success() {
        return Err(());
    }
    if matches!(action, Action::Refresh | Action::Bind(..)) {
        return serde_json::from_slice(&output.stdout)
            .map(Some)
            .map_err(|_| ());
    }
    Ok(None)
}

pub fn start(state: SharedState, notify: UiNotifier) {
    let Some(root) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_owned))
    else {
        return;
    };
    if !root.join("runtime/python.exe").is_file() || !root.join("configure.py").is_file() {
        return;
    }
    let (tx, rx) = mpsc::sync_channel(8);
    let view = Mutex::new(("正在检测 Yomori…".into(), Settings::default()));
    let desktop = Desktop {
        tx,
        view,
        daily_pending: AtomicBool::new(false),
    };
    if DESKTOP.set(desktop).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let app = DESKTOP.get().unwrap();
        let mut first = true;
        let mut action = Action::Refresh;
        let mut announce = true;
        loop {
            let response = query(&root, &action, first);
            if matches!(action, Action::Daily) {
                app.daily_pending.store(false, Ordering::Release);
            }
            let ok = response.is_ok();
            let message = match response {
                Ok(Some(settings)) => {
                    let text = format!("Yomori 已连接 · {} 个通道", settings.channels.len());
                    *app.view.lock().unwrap() = (text.clone(), settings);
                    if matches!(action, Action::Bind(..)) {
                        "已保存游戏通道".into()
                    } else if first {
                        format!("{text}，右键可设置游戏通道")
                    } else {
                        text
                    }
                }
                Err(()) if matches!(action, Action::Refresh) => {
                    let text = if crate::telemetry::yomori_running() {
                        "Yomori 已运行，请检查 MCP 开关和地址"
                    } else {
                        "未连接 Yomori，请检查主控和 MCP"
                    };
                    *app.view.lock().unwrap() = (text.into(), Settings::default());
                    text.into()
                }
                Err(()) if matches!(action, Action::Bind(..)) => {
                    "保存状态未确认，请刷新通道核对".into()
                }
                Err(()) if matches!(action, Action::Daily) => {
                    "每日状态未确认，请核对原计划和队列，不要重复启动".into()
                }
                Err(()) => "操作失败，请稍后重试".into(),
                Ok(None) if matches!(action, Action::Copy) => "已复制 MCP 配置".into(),
                Ok(None) if matches!(action, Action::Guide) => {
                    "已复制，请粘贴到本机 AI 对话".into()
                }
                Ok(None) => String::new(),
            };
            if announce && !message.is_empty() {
                if let Ok(mut hud) = state.lock() {
                    hud.speak(
                        None,
                        &message,
                        if ok {
                            AgentStatus::Done
                        } else {
                            AgentStatus::Waiting
                        },
                        Some(5500),
                    );
                }
            }
            if announce || matches!(action, Action::Refresh) {
                notify();
            }
            first = false;
            match rx.recv_timeout(Duration::from_secs(45)) {
                Ok(next) => {
                    action = next;
                    announce = true;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    action = Action::Refresh;
                    announce = false;
                }
                Err(_) => return,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_is_single_flight_and_a_full_queue_does_not_lock_out_the_next_click() {
        let (tx, rx) = mpsc::sync_channel(1);
        let app = Desktop {
            tx,
            view: Mutex::default(),
            daily_pending: AtomicBool::new(false),
        };
        app.request(Action::Refresh);
        app.request(Action::Daily);
        assert!(matches!(rx.try_recv(), Ok(Action::Refresh)));
        app.request(Action::Daily);
        assert!(matches!(rx.try_recv(), Ok(Action::Daily)));
        app.request(Action::Daily);
        assert!(rx.try_recv().is_err());
        app.request(Action::Refresh);
        assert!(matches!(rx.try_recv(), Ok(Action::Refresh)));
    }
}

use super::{Review, check_owner};
use crate::{
    backend::{Operation, SessionKey},
    frames::native::AgentFrames,
    native_session,
    script_engine::{Store, Task},
    scripts::providers::AgentScripts,
    session_agent::{Call, Failure, Handler, Release, Reply, Request, RunState},
    window::native::Controls,
};
use anyhow::{Result, ensure};
use windows::core::{HSTRING, w};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn approve() -> Result<Vec<Task>> {
    let mut approved = Vec::new();
    for card in Store::open()?.list()? {
        let text = HSTRING::from(format!(
            "仅在本次分身授权期间允许运行此任务吗？\n\n任务：{}（版本 {}）\n完整摘要：{}\n\n只批准已核对来源、程序和配置的任务。任务可操作游戏，并非沙箱。选择“否”跳过，“取消”放弃本次授权。",
            card.task_id, card.version, card.digest
        ));
        match unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                w!("护肝酱 · 核准本地任务").0,
                MB_ICONWARNING | MB_YESNOCANCEL | MB_DEFBUTTON2,
            )
        } {
            IDYES => approved.push(card),
            IDNO => (),
            _ => anyhow::bail!("已取消任务核准"),
        }
    }
    Ok(approved)
}

fn ask_release(pin: &SessionKey, run: &str) -> Result<Review> {
    // This independent dialog never blocks the pipe or the revoke window.
    // It is created only after the owned Job is empty. Losing the dialog does
    // not acknowledge anything. A later Track checks the live ticket again.
    let (tx, rx) = std::sync::mpsc::channel();
    let text = format!(
        "运行 {run} 的进程树已退出。\n\n请检查本分身：任务已停止操作、按键和鼠标均已释放，且没有其他输入方。全部确认后才能选择“是”，并再次查询此运行以核销。\n\n如有疑问，选“否”保留未决。此操作不代表游戏任务成功。"
    );
    std::thread::Builder::new()
        .name("native-release-review".into())
        .spawn(move || {
            let answer = unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    HSTRING::from(text).as_ptr(),
                    w!("护肝酱 · 分身输入释放核对").0,
                    MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
                )
            };
            let _ = tx.send(answer == IDYES);
        })?;
    Ok(Review::new(pin, run, rx))
}

pub(crate) fn offer() -> Result<()> {
    let mut controls = Controls::with_buttons();
    let input_available = controls.probe().contains(&Operation::InvokeButton);
    native_session::offer_automation(input_available, move |consent, grant| {
        if consent.messages {
            controls.enable_messages(crate::window_delivery::prepare);
        }
        let approved = if consent.scripts {
            approve()?
        } else {
            Vec::new()
        };
        ensure!(
            consent.frames || !approved.is_empty(),
            "没有核准可运行的任务"
        );
        Ok(Worker {
            frames: AgentFrames::new(consent, grant.clone()),
            controls,
            scripts: AgentScripts::new(consent, grant, approved),
            review: None,
            fenced: false,
        })
    })
}

struct Worker {
    frames: AgentFrames,
    controls: Controls,
    scripts: AgentScripts,
    review: Option<Review>,
    fenced: bool,
}

impl Worker {
    fn review_exit(&mut self, call: &Call<'_>, run: &str) -> Result<bool> {
        ensure!(!self.fenced && !self.controls.busy() && self.scripts.busy());
        call.recheck()?;
        let Some(review) = &mut self.review else {
            self.review = Some(ask_release(call.session, run)?);
            return Ok(false);
        };
        if !review.ready(call.session, run)? {
            return Ok(false);
        }
        let controls = &mut self.controls;
        self.scripts.settle(call.session, run, || {
            ensure!(!controls.busy(), "输入仍被占用");
            call.recheck()
        })?;
        self.review = None;
        Ok(true)
    }
}

impl Handler for Worker {
    fn probe(&mut self, pin: &SessionKey) -> Vec<Operation> {
        let mut ops = self.scripts.probe(pin);
        if !self.fenced && self.frames.probe(pin) {
            ops.push(Operation::D3d11);
            ops.extend(self.controls.probe());
        }
        if ops
            .iter()
            .any(|op| matches!(op, Operation::Run(_) | Operation::WindowInput))
            && (self.fenced || self.scripts.busy() || Store::pending(pin).unwrap_or(true))
        {
            ops.retain(|op| {
                !matches!(
                    op,
                    Operation::InvokeButton
                        | Operation::WindowMessages
                        | Operation::Run(_)
                        | Operation::WindowInput
                        | Operation::MoveRelative
                )
            });
        }
        ops
    }

    fn handle(&mut self, call: &Call<'_>, request: Request) -> Result<Reply, Failure> {
        let scripts_busy = self.scripts.busy();
        check_owner(&request, scripts_busy, self.controls.busy())?;
        call.recheck().map_err(|_| Failure::Stale)?;
        match request {
            Request::Discover | Request::TargetList => Err(Failure::Invalid),
            Request::Frame { .. } => self.frames.handle(call, &request),
            Request::ControlFrame { .. } | Request::Input { .. } => {
                if Store::pending(call.session).unwrap_or(true) {
                    return Err(Failure::Locked);
                }
                self.controls.handle(call, &request, &mut self.frames, || {
                    let root = crate::local_paths::home().map_err(|_| Failure::Unavailable)?;
                    if !crate::local_paths::access::is_full_access_in(&root).unwrap_or(false) {
                        return Err(Failure::Denied);
                    }
                    if Store::pending(call.session).unwrap_or(true) {
                        return Err(Failure::Busy);
                    }
                    crate::dispatch::require_daily_settled(&root).map_err(|_| Failure::Busy)?;
                    crate::dispatch::require_update_settled(&root).map_err(|_| Failure::Busy)?;
                    call.recheck().map_err(|_| Failure::Stale)
                })
            }
            Request::Track { .. } => {
                let mut reply = self.scripts.handle(call, request)?;
                if let Reply::Run {
                    run_id,
                    state: RunState::Ended | RunState::Failed,
                    release,
                } = &mut reply
                    && matches!(release, Release::Held)
                    && !self.fenced
                    && self
                        .review_exit(call, run_id)
                        .map_err(|_| Failure::Unknown)?
                {
                    *release = Release::Verified;
                }
                Ok(reply)
            }
            Request::TaskList | Request::Run { .. } | Request::Stop { .. } => {
                self.scripts.handle(call, request)
            }
        }
    }

    fn shutdown(&mut self, pin: &SessionKey) -> Result<()> {
        self.fenced = true;
        self.review = None;
        // Attempt all three cleanups even if an earlier one fails.
        let scripts = self.scripts.shutdown(pin);
        let controls = self.controls.shutdown();
        let frames = self.frames.shutdown();
        scripts.and(controls).and(frames)
    }
}

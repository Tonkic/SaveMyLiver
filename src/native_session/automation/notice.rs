//! Keep the revoke button responsive even during a bounded pipe transfer.
use super::{AutomationGrant, Consent, Right};
use anyhow::{Context, Result, ensure};
use std::{
    ptr::{null, null_mut},
    sync::mpsc::{self, RecvTimeoutError},
    time::Duration,
};
use windows::{
    Win32::System::LibraryLoader::GetModuleHandleW,
    core::{HSTRING, w},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::WindowsAndMessaging::*,
};

pub(super) fn confirm(right: Right) -> Result<bool> {
    let question = match right {
        Right::Scripts => {
            "允许主桌面的护肝酱查看、运行和停止本分身已审阅的脚本吗？脚本可操作游戏。"
        }
        Right::Frames => "允许主桌面的护肝酱查看本分身的窗口信息和画面吗？画面可能包含隐私。",
        Right::Messages => {
            "允许 AI 在本分身当前窗口内点击和按键吗？这可能提交操作或消耗资源。只允许标准按钮时请选择“否”。"
        }
        Right::Input => {
            "允许 AI 操作本分身当前窗口里的标准按钮吗？按钮可能提交更改或消耗资源。只查看画面请选择“否”。"
        }
    };
    let text = HSTRING::from(format!(
        "{question}\n\n本次最多 30 分钟，关闭授权窗口即可撤销。取消将放弃全部选择。"
    ));
    match unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            w!("护肝酱 · 分身自动化授权").0,
            MB_ICONWARNING | MB_YESNOCANCEL | MB_DEFBUTTON2,
        )
    } {
        IDYES => Ok(true),
        IDNO => Ok(false),
        IDCANCEL => anyhow::bail!("已取消分身自动化授权"),
        _ => anyhow::bail!("无法确认分身自动化授权"),
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND | WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

struct Notice(HWND);
impl Drop for Notice {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

impl Notice {
    fn open(consent: Consent) -> Result<Self> {
        let rights = [
            (consent.scripts, "脚本"),
            (consent.frames, "画面"),
            (consent.input, "按钮操作"),
            (consent.messages, "点击与按键"),
        ]
        .into_iter()
        .filter_map(|(on, label)| on.then_some(label))
        .collect::<Vec<_>>()
        .join("、");
        let label = HSTRING::from(format!("撤销授权（{rights}）"));
        // Dedicated process and UI thread. Neither window handle leaves this thread.
        unsafe {
            let instance = GetModuleHandleW(None)?.0;
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: w!("SaveMyLiver.NativeAutomationConsent").0,
                ..Default::default()
            };
            ensure!(RegisterClassW(&class) != 0, "无法注册分身授权窗口");
            let hwnd = CreateWindowExW(
                0,
                class.lpszClassName,
                w!("护肝酱 · 分身自动化（30 分钟）").0,
                WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                360,
                130,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            ensure!(!hwnd.is_null(), "无法创建分身授权窗口");
            let notice = Notice(hwnd);
            let mut area = RECT::default();
            ensure!(
                GetClientRect(hwnd, &mut area) != 0 && area.bottom >= 32,
                "无法显示撤销按钮"
            );
            let button = CreateWindowExW(
                0,
                w!("BUTTON").0,
                label.as_ptr(),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                area.right,
                area.bottom,
                hwnd,
                std::ptr::without_provenance_mut(1),
                instance,
                null(),
            );
            ensure!(!button.is_null(), "无法创建撤销按钮");
            ShowWindow(hwnd, SW_SHOWNORMAL);
            ensure!(IsWindowVisible(button) != 0, "无法显示撤销按钮");
            Ok(notice)
        }
    }

    fn visible(&self) -> bool {
        let mut msg = MSG::default();
        unsafe {
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_QUIT {
                    return false;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            IsWindowVisible(self.0) != 0 && IsWindowVisible(GetDlgItem(self.0, 1)) != 0
        }
    }
}

pub(super) fn while_visible(
    consent: Consent,
    grant: &AutomationGrant,
    serve: impl FnOnce() -> Result<()>,
) -> Result<()> {
    std::thread::scope(|scope| {
        // Losing either endpoint stops the other side, including on errors or panic.
        let _service = grant.revoke_on_drop();
        let (ready, status) = mpsc::sync_channel(1);
        let (_guard, done) = mpsc::channel::<()>();
        scope.spawn(move || {
            let _ui = grant.revoke_on_drop();
            let Ok(window) = Notice::open(consent) else {
                return;
            };
            if ready.send(()).is_err() {
                return;
            }
            while window.visible() && grant.live().is_ok() {
                if !matches!(
                    done.recv_timeout(Duration::from_millis(100)),
                    Err(RecvTimeoutError::Timeout)
                ) {
                    break;
                }
            }
        });
        status.recv().context("无法显示分身授权窗口，未启动代理")?;
        serve()
    })
}

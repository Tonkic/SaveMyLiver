//! Win32 window-message transport. No desktop stream, activation, input hooks,
//! or knowledge of MCP, capture, scripts and authorization policy.
use crate::input_control::{Binding, Pair, Stroke};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use windows::Win32::Foundation::HWND as WindowHandle;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetWindowDpiAwarenessContext,
    SetThreadDpiAwarenessContext,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND, POINT, RECT, WAIT_TIMEOUT},
    System::{
        RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId},
        Threading::*,
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetKeyboardLayout, IsWindowEnabled, MAPVK_VK_TO_VSC_EX, MapVirtualKeyExW,
        },
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Message(u32, usize, isize);

fn encode(stroke: Stroke, thread: u32) -> Option<[Message; 2]> {
    match stroke {
        Stroke::Left { x, y } if x >= 0 && y >= 0 => {
            let coords = isize::from(x) | (isize::from(y) << 16);
            Some([
                Message(WM_LBUTTONDOWN, 1, coords),
                Message(WM_LBUTTONUP, 0, coords),
            ])
        }
        Stroke::Left { .. } => None,
        Stroke::Key { vk, .. } => {
            let layout = unsafe { GetKeyboardLayout(thread) };
            if layout.is_null() {
                return None;
            }
            let scan = unsafe { MapVirtualKeyExW(u32::from(vk), MAPVK_VK_TO_VSC_EX, layout) };
            key_messages(vk, scan)
        }
    }
}

fn key_messages(vk: u8, scan: u32) -> Option<[Message; 2]> {
    if scan & 0xff == 0 || !matches!(scan >> 8, 0 | 0xe0) {
        return None;
    }
    let bits = 1 | ((scan & 0xff) << 16) | (u32::from(scan >> 8 == 0xe0) << 24);
    Some([
        Message(WM_KEYDOWN, vk.into(), bits as isize),
        Message(WM_KEYUP, vk.into(), (bits | 0xc0000000) as isize),
    ])
}

fn local_child(pid: u32) -> bool {
    let mut local = 0;
    let mut target = 0;
    unsafe {
        let console = WTSGetActiveConsoleSessionId();
        ProcessIdToSessionId(std::process::id(), &mut local) != 0
            && ProcessIdToSessionId(pid, &mut target) != 0
            && local == target
            && (1..u32::MAX).contains(&local)
            && (1..u32::MAX).contains(&console)
            && console != local
    }
}

pub(crate) fn prepare(target: Binding, stroke: Stroke) -> Option<Box<dyn Pair>> {
    if target.pid == std::process::id() || target.thread == 0 || !local_child(target.pid) {
        return None;
    }
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            target.pid,
        )
    };
    if raw.is_null() {
        return None;
    }
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    if unsafe { GetProcessTimes(raw, &mut start, &mut end, &mut kernel, &mut user) } == 0
        || (u64::from(start.dwHighDateTime) << 32 | u64::from(start.dwLowDateTime))
            != target.created
    {
        return None;
    }
    let messages = encode(stroke, target.thread)?;
    Some(Box::new(Bound {
        target,
        process,
        stroke,
        messages,
    }))
}

struct Bound {
    target: Binding,
    process: OwnedHandle,
    stroke: Stroke,
    messages: [Message; 2],
}
impl Bound {
    fn hwnd(&self) -> HWND {
        self.target.hwnd as usize as HWND
    }
    fn identity(&self) -> bool {
        let hwnd = self.hwnd();
        let mut pid = 0;
        unsafe {
            !self
                .target
                .closed
                .load(std::sync::atomic::Ordering::Acquire)
                && local_child(self.target.pid)
                && WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_TIMEOUT
                && GetWindowThreadProcessId(hwnd, &mut pid) == self.target.thread
                && pid == self.target.pid
                && GetAncestor(hwnd, GA_ROOT) == hwnd
                && GetClassLongPtrW(hwnd, GCW_ATOM) == usize::from(self.target.class)
        }
    }
    fn idle(&self) -> bool {
        let mut gui = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            self.identity()
                && GetGUIThreadInfo(self.target.thread, &mut gui) != 0
                && gui.hwndCapture.is_null()
                && gui.hwndMenuOwner.is_null()
                && gui.hwndMoveSize.is_null()
                && gui.flags
                    & (GUI_INMENUMODE | GUI_INMOVESIZE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE)
                    == 0
                && gui.hwndActive == self.hwnd()
                && gui.hwndFocus == self.hwnd()
                && GetForegroundWindow() == self.hwnd()
        }
    }
    fn hit(&self) -> bool {
        let hwnd = self.hwnd();
        let mut info = WINDOWINFO {
            cbSize: size_of::<WINDOWINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if !self.idle()
                || IsIconic(hwnd) != 0
                || IsWindowVisible(hwnd) == 0
                || IsWindowEnabled(hwnd) == 0
                || IsHungAppWindow(hwnd) != 0
            {
                return false;
            }
            let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            if old.0.is_null() {
                return false;
            }
            let ok = GetWindowInfo(hwnd, &mut info) != 0;
            if SetThreadDpiAwarenessContext(old).0.is_null() || !ok {
                return false;
            }
        }
        let r = info.rcClient;
        if r.right.checked_sub(r.left) != Some(self.target.size[0] as i32)
            || r.bottom.checked_sub(r.top) != Some(self.target.size[1] as i32)
        {
            return false;
        }
        if let Stroke::Left { x, y } = self.stroke {
            if !matching_client(hwnd, info.dwExStyle, self.target.size) {
                return false;
            }
            let Some(x) = r.left.checked_add(i32::from(x)) else {
                return false;
            };
            let Some(y) = r.top.checked_add(i32::from(y)) else {
                return false;
            };
            if x >= r.right
                || y >= r.bottom
                || unsafe { WindowFromPhysicalPoint(POINT { x, y }) } != hwnd
            {
                return false;
            }
        }
        true
    }
    fn send(&self, msg: Message) -> bool {
        self.identity() && transmit(self.hwnd(), msg) && self.identity()
    }
}

// The click is expressed in physical pixels. A mirrored or DPI-virtualized
// client can interpret the very same LPARAM as a different location.
fn matching_client(hwnd: HWND, style: u32, [width, height]: [u32; 2]) -> bool {
    if style & WS_EX_LAYOUTRTL != 0 {
        return false;
    }
    let mut rect = RECT::default();
    unsafe {
        let context = GetWindowDpiAwarenessContext(WindowHandle(hwnd));
        if context.0.is_null() {
            return false;
        }
        let old = SetThreadDpiAwarenessContext(context);
        if old.0.is_null() {
            return false;
        }
        let ok = GetClientRect(hwnd, &mut rect) != 0;
        !SetThreadDpiAwarenessContext(old).0.is_null()
            && ok
            && rect.left == 0
            && rect.top == 0
            && rect.right == width as i32
            && rect.bottom == height as i32
    }
}

// The callback runs on the sending thread. Never hand Windows a pointer into
// this stack: an answer can arrive after a timeout while cleaning up a press.
#[derive(Clone, Copy)]
struct Pending {
    id: usize,
    hwnd: HWND,
    msg: u32,
    result: Option<isize>,
}
thread_local! {
    static LAST_ID: Cell<usize> = const { Cell::new(0) };
    static WAITING: Cell<Option<Pending>> = const { Cell::new(None) };
}
unsafe extern "system" fn answered(hwnd: HWND, msg: u32, id: usize, result: isize) {
    if let Some(mut pending) = WAITING.get()
        && pending.id == id
        && pending.hwnd == hwnd
        && pending.msg == msg
        && pending.result.is_none()
    {
        pending.result = Some(result);
        WAITING.set(Some(pending));
    }
}

fn transmit(hwnd: HWND, Message(msg, w, l): Message) -> bool {
    if WAITING.get().is_some() {
        return false;
    }
    let Some(id) = LAST_ID.get().checked_add(1) else {
        return false;
    };
    LAST_ID.set(id);
    WAITING.set(Some(Pending {
        id,
        hwnd,
        msg,
        result: None,
    }));
    let until = Instant::now() + Duration::from_millis(200);
    // Use the callback path rather than a synchronous send whose caller can
    // be unblocked early by ReplyMessage. Do not dispatch queued user input.
    let sent = unsafe { SendMessageCallbackW(hwnd, msg, w, l, Some(answered), id) } != 0;
    let mut ignored = MSG::default();
    while sent && Instant::now() < until {
        unsafe {
            PeekMessageW(
                &mut ignored,
                std::ptr::null_mut(),
                0,
                0,
                PM_NOREMOVE | PM_QS_SENDMESSAGE,
            );
        }
        if WAITING.get().is_some_and(|p| p.result.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let result = WAITING.take().and_then(|p| p.result);
    sent && result == Some(0) && Instant::now() < until
}

impl Pair for Bound {
    fn ready(&mut self) -> bool {
        self.hit() && self.send(Message(WM_NULL, 0, 0))
    }
    fn press(&mut self) -> Option<bool> {
        if !self.hit() || !self.identity() {
            return None;
        }
        Some(transmit(self.hwnd(), self.messages[0]) && self.identity())
    }
    fn release(&mut self) -> bool {
        // Cleanup is bound to the original process, class, thread and HWND;
        // never send a release to a newly focused window.
        self.send(self.messages[1])
    }
    fn settled(&mut self) -> bool {
        // Require a separate same-thread round trip and no outstanding capture.
        // This proves transport completion only, not internal game state.
        self.send(Message(WM_NULL, 0, 0)) && self.idle()
    }
}

#[cfg(test)]
mod tests;

//! Only the agent's current window station. No title reads or window messages.
use super::{Layout, Window, before, station, unique, valid_name, with_close};
use anyhow::{Result, ensure};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
    time::Instant,
};
use windows::Win32::{Foundation::HWND as Handle, Graphics::Dwm::*, UI::HiDpi::*};
use windows_sys::Win32::{
    Foundation::{FILETIME, HWND, LPARAM, RECT, WAIT_TIMEOUT},
    System::{RemoteDesktop::*, Threading::*},
    UI::WindowsAndMessaging::*,
};

fn session(pid: u32) -> Result<u32> {
    let mut id = 0;
    ensure!(
        unsafe { ProcessIdToSessionId(pid, &mut id) } != 0,
        "unknown process session"
    );
    Ok(id)
}

fn query(id: u32, kind: WTS_INFO_CLASS) -> Result<Vec<u16>> {
    let mut buf = null_mut();
    let mut len = 0;
    // WTS returns allocated UTF-16 or a 32-bit connection state.
    unsafe {
        ensure!(
            WTSQuerySessionInformationW(null_mut(), id, kind, &mut buf, &mut len) != 0
                && !buf.is_null(),
            "WTS query failed"
        );
        let data = if (2..=1024).contains(&len) && len.is_multiple_of(2) {
            std::slice::from_raw_parts(buf, len as usize / 2).to_vec()
        } else {
            Vec::new()
        };
        WTSFreeMemory(buf.cast());
        Ok(data)
    }
}

pub(super) fn active(id: u32, console: u32) -> Result<String> {
    ensure!(
        session(std::process::id())? == id
            && id != console
            && unsafe { WTSGetActiveConsoleSessionId() } == console,
        "not the pinned child"
    );
    let name = query(id, WTSWinStationName)?;
    let name = String::from_utf16(name.strip_suffix(&[0]).unwrap_or(&name))?;
    ensure!(
        station(&name) && query(id, WTSConnectState)? == [0, 0],
        "inactive child station"
    );
    Ok(name)
}

pub(super) struct Candidate {
    pub window: Window,
    pub layout: Layout,
    process: OwnedHandle,
}

impl Candidate {
    pub(super) fn live(&self) -> Result<()> {
        ensure!(
            unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } == WAIT_TIMEOUT,
            "capture process exited"
        );
        Ok(())
    }
}

// EnumWindows invokes synchronously. Collect handles only: no Rust errors or
// user callbacks may unwind through the Win32 callback boundary.
unsafe extern "system" fn collect(hwnd: HWND, context: LPARAM) -> i32 {
    unsafe {
        if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
            let list = &mut *(context as *mut Vec<HWND>);
            if list.len() == list.capacity() {
                return 0;
            }
            list.push(hwnd);
        }
    }
    1
}

fn owner(hwnd: HWND) -> Result<(u32, u32)> {
    let mut pid = 0;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    ensure!(pid != 0 && tid != 0, "lost window owner");
    Ok((pid, tid))
}

fn image_matches(process: &OwnedHandle, name: &str) -> Result<bool> {
    let mut buf = vec![0; 32768];
    let mut len = buf.len() as u32;
    ensure!(
        unsafe {
            QueryFullProcessImageNameW(process.as_raw_handle(), 0, buf.as_mut_ptr(), &mut len)
        } != 0
            && (1..buf.len()).contains(&(len as usize)),
        "unknown window process"
    );
    let leaf = buf[..len as usize]
        .rsplit(|c| *c == b'\\' as u16)
        .next()
        .unwrap_or_default();
    Ok(String::from_utf16(leaf)?.eq_ignore_ascii_case(name))
}

fn created(process: &OwnedHandle) -> Result<u64> {
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    ensure!(
        unsafe {
            GetProcessTimes(
                process.as_raw_handle(),
                &mut start,
                &mut end,
                &mut kernel,
                &mut user,
            )
        } != 0,
        "unknown process lifetime"
    );
    let time = (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime);
    ensure!(time != 0, "invalid process lifetime");
    Ok(time)
}

pub(super) fn find(id: u32, name: &str, deadline: Instant) -> Result<Candidate> {
    before(deadline)?;
    ensure!(valid_name(name), "expected executable filename");
    let mut list: Vec<HWND> = Vec::with_capacity(1024);
    ensure!(
        unsafe { EnumWindows(Some(collect), std::ptr::from_mut(&mut list) as LPARAM) } != 0,
        "incomplete window list"
    );
    let mut matched = Vec::new();
    for hwnd in list {
        before(deadline)?;
        let (pid, tid) = owner(hwnd)?;
        if pid == std::process::id() {
            continue;
        }
        ensure!(session(pid)? == id, "window outside child");
        // Don't silently discard an inaccessible candidate and infer uniqueness.
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        ensure!(!raw.is_null(), "cannot verify window process");
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        if image_matches(&process, name)? {
            matched.push((hwnd, pid, tid, process));
        }
    }
    let (hwnd, pid, thread, process) = unique(matched)?;
    let previous =
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    ensure!(!previous.0.is_null(), "physical DPI unavailable");
    with_close(
        previous,
        |old| {
            ensure!(
                !unsafe { SetThreadDpiAwarenessContext(*old) }.0.is_null(),
                "DPI restore failed"
            );
            Ok(())
        },
        |_| {
            let mut info = WINDOWINFO {
                cbSize: size_of::<WINDOWINFO>() as u32,
                ..Default::default()
            };
            let mut area = RECT::default();
            let mut frame = RECT::default();
            let mut cloaked = 0u32;
            let mut class = [0; 256];
            // rcClient and DWM's visible frame bounds are now in screen pixels.
            unsafe {
                ensure!(
                    hwnd != GetDesktopWindow()
                        && hwnd != GetShellWindow()
                        && GetAncestor(hwnd, GA_ROOT) == hwnd
                        && IsWindowVisible(hwnd) != 0
                        && IsIconic(hwnd) == 0
                        && GetWindowInfo(hwnd, &mut info) != 0
                        && info.dwStyle & WS_CHILD == 0
                        && info.atomWindowType != 0
                        && GetClientRect(hwnd, &mut area) != 0
                        && area.left == 0
                        && area.top == 0,
                    "invalid capture window"
                );
                let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
                ensure!(
                    (1..255).contains(&len)
                        && !matches!(
                            String::from_utf16(&class[..len as usize])?.as_str(),
                            "WorkerW" | "Progman" | "#32769"
                        ),
                    "desktop window refused"
                );
                DwmGetWindowAttribute(
                    Handle(hwnd),
                    DWMWA_CLOAKED,
                    std::ptr::from_mut(&mut cloaked).cast(),
                    size_of::<u32>() as u32,
                )?;
                DwmGetWindowAttribute(
                    Handle(hwnd),
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    std::ptr::from_mut(&mut frame).cast(),
                    size_of::<RECT>() as u32,
                )?;
            }
            ensure!(
                cloaked == 0 && owner(hwnd)? == (pid, thread) && session(pid)? == id,
                "window changed"
            );
            let rect = |r: RECT| [r.left, r.top, r.right, r.bottom];
            let size = [u32::try_from(area.right)?, u32::try_from(area.bottom)?];
            let candidate = Candidate {
                window: Window {
                    pid,
                    thread,
                    hwnd: hwnd as usize as u64,
                    size,
                    created: created(&process)?,
                    class: info.atomWindowType,
                },
                layout: Layout::new(rect(frame), rect(info.rcClient), size)?,
                process,
            };
            candidate.live()?;
            before(deadline)?;
            Ok(candidate)
        },
    )
}

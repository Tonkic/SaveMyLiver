//! User-started, short-lived inventory responder. No capture or input path.
use super::{
    inventory::{Inventory, MAX_WINDOWS, Window, check_name, station},
    pipe,
};
use anyhow::{Result, ensure};
use std::{
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    System::RemoteDesktop::*,
    UI::WindowsAndMessaging::*,
};

fn session_info(id: u32, kind: WTS_INFO_CLASS) -> Result<Vec<u16>> {
    let mut buf = null_mut();
    let mut bytes = 0;
    // WTS allocates an array of UTF-16 units or a four-byte connection state.
    unsafe {
        ensure!(
            WTSQuerySessionInformationW(null_mut(), id, kind, &mut buf, &mut bytes) != 0
                && !buf.is_null(),
            "无法核对代理会话"
        );
        let values = if bytes > 0 && bytes <= 1024 && bytes.is_multiple_of(2) {
            std::slice::from_raw_parts(buf, bytes as usize / 2).to_vec()
        } else {
            Vec::new()
        };
        WTSFreeMemory(buf.cast());
        ensure!(!values.is_empty(), "无效的会话信息");
        Ok(values)
    }
}

fn verify(id: u32, console: u32) -> Result<()> {
    ensure!(
        id != 0
            && id != u32::MAX
            && console != 0
            && console != u32::MAX
            && id != console
            && unsafe { WTSGetActiveConsoleSessionId() } == console,
        "只读代理只能在原生分身内运行"
    );
    let name = session_info(id, WTSWinStationName)?;
    let name = String::from_utf16(name.strip_suffix(&[0]).unwrap_or(&name))?;
    ensure!(
        station(&name) && session_info(id, WTSConnectState)? == [0, 0],
        "不是活动的原生子会话"
    );
    Ok(())
}

fn window(hwnd: HWND, id: u32) -> Option<Window> {
    let mut pid = 0;
    let mut area = RECT::default();
    // Never read titles or send messages to the enumerated processes.
    unsafe {
        if IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
            || GetWindowThreadProcessId(hwnd, &mut pid) == 0
            || pid == 0
            || pid == std::process::id()
        {
            return None;
        }
        let proc = pipe::process(pid).ok()?;
        if pipe::session(pid).ok()? != id
            || GetClientRect(hwnd, &mut area) == 0
            || area.right <= 0
            || area.bottom <= 0
        {
            return None;
        }
        let path = pipe::path(&proc).ok()?;
        let process_exe = path.file_name()?.to_str()?.to_owned();
        check_name(&process_exe).ok()?;
        let mut owner = 0;
        if GetWindowThreadProcessId(hwnd, &mut owner) == 0
            || owner != pid
            || IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
        {
            return None;
        }
        Some(Window {
            process_exe,
            pid,
            size: [area.right as u32, area.bottom as u32],
            foreground: GetForegroundWindow() == hwnd,
        })
    }
}

unsafe extern "system" fn visit(hwnd: HWND, context: LPARAM) -> i32 {
    // EnumWindows invokes this synchronously with the borrowed inventory.
    let reply = unsafe { &mut *(context as *mut Inventory) };
    if let Some(row) = window(hwnd, reply.session_id) {
        if reply.windows.len() >= MAX_WINDOWS {
            return 0;
        }
        reply.windows.push(row);
    }
    1
}

fn collect(id: u32, console: u32) -> Result<Vec<u8>> {
    verify(id, console)?;
    let mut reply = Inventory {
        session_id: id,
        windows: vec![],
    };
    ensure!(
        unsafe { EnumWindows(Some(visit), (&mut reply as *mut Inventory) as LPARAM) } != 0,
        "窗口过多或枚举中断"
    );
    verify(id, console)?;
    Ok(serde_json::to_vec(&reply)?)
}

pub(crate) fn serve() -> Result<()> {
    let id = pipe::session(std::process::id())?;
    let console = unsafe { WTSGetActiveConsoleSessionId() };
    verify(id, console)?;
    println!(
        "护肝酱 · 只读列窗代理（5 分钟）。仅返回程序文件名、进程号、客户区尺寸和前台状态。按 Ctrl+C 退出。"
    );
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(300) {
        verify(id, console)?;
        if pipe::offer(id, console, || collect(id, console))? {
            println!("已发送一次窗口清单。");
        }
        thread::sleep(Duration::from_millis(300));
    }
    Ok(())
}

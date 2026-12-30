//! STA-only RDP ActiveX viewer. No remote server, credentials or input API.
use anyhow::{Context, Result, ensure};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows::{
    Win32::System::{
        Com::{
            DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT,
            DISPPARAMS, IDispatch,
        },
        LibraryLoader::{
            GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        },
        Ole::{DISPID_PROPERTYPUT, OleInitialize, OleUninitialize},
        Variant::VARIANT,
    },
    core::{BSTR, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, s, w},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::WindowsAndMessaging::*,
};

// IMsRdpExtendedSettings (mstscax.dll) is IUnknown-based, not IDispatch.
#[repr(transparent)]
#[derive(Clone)]
struct Extended(IUnknown);
#[repr(C)]
struct ExtendedTable {
    base: IUnknown_Vtbl,
    put: unsafe extern "system" fn(*mut c_void, *const u16, *mut VARIANT) -> HRESULT,
    get: unsafe extern "system" fn(*mut c_void, *const u16, *mut VARIANT) -> HRESULT,
}
// SAFETY: This IID exposes the two BSTR/VARIANT* property slots after IUnknown.
unsafe impl Interface for Extended {
    type Vtable = ExtendedTable;
    const IID: GUID = GUID::from_u128(0x302d8188_0052_4807_806a_362b628f9ac5);
}

fn child_only(client: &IDispatch) -> Result<()> {
    let ext: Extended = client.cast()?;
    let key = BSTR::from("ConnectToChildSession");
    let mut yes = VARIANT::from(true);
    let mut read = VARIANT::default();
    unsafe {
        (ext.vtable().put)(ext.as_raw(), key.as_ptr(), &mut yes).ok()?;
        (ext.vtable().get)(ext.as_raw(), key.as_ptr(), &mut read).ok()?;
    }
    ensure!(bool::try_from(&read)?, "控件未启用子会话");
    Ok(())
}

struct Client(IDispatch);
impl Client {
    fn invoke(
        &self,
        name: &str,
        flags: DISPATCH_FLAGS,
        mut arg: Option<VARIANT>,
    ) -> Result<VARIANT> {
        let wide = name.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut id = 0;
        let mut named = DISPID_PROPERTYPUT;
        let mut params = DISPPARAMS::default();
        if let Some(value) = arg.as_mut() {
            params.rgvarg = value;
            params.rgdispidNamedArgs = &mut named;
            params.cArgs = 1;
            params.cNamedArgs = 1;
        }
        let mut out = VARIANT::default();
        // All variants and the property name live through these synchronous calls.
        unsafe {
            self.0
                .GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, 0, &mut id)
                .with_context(|| format!("RDP 控件不支持 {name}"))?;
            self.0
                .Invoke(
                    id,
                    &GUID::zeroed(),
                    0,
                    flags,
                    &params,
                    Some(&mut out),
                    None,
                    None,
                )
                .with_context(|| format!("RDP 调用失败：{name}"))?;
        }
        Ok(out)
    }

    fn get(&self, name: &str) -> Result<VARIANT> {
        self.invoke(name, DISPATCH_PROPERTYGET, None)
    }

    fn set(&self, name: &str, value: impl Into<VARIANT>) -> Result<()> {
        self.invoke(name, DISPATCH_PROPERTYPUT, Some(value.into()))?;
        Ok(())
    }

    fn configure(&self) -> Result<()> {
        self.set("Server", "127.0.0.1")?;
        self.set("DesktopWidth", 1920i32)?;
        self.set("DesktopHeight", 1080i32)?;
        let advanced = Self(IDispatch::try_from(&self.get("AdvancedSettings7")?)?);
        advanced.set("SmartSizing", true)?;
        for name in ["EnableAutoReconnect", "RedirectClipboard", "RedirectDrives"] {
            advanced.set(name, false)?;
            ensure!(!bool::try_from(&advanced.get(name)?)?, "无法禁用 {name}");
        }
        child_only(&self.0).context("未确认子会话模式，拒绝普通 RDP 连接")
    }
}

struct Viewer(HWND);
impl Drop for Viewer {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_SIZE => {
                let child = GetDlgItem(hwnd, 1);
                if !child.is_null() {
                    MoveWindow(
                        child,
                        0,
                        0,
                        (lp & 0xffff) as i32,
                        ((lp >> 16) & 0xffff) as i32,
                        1,
                    );
                }
                0
            }
            WM_CLOSE => {
                // Leave destruction until after Disconnect and COM cleanup.
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn viewer() -> Result<(Viewer, HWND, Client)> {
    type Init = unsafe extern "system" fn() -> i32;
    type Control = unsafe extern "system" fn(HWND, *mut *mut c_void) -> HRESULT;
    // Keep ATL loaded for the life of this dedicated viewer process: it registers
    // a window class whose procedure must remain valid until all windows are gone.
    unsafe {
        let atl = LoadLibraryExW(w!("atl.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let init = GetProcAddress(atl, s!("AtlAxWinInit")).context("缺少 ATL 窗口支持")?;
        let get = GetProcAddress(atl, s!("AtlAxGetControl")).context("缺少 ATL 控件支持")?;
        let init: Init = std::mem::transmute(init);
        let get: Control = std::mem::transmute(get);
        ensure!(init() != 0, "无法初始化 ATL 窗口");
        let instance = GetModuleHandleW(None)?.0;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: w!("SaveMyLiver.NativeViewer").0,
            ..Default::default()
        };
        ensure!(RegisterClassW(&class) != 0, "无法注册分身窗口");
        let parent = CreateWindowExW(
            0,
            class.lpszClassName,
            w!("护肝酱 · 正在连接 Windows 子会话…").0,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1100,
            660,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        ensure!(!parent.is_null(), "无法创建分身窗口");
        let view = Viewer(parent);
        let mut area = RECT::default();
        ensure!(GetClientRect(parent, &mut area) != 0, "无法读取窗口大小");
        // MsRdpClient10NotSafeForScripting. The only target is the local child.
        let child = CreateWindowExW(
            0,
            w!("AtlAxWin").0,
            w!("{8B918B82-7985-4C24-89DF-C33AD2BBFBCD}").0,
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            area.right,
            area.bottom,
            parent,
            std::ptr::without_provenance_mut(1),
            instance,
            null(),
        );
        ensure!(!child.is_null(), "无法创建系统远程桌面控件");
        let mut raw = null_mut();
        get(child, &mut raw).ok()?;
        ensure!(!raw.is_null(), "系统未返回远程桌面控件");
        // AtlAxGetControl returns an owned IUnknown reference.
        let client = Client(IUnknown::from_raw(raw).cast()?);
        Ok((view, child, client))
    }
}

fn pump(
    parent: HWND,
    child: HWND,
    client: &Client,
    verify: impl Fn() -> Result<Option<u32>>,
) -> Result<()> {
    let start = Instant::now();
    let mut session = None;
    let mut msg = MSG::default();
    ensure!(
        unsafe { SetTimer(parent, 1, 500, None) } != 0,
        "无法监测连接状态"
    );
    loop {
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            -1 => anyhow::bail!("读取窗口消息失败"),
            0 => return Ok(()),
            _ => (),
        }
        if msg.hwnd == parent && msg.message == WM_TIMER && msg.wParam == 1 {
            let connected = i32::try_from(&client.get("Connected")?)?;
            if let Some(id) = session {
                ensure!(
                    connected == 1 && verify()? == Some(id),
                    "子会话已断开或变化"
                );
            } else {
                ensure!(
                    start.elapsed() < Duration::from_secs(60),
                    "连接超时，未自动重试"
                );
                if connected == 2 {
                    continue;
                }
                ensure!(
                    connected == 1,
                    "Windows 未能建立子会话，请检查远程桌面服务和系统策略"
                );
                let Some(id) = verify()? else {
                    continue;
                };
                session = Some(id);
                unsafe {
                    SetWindowTextW(parent, w!("护肝酱 · Windows 原生分身（手动）").0);
                    ShowWindow(child, SW_SHOW);
                }
            }
        } else {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

pub(super) fn show(
    check: impl FnOnce() -> Result<()>,
    verify: impl Fn() -> Result<Option<u32>>,
) -> Result<()> {
    unsafe {
        OleInitialize(None)?;
    }
    let result = (|| {
        let (window, child, client) = viewer()?;
        client.configure()?;
        unsafe {
            ShowWindow(window.0, SW_SHOWNORMAL);
        }
        check()?;
        client.invoke("Connect", DISPATCH_METHOD, None)?;
        let result = pump(window.0, child, &client, verify);
        let disconnect = client.invoke("Disconnect", DISPATCH_METHOD, None);
        result?;
        disconnect.context("未确认断开，请检查 Windows 子会话状态")?;
        Ok(())
    })();
    unsafe {
        OleUninitialize();
    }
    result
}

#[cfg(test)]
#[test]
fn configure_local_control_without_connecting() {
    // Exercise the actual ATL class, COM layout, and property readbacks on
    // Windows CI. The pre-connect guard always refuses; no WTS writes or login.
    let error = show(
        || anyhow::bail!("offline stop before Connect"),
        || panic!("offline test reached the connected viewer"),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "offline stop before Connect",
        "{error:#}"
    );
}

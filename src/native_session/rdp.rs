//! STA-only RDP ActiveX viewer. No remote server, credentials or input API.
mod events;
use anyhow::{Context, Result, ensure};
use events::Subscription;
use std::{
    ffi::c_void,
    mem::ManuallyDrop,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows::{
    Win32::System::{
        Com::{
            DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT,
            DISPPARAMS, EXCEPINFO, IDispatch,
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
    Foundation::{DISP_E_EXCEPTION, ERROR_FILE_NOT_FOUND, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn, UpdateWindow},
    System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW},
    UI::{
        Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled},
        WindowsAndMessaging::*,
    },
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

// Windows returns DISP_E_EXCEPTION for many unrelated control failures.
// The caller owns all three BSTRs, including deferred exception data.
#[derive(Default)]
struct Exception(EXCEPINFO);

impl Drop for Exception {
    fn drop(&mut self) {
        unsafe {
            ManuallyDrop::drop(&mut self.0.bstrDescription);
            ManuallyDrop::drop(&mut self.0.bstrSource);
            ManuallyDrop::drop(&mut self.0.bstrHelpFile);
        }
    }
}

impl Exception {
    fn detail(&mut self, outer: HRESULT) -> String {
        if outer.0 != DISP_E_EXCEPTION {
            return String::new();
        }
        if let Some(fill) = self.0.pfnDeferredFillIn.take() {
            // Only the synchronous control that filled EXCEPINFO supplies this callback.
            let _ = unsafe { fill(&mut self.0) };
        }
        let mut details = vec![];
        if self.0.scode != 0 {
            details.push(format!("HRESULT 0x{:08X}", self.0.scode));
        }
        if self.0.wCode != 0 {
            details.push(format!("错误码 {}", self.0.wCode));
        }
        let description = self.0.bstrDescription.to_string();
        if !description.trim().is_empty() {
            details.push(
                description
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(320)
                    .collect(),
            );
        }
        if details.is_empty() {
            return "（控件未提供内部原因）".into();
        }
        format!("（{}）", details.join("；"))
    }
}

fn local_port() -> Result<i32> {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Control\Terminal Server\WinStations\RDP-Tcp").0,
            w!("PortNumber").0,
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(3389);
    }
    ensure!(
        status == 0 && size == 4 && (1..=65535).contains(&value),
        "无法确认本机 RDP 端口（Windows {status}）"
    );
    Ok(value as i32)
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
        let mut exception = Exception::default();
        let result = (flags == DISPATCH_PROPERTYGET).then_some(&mut out as *mut VARIANT);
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
                    result,
                    Some(&mut exception.0),
                    None,
                )
                .map_err(|e| {
                    let detail = exception.detail(e.code());
                    anyhow::anyhow!("RDP 调用失败：{name}{detail}：{e}")
                })?;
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
        ensure!(
            i32::try_from(&self.get("Connected")?)? == 0,
            "RDP 控件已有连接"
        );
        let port = local_port()?;
        self.set("Server", "127.0.0.1")?;
        self.set("DesktopWidth", 1920i32)?;
        self.set("DesktopHeight", 1080i32)?;
        self.set("ColorDepth", 32i32)?;
        let advanced = Self(IDispatch::try_from(&self.get("AdvancedSettings7")?)?);
        advanced.set("RDPPort", port)?;
        advanced.set("EnableCredSspSupport", true)?;
        ensure!(
            i32::try_from(&advanced.get("RDPPort")?)? == port
                && bool::try_from(&advanced.get("EnableCredSspSupport")?)?,
            "未能确认 RDP 端口或 CredSSP 配置"
        );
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
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
                // Leave destruction until after Disconnect and COM cleanup.
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn viewer() -> Result<(Viewer, HWND, Client, u8)> {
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
        // Only activation may fall back. Never try another client after Connect.
        for (version, clsid) in [
            (11, w!("{A0C63C30-F08D-4AB4-907C-34905D770C7D}")),
            (10, w!("{8B918B82-7985-4C24-89DF-C33AD2BBFBCD}")),
        ] {
            let child = CreateWindowExW(
                0,
                w!("AtlAxWin").0,
                clsid.0,
                WS_CHILD | WS_CLIPSIBLINGS | WS_VISIBLE,
                0,
                0,
                area.right,
                area.bottom,
                parent,
                std::ptr::without_provenance_mut(1),
                instance,
                null(),
            );
            if child.is_null() {
                continue;
            }
            let mut raw = null_mut();
            if get(child, &mut raw).is_ok() && !raw.is_null() {
                // AtlAxGetControl transfers one owned IUnknown reference.
                let unknown = IUnknown::from_raw(raw);
                if let Ok(client) = unknown.cast::<IDispatch>() {
                    return Ok((view, child, Client(client), version));
                }
            }
            ensure!(DestroyWindow(child) != 0, "无法释放未就绪的 RDP 控件");
        }
        anyhow::bail!("无法创建系统远程桌面控件（RDP 11 / 10）")
    }
}

// Activate the hosted OCX before connecting. Keep its pixels clipped and the
// child disabled until both the control and WTS confirm the expected session.
fn prepare(parent: HWND, child: HWND) -> Result<()> {
    const READY: u32 = WM_APP + 42;
    unsafe {
        let clip = CreateRectRgn(0, 0, 0, 0);
        ensure!(!clip.is_null(), "无法创建连接遮罩");
        if SetWindowRgn(child, clip, 0) == 0 {
            DeleteObject(clip);
            anyhow::bail!("无法保护连接中的分身画面");
        }
        // Windows now owns the region. Pump pending activation messages once.
        ShowWindow(parent, SW_SHOWNORMAL);
        UpdateWindow(parent);
        EnableWindow(child, 0);
        ensure!(
            PostMessageW(parent, READY, 0, 0) != 0,
            "无法初始化 RDP 消息循环"
        );
        let mut msg = MSG::default();
        loop {
            ensure!(
                GetMessageW(&mut msg, null_mut(), 0, 0) > 0,
                "分身窗口已关闭或初始化失败"
            );
            if msg.hwnd == parent && msg.message == READY {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        ensure!(
            IsWindowVisible(child) != 0 && IsWindowEnabled(child) == 0,
            "RDP 控件未就绪"
        );
    }
    Ok(())
}

fn pump(
    parent: HWND,
    child: HWND,
    client: &Client,
    events: &Subscription,
    verify: impl Fn() -> Result<Option<u32>>,
    automation: bool,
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
            events.check()?;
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
                if connected == 2 || (connected == 0 && events.connecting()) {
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
                    SetWindowTextW(parent, w!("护肝酱 · Windows 原生分身").0);
                    ensure!(
                        SetWindowRgn(child, null_mut(), 1) != 0,
                        "无法显示已确认的分身"
                    );
                    EnableWindow(child, 1);
                }
                if automation {
                    // Only this first, verified transition may request an offer.
                    // Failure leaves the manual viewer available; never retry a launch.
                    if let Err(err) = super::automation::offer_on_connection(id) {
                        let message = windows::core::HSTRING::from(format!(
                            "未确认分身授权窗口已打开：{err}。请查看分身，如未打开可在分身内双击护肝酱。"
                        ));
                        unsafe {
                            MessageBoxW(
                                parent,
                                message.as_ptr(),
                                w!("护肝酱 · 桌面分身").0,
                                MB_ICONWARNING | MB_OK,
                            );
                        }
                    }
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
    automation: bool,
) -> Result<()> {
    unsafe {
        OleInitialize(None)?;
    }
    let result = (|| {
        let (window, child, client, version) = viewer()?;
        let events = Subscription::subscribe(&client.0).context("无法订阅 RDP 连接事件")?;
        prepare(window.0, child)?;
        client
            .configure()
            .with_context(|| format!("RDP {version} 初始化失败"))?;
        events.check()?;
        check()?;
        // A COM call during setup may synchronously dispatch WM_CLOSE.
        if unsafe { GetWindowLongPtrW(window.0, GWLP_USERDATA) } != 0 {
            return Ok(());
        }
        if let Err(error) = client.invoke("Connect", DISPATCH_METHOD, None) {
            let reason = events
                .check()
                .err()
                .map(|e| format!("；{e}"))
                .unwrap_or_default();
            return Err(error.context(format!("RDP {version} 未能发起子会话连接{reason}")));
        }
        let result = pump(window.0, child, &client, &events, verify, automation)
            .with_context(|| format!("RDP {version} 子会话已停止"));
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
        true,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "offline stop before Connect",
        "{error:#}"
    );
}

#[cfg(test)]
#[test]
fn automation_exception_preserves_deferred_control_error() {
    unsafe extern "system" fn fill(ptr: *mut EXCEPINFO) -> HRESULT {
        let info = unsafe { &mut *ptr };
        info.scode = 0x80070057u32 as i32;
        info.bstrDescription = ManuallyDrop::new(BSTR::from("配置无效"));
        HRESULT(0)
    }
    let mut exception = Exception::default();
    exception.0.pfnDeferredFillIn = Some(fill);
    let detail = exception.detail(HRESULT(DISP_E_EXCEPTION));
    assert!(detail.contains("0x80070057") && detail.contains("配置无效"));
    assert!(exception.0.pfnDeferredFillIn.is_none());
    assert!(
        Exception::default()
            .detail(HRESULT(DISP_E_EXCEPTION))
            .contains("未提供")
    );
}

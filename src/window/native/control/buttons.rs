//! Semantic invocation only. Never synthesize keys, mouse messages or focus.
use crate::{native_capture::Window, session_agent::Failure};
use windows::Win32::{
    Foundation::{HWND, POINT},
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::{
        Accessibility::{
            CUIAutomation8, IUIAutomation2, IUIAutomationElement, IUIAutomationInvokePattern,
            UIA_ButtonControlTypeId, UIA_InvokePatternId,
        },
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
        WindowsAndMessaging::{
            GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowInfo, GetWindowThreadProcessId,
            WINDOWINFO, WindowFromPhysicalPoint,
        },
    },
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

// Created, used and dropped on the serialized worker. The interface must drop
// before its apartment; no UIA object or HWND is provided by the MCP caller.
pub(super) struct Buttons {
    api: IUIAutomation2,
    _apartment: Apartment,
}

fn screen_point(window: Window, x: u32, y: u32) -> Result<POINT, Failure> {
    let hwnd = HWND(window.hwnd as usize as *mut _);
    let mut info = WINDOWINFO {
        cbSize: size_of::<WINDOWINFO>() as u32,
        ..Default::default()
    };
    let mut pid = 0;
    unsafe {
        if GetForegroundWindow() != hwnd
            || GetWindowThreadProcessId(hwnd, Some(&mut pid)) != window.thread
            || pid != window.pid
            || pid == std::process::id()
        {
            return Err(Failure::Stale);
        }
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if old.0.is_null() {
            return Err(Failure::Unavailable);
        }
        let result = GetWindowInfo(hwnd, &mut info);
        if SetThreadDpiAwarenessContext(old).0.is_null() || result.is_err() {
            return Err(Failure::Unavailable);
        }
    }
    let rect = info.rcClient;
    if rect.right.checked_sub(rect.left) != Some(window.size[0] as i32)
        || rect.bottom.checked_sub(rect.top) != Some(window.size[1] as i32)
        || x >= window.size[0]
        || y >= window.size[1]
    {
        return Err(Failure::Stale);
    }
    let point = POINT {
        x: rect.left.checked_add(x as i32).ok_or(Failure::Invalid)?,
        y: rect.top.checked_add(y as i32).ok_or(Failure::Invalid)?,
    };
    unsafe {
        let hit = WindowFromPhysicalPoint(point);
        if hit.0.is_null()
            || GetAncestor(hit, GA_ROOT) != hwnd
            || GetWindowThreadProcessId(hit, Some(&mut pid)) == 0
            || pid != window.pid
        {
            return Err(Failure::Stale);
        }
    }
    Ok(point)
}

impl Buttons {
    pub(super) fn open() -> windows::core::Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let apartment = Apartment;
            let api: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            api.SetAutoSetFocus(false)?;
            api.SetConnectionTimeout(300)?;
            api.SetTransactionTimeout(300)?;
            Ok(Self {
                api,
                _apartment: apartment,
            })
        }
    }

    fn find(
        &self,
        window: Window,
        point: POINT,
        name: &str,
    ) -> windows::core::Result<Option<IUIAutomationElement>> {
        let hwnd = HWND(window.hwnd as usize as *mut _);
        unsafe {
            let root = self.api.ElementFromHandle(hwnd)?;
            if root.CurrentProcessId()? as u32 != window.pid
                || root.CurrentNativeWindowHandle()? != hwnd
            {
                return Ok(None);
            }
            let mut element = self.api.ElementFromPoint(point)?;
            let walker = self.api.RawViewWalker()?;
            let mut button = None;
            // A label or icon can be the deepest element at the hit point.
            // Never walk past the target root or cross a process boundary.
            for _ in 0..32 {
                if element.CurrentProcessId()? as u32 != window.pid
                    || element.CurrentIsPassword()?.as_bool()
                    || element.CurrentIsOffscreen()?.as_bool()
                    || !element.CurrentIsEnabled()?.as_bool()
                {
                    return Ok(None);
                }
                if self.api.CompareElements(&element, &root)?.as_bool() {
                    return Ok(button);
                }
                if element.CurrentControlType()? == UIA_ButtonControlTypeId {
                    let bounds = element.CurrentBoundingRectangle()?;
                    if button.is_some()
                        || !element.CurrentIsControlElement()?.as_bool()
                        || !(bounds.left..bounds.right).contains(&point.x)
                        || !(bounds.top..bounds.bottom).contains(&point.y)
                        || !element
                            .CurrentName()?
                            .iter()
                            .copied()
                            .eq(name.encode_utf16())
                    {
                        return Ok(None);
                    }
                    button = Some(element.clone());
                }
                element = walker.GetParentElement(&element)?;
            }
        }
        Ok(None)
    }

    pub(super) fn prepare(
        &self,
        window: Window,
        x: u32,
        y: u32,
        name: &str,
    ) -> Result<impl FnOnce() -> Result<(), Failure> + use<>, Failure> {
        let point = screen_point(window, x, y)?;
        let find = || {
            self.find(window, point, name)
                .map_err(|_| Failure::Unavailable)?
                .ok_or(Failure::Unsupported)
        };
        let original = find()?;
        let pattern: IUIAutomationInvokePattern =
            unsafe { original.GetCurrentPatternAs(UIA_InvokePatternId) }
                .map_err(|_| Failure::Unsupported)?;
        let latest = find()?;
        if !unsafe { self.api.CompareElements(&original, &latest) }
            .map_err(|_| Failure::Stale)?
            .as_bool()
        {
            return Err(Failure::Stale);
        }
        Ok(move || {
            if screen_point(window, x, y)? != point {
                return Err(Failure::Stale);
            }
            // From this point on a failure or timeout may follow a real effect.
            unsafe { pattern.Invoke() }.map_err(|_| Failure::Unknown)
        })
    }
}

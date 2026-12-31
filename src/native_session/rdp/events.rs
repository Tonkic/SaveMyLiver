//! IMsTscAxEvents is a dispatch-only connection point. Never call the control
//! back from Invoke: an event can arrive inside Connect or Disconnect.
use super::*;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU32, Ordering},
};
use windows::Win32::System::Com::{IConnectionPoint, IConnectionPointContainer, IDispatch_Vtbl};

const EVENTS: GUID = GUID::from_u128(0x336d5562_efa8_482e_8cb3_c5c0fc7a7db6);
const NOT_IMPL: HRESULT = HRESULT(0x80004001u32 as i32);

#[derive(Default)]
struct State {
    connecting: AtomicBool,
    failure: OnceLock<(i32, Option<i32>)>,
}

impl State {
    fn record(&self, event: i32, code: Option<i32>) {
        match event {
            1 => self.connecting.store(true, Ordering::Relaxed),
            2 | 3 => self.connecting.store(false, Ordering::Relaxed),
            4 | 10 => {
                let _ = self.failure.set((event, code));
            }
            _ => (),
        }
    }
}

// COM owns references to this allocation, not to any UI or stack objects.
// All supported IIDs are ABI-identical IDispatch pointers at offset zero.
#[repr(C)]
struct Sink {
    vtable: &'static IDispatch_Vtbl,
    refs: AtomicU32,
    state: Arc<State>,
}

unsafe extern "system" fn query(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() || iid.is_null() {
        return HRESULT(0x80004003u32 as i32);
    }
    unsafe {
        *out = null_mut();
        if *iid != EVENTS && *iid != IDispatch::IID && *iid != IUnknown::IID {
            return HRESULT(0x80004002u32 as i32);
        }
        add_ref(this);
        *out = this;
    }
    HRESULT(0)
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    unsafe { (*this.cast::<Sink>()).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    let left = unsafe { (*this.cast::<Sink>()).refs.fetch_sub(1, Ordering::AcqRel) - 1 };
    if left == 0 {
        // The last reference balances Box::into_raw in subscribe.
        unsafe {
            drop(Box::from_raw(this.cast::<Sink>()));
        }
    }
    left
}

unsafe extern "system" fn count(_: *mut c_void, out: *mut u32) -> HRESULT {
    if !out.is_null() {
        unsafe {
            *out = 0;
        }
    }
    HRESULT(0)
}
unsafe extern "system" fn info(_: *mut c_void, _: u32, _: u32, _: *mut *mut c_void) -> HRESULT {
    NOT_IMPL
}
unsafe extern "system" fn names(
    _: *mut c_void,
    _: *const GUID,
    _: *const PCWSTR,
    _: u32,
    _: u32,
    _: *mut i32,
) -> HRESULT {
    NOT_IMPL
}
unsafe extern "system" fn invoke(
    this: *mut c_void,
    event: i32,
    _: *const GUID,
    _: u32,
    _: DISPATCH_FLAGS,
    params: *const DISPPARAMS,
    _: *mut VARIANT,
    _: *mut EXCEPINFO,
    _: *mut u32,
) -> HRESULT {
    let mut code = None;
    if matches!(event, 4 | 10)
        && let Some(args) = unsafe { params.as_ref() }
        && args.cArgs == 1
        && let Some(value) = unsafe { args.rgvarg.as_ref() }
    {
        code = i32::try_from(value).ok();
    }
    let sink = unsafe { &*this.cast::<Sink>() };
    sink.state.record(event, code);
    HRESULT(0)
}

static TABLE: IDispatch_Vtbl = IDispatch_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: query,
        AddRef: add_ref,
        Release: release,
    },
    GetTypeInfoCount: count,
    GetTypeInfo: info,
    GetIDsOfNames: names,
    Invoke: invoke,
};

fn event_sink(state: Arc<State>) -> IUnknown {
    let sink = Box::new(Sink {
        vtable: &TABLE,
        refs: AtomicU32::new(1),
        state,
    });
    // Transfer the initial reference to IUnknown. Advise will take its own.
    unsafe { IUnknown::from_raw(Box::into_raw(sink).cast()) }
}

pub(super) struct Subscription {
    point: IConnectionPoint,
    cookie: u32,
    state: Arc<State>,
}

impl Subscription {
    pub(super) fn subscribe(client: &IDispatch) -> Result<Self> {
        let points: IConnectionPointContainer = client.cast()?;
        let point = unsafe { points.FindConnectionPoint(&EVENTS) }?;
        let state = Arc::new(State::default());
        let unknown = event_sink(state.clone());
        let cookie = unsafe { point.Advise(&unknown) }?;
        Ok(Self {
            point,
            cookie,
            state,
        })
    }

    pub(super) fn connecting(&self) -> bool {
        self.state.connecting.load(Ordering::Relaxed)
    }

    pub(super) fn check(&self) -> Result<()> {
        if let Some((event, code)) = self.state.failure.get() {
            let name = if *event == 4 {
                "OnDisconnected"
            } else {
                "OnFatalError"
            };
            let detail = code
                .map(|n| format!("{n} (0x{n:08X})"))
                .unwrap_or_else(|| "无原因码".to_owned());
            if *event == 4 && *code == Some(516) {
                anyhow::bail!(
                    "RDP {name}：{detail}。无法建立本机 RDP 传输连接。请在首页刷新并检查 RDP Wrapper 冲突、远程桌面服务和监听端口。此错误不能证明密码有误，请勿反复重连。"
                );
            }
            anyhow::bail!("RDP {name}：{detail}");
        }
        Ok(())
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = unsafe { self.point.Unadvise(self.cookie) };
    }
}

#[cfg(test)]
#[test]
fn first_terminal_event_survives_later_disconnect() {
    let state = State::default();
    state.record(1, None);
    assert!(state.connecting.load(Ordering::Relaxed));
    state.record(2, None);
    assert!(!state.connecting.load(Ordering::Relaxed));
    state.record(10, Some(7));
    state.record(4, Some(1));
    assert_eq!(state.failure.get(), Some(&(10, Some(7))));
}

#[cfg(test)]
#[test]
fn disconnect_dispatch_keeps_code_and_releases_owner() -> Result<()> {
    let state = Arc::new(State::default());
    let dispatch: IDispatch = event_sink(state.clone()).cast()?;
    let mut reason = VARIANT::from(516i32);
    let args = DISPPARAMS {
        rgvarg: &mut reason,
        cArgs: 1,
        ..Default::default()
    };
    unsafe {
        dispatch.Invoke(
            4,
            &GUID::zeroed(),
            0,
            DISPATCH_METHOD,
            &args,
            None,
            None,
            None,
        )?;
    }
    drop(dispatch);
    assert_eq!(state.failure.get(), Some(&(4, Some(516))));
    assert_eq!(Arc::strong_count(&state), 1);
    Ok(())
}

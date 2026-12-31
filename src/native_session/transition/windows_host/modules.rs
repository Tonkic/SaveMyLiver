//! Read-only snapshots of the SCM-selected TermService host. No arbitrary PID
//! or process token changes. A failed retry is never evidence of an absent DLL.
use super::{services, snapshot, system_dir};
use anyhow::{Context, Result, ensure};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows::Win32::UI::Shell::IsUserAnAdmin;
use windows_sys::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_BAD_LENGTH, ERROR_SUCCESS, GetLastError},
    Security::{
        AdjustTokenPrivileges, ImpersonateSelf, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
        RevertToSelf, SE_DEBUG_NAME, SE_PRIVILEGE_ENABLED, SecurityImpersonation,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
    },
    System::{
        Diagnostics::ToolHelp::{TH32CS_SNAPMODULE, TH32CS_SNAPMODULE32},
        Threading::{
            GetCurrentThread, OpenProcess, OpenThreadToken, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
};

fn enable_thread_debug() -> Result<()> {
    // Called only after ImpersonateSelf on a disposable thread.
    unsafe {
        let mut raw = null_mut();
        if OpenThreadToken(GetCurrentThread(), TOKEN_ADJUST_PRIVILEGES, 1, &mut raw) == 0 {
            return Err(io::Error::last_os_error()).context("无法打开核验线程令牌");
        }
        let token = OwnedHandle::from_raw_handle(raw);
        let mut luid = Default::default();
        if LookupPrivilegeValueW(null(), SE_DEBUG_NAME, &mut luid) == 0 {
            return Err(io::Error::last_os_error()).context("无法查询调试权限");
        }
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let ok = AdjustTokenPrivileges(
            token.as_raw_handle(),
            0,
            &privileges,
            0,
            null_mut(),
            null_mut(),
        );
        let code = GetLastError();
        if ok == 0 || code != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(code as i32))
                .context("当前管理员没有可用的调试权限，请核对本机安全策略");
        }
    }
    Ok(())
}

fn read(pid: u32) -> io::Result<OwnedHandle> {
    let flags = TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32;
    for _ in 0..2 {
        match snapshot(flags, pid) {
            Err(e) if e.raw_os_error() == Some(ERROR_BAD_LENGTH as i32) => continue,
            result => return result,
        }
    }
    snapshot(flags, pid)
}

fn retry_as_admin(pid: u32) -> Result<OwnedHandle> {
    ensure!(
        unsafe { IsUserAnAdmin() }.as_bool(),
        "请从本机管理员会话核对 TermService"
    );
    let worker = std::thread::Builder::new().spawn(move || -> Result<OwnedHandle> {
        ensure!(services::pid()? == pid, "TermService 已更换进程，取消重试");
        if unsafe { ImpersonateSelf(SecurityImpersonation) } == 0 {
            return Err(io::Error::last_os_error()).context("无法创建临时核验令牌");
        }
        let result = enable_thread_debug().and_then(|_| read(pid).map_err(Into::into));
        // End this thread even on failure; no UI, service control, or other work here.
        if unsafe { RevertToSelf() } == 0 {
            return Err(io::Error::last_os_error()).context("核验线程还原失败，已终止该线程");
        }
        result
    })?;
    worker
        .join()
        .map_err(|_| anyhow::anyhow!("服务核验线程异常退出"))?
}

fn checked<T>(first: io::Result<T>, retry: impl FnOnce() -> Result<T>) -> Result<(T, bool)> {
    match first {
        Ok(value) => Ok((value, false)),
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            let value=retry().context("Windows 拒绝读取 TermService 模块，无法核实实际组件。请核对管理员权限和本机安全策略")?;
            Ok((value, true))
        }
        Err(e) => Err(e).context("无法读取 TermService 模块快照"),
    }
}

pub(super) struct Snapshot {
    pub(super) pid: u32,
    pub(super) modules: OwnedHandle,
    pub(super) retried: bool,
    _host: OwnedHandle,
}

pub(super) fn capture() -> Result<Snapshot> {
    let pid = services::pid()?;
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return Err(io::Error::last_os_error()).context("无法核实 TermService 宿主进程");
    }
    let host = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut path = [0u16; 1024];
    let mut len = path.len() as u32;
    if unsafe { QueryFullProcessImageNameW(raw, 0, path.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error()).context("无法核实 TermService 宿主路径");
    }
    let expected = system_dir()?.join("svchost.exe");
    ensure!(
        String::from_utf16(&path[..len as usize])?
            .eq_ignore_ascii_case(expected.to_str().context("系统目录无效")?),
        "TermService 宿主不是系统 svchost.exe"
    );
    ensure!(services::pid()? == pid, "TermService 宿主已变化");
    let (modules, retried) = checked(read(pid), || retry_as_admin(pid))?;
    Ok(Snapshot {
        pid,
        modules,
        retried,
        _host: host,
    })
}

#[cfg(test)]
#[test]
fn module_check_retries_only_access_denied_and_never_assumes_success() -> Result<()> {
    let denied = || Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED as i32));
    assert_eq!(checked(Ok(1), || panic!("no retry"))?, (1, false));
    assert_eq!(checked(denied(), || Ok(2))?, (2, true));
    let error = checked(denied(), || anyhow::bail!("policy")).unwrap_err();
    assert!(error.to_string().contains("TermService") && format!("{error:#}").contains("policy"));
    assert!(checked::<u8>(Err(io::Error::from_raw_os_error(87)), || panic!("no retry")).is_err());
    Ok(())
}

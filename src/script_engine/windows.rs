//! No shell, unfiltered environment, redirected logs, credentials, breakaway or
//! PID-based termination. Associate the job at creation, before any child code.
use super::{Process, SessionKey, validate_child};
use anyhow::{Result, ensure};
use std::{
    fs::File,
    mem::size_of_val,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Security::*,
    System::{JobObjects::*, RemoteDesktop::*, Threading::*},
};

fn own(raw: HANDLE) -> Result<OwnedHandle> {
    ensure!(
        !raw.is_null() && raw != INVALID_HANDLE_VALUE,
        "无效进程资源"
    );
    // Only newly acquired CloseHandle-compatible handles reach this helper.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn token_value<T: Default>(token: &OwnedHandle, kind: TOKEN_INFORMATION_CLASS) -> Result<T> {
    let mut value = T::default();
    let mut bytes = 0;
    ensure!(
        unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                kind,
                std::ptr::from_mut(&mut value).cast(),
                size_of::<T>() as u32,
                &mut bytes,
            )
        } != 0
            && bytes as usize == size_of::<T>(),
        "无法核对进程令牌"
    );
    Ok(value)
}

fn identity(process: HANDLE, session: u32) -> Result<(u32, i32)> {
    let mut raw = null_mut();
    ensure!(
        unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut raw) } != 0,
        "无法核对当前用户"
    );
    let token = own(raw)?;
    let stats: TOKEN_STATISTICS = token_value(&token, TokenStatistics)?;
    ensure!(
        stats.TokenType == TokenPrimary
            && token_value::<u32>(&token, TokenSessionId)? == session
            && token_value::<TOKEN_ELEVATION>(&token, TokenElevation)?.TokenIsElevated == 0
            && token_value::<u32>(&token, TokenUIAccess)? == 0,
        "仅允许非提升的普通分身用户"
    );
    Ok((
        stats.AuthenticationId.LowPart,
        stats.AuthenticationId.HighPart,
    ))
}

fn info(id: u32, kind: WTS_INFO_CLASS) -> Result<Vec<u16>> {
    let mut buf = null_mut();
    let mut bytes = 0;
    // WTS owns the returned buffer until WTSFreeMemory, including for states.
    unsafe {
        ensure!(
            WTSQuerySessionInformationW(null_mut(), id, kind, &mut buf, &mut bytes) != 0
                && !buf.is_null(),
            "无法核对分身状态"
        );
        let data = if (2..=1024).contains(&bytes) && bytes.is_multiple_of(2) {
            std::slice::from_raw_parts(buf, bytes as usize / 2).to_vec()
        } else {
            Vec::new()
        };
        WTSFreeMemory(buf.cast());
        ensure!(!data.is_empty(), "无效分身状态");
        Ok(data)
    }
}

#[derive(PartialEq)]
pub(super) struct Site {
    session: u32,
    console: u32,
    station: String,
    logon: (u32, i32),
}

impl Site {
    pub(super) fn current(pin: &SessionKey) -> Result<Self> {
        let mut session = 0;
        ensure!(
            unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } != 0,
            "无法确认进程会话"
        );
        let console = unsafe { WTSGetActiveConsoleSessionId() };
        let name = info(session, WTSWinStationName)?;
        let station = String::from_utf16(name.strip_suffix(&[0]).unwrap_or(&name))?;
        validate_child(
            pin,
            session,
            console,
            &station,
            info(session, WTSConnectState)? == [0, 0],
        )?;
        let logon = identity(unsafe { GetCurrentProcess() }, session)?;
        Ok(Self {
            session,
            console,
            station,
            logon,
        })
    }
}

struct Attributes(Vec<usize>);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

fn job_startup(job: &HANDLE) -> Result<Attributes> {
    let mut bytes = 0;
    // Allocate aligned backing storage; the job handle value and attribute
    // buffer must stay at the same addresses through CreateProcessW.
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
        ensure!((1..=65536).contains(&bytes), "无效启动属性");
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        ensure!(
            InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) != 0,
            "无法初始化启动属性"
        );
        let attrs = Attributes(storage);
        ensure!(
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                std::ptr::from_ref(job).cast(),
                size_of::<HANDLE>(),
                null_mut(),
                null()
            ) != 0,
            "不能原子绑定进程树"
        );
        Ok(attrs)
    }
}

pub(super) struct Job {
    job: Option<OwnedHandle>,
    process: OwnedHandle,
    thread: OwnedHandle,
    _pins: Vec<File>,
}

impl Job {
    pub(super) fn suspended(launch: super::catalog::Launch, site: &Site) -> Result<Self> {
        let super::catalog::Launch {
            exe,
            args,
            linked,
            pins,
        } = launch;
        let dir = exe
            .parent()
            .ok_or_else(|| anyhow::anyhow!("缺少工作目录"))?;
        let mut app: Vec<_> = exe.as_os_str().encode_wide().collect();
        ensure!(
            !app.contains(&0) && !app.contains(&34) && app.len() < 260,
            "无效程序路径"
        );
        // No shell. Arguments are prevalidated individual ASCII tokens, not command text.
        let mut command: Vec<u16> = [34]
            .into_iter()
            .chain(app.iter().copied())
            .chain([34])
            .collect();
        for arg in args {
            command.push(32);
            command.extend(arg.encode_utf16());
        }
        command.push(0);
        app.push(0);
        let cwd: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
        let env = environment(linked)?;
        let job = own(unsafe { CreateJobObjectW(null(), null()) })?;
        let raw = job.as_raw_handle();
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ensure!(
            unsafe {
                SetInformationJobObject(
                    raw,
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    size_of_val(&limits) as u32,
                )
            } != 0,
            "无法配置进程树回收"
        );
        let mut attrs = job_startup(&raw)?;
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                ..Default::default()
            },
            lpAttributeList: attrs.0.as_mut_ptr().cast(),
        };
        let mut pi = PROCESS_INFORMATION::default();
        // Pointers refer to live, NUL-terminated storage. No inheritable handles.
        ensure!(
            unsafe {
                CreateProcessW(
                    app.as_ptr(),
                    command.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT
                        | CREATE_SUSPENDED
                        | CREATE_NO_WINDOW
                        | CREATE_UNICODE_ENVIRONMENT,
                    env.as_ptr().cast(),
                    cwd.as_ptr(),
                    std::ptr::from_ref(&startup).cast(),
                    &mut pi,
                )
            } != 0,
            "无法创建受管任务"
        );
        let process = own(pi.hProcess)?;
        let thread = own(pi.hThread)?;
        let mut assigned = 0;
        let mut image = vec![0u16; 32768];
        let mut len = image.len() as u32;
        let mut child = 0;
        unsafe {
            ensure!(
                IsProcessInJob(pi.hProcess, raw, &mut assigned) != 0
                    && assigned != 0
                    && pi.dwProcessId != 0
                    && ProcessIdToSessionId(pi.dwProcessId, &mut child) != 0
                    && child == site.session
                    && identity(pi.hProcess, child)? == site.logon,
                "未确认分身进程归属"
            );
            ensure!(
                QueryFullProcessImageNameW(pi.hProcess, 0, image.as_mut_ptr(), &mut len) != 0
                    && image.get(..len as usize) == Some(&app[..app.len() - 1]),
                "启动映像已变化"
            );
        }
        Ok(Self {
            job: Some(job),
            process,
            thread,
            _pins: pins,
        })
    }
}

impl Process for Job {
    fn resume(&mut self) -> bool {
        unsafe { ResumeThread(self.thread.as_raw_handle()) == 1 }
    }
    fn stop(&mut self) -> bool {
        let Some(job) = &self.job else {
            return false;
        };
        if unsafe { TerminateJobObject(job.as_raw_handle(), 1) } == 0 {
            // Last-handle cleanup fences the tree; without a job handle there
            // is no further proof of release. Keep the durable marker.
            drop(self.job.take());
            return false;
        }
        true
    }
    fn exit(&self) -> Result<Option<u32>> {
        let Some(job) = &self.job else {
            anyhow::bail!("进程树回执未知")
        };
        let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        let mut size = 0;
        ensure!(
            unsafe {
                QueryInformationJobObject(
                    job.as_raw_handle(),
                    JobObjectBasicAccountingInformation,
                    std::ptr::from_mut(&mut accounting).cast(),
                    size_of_val(&accounting) as u32,
                    &mut size,
                )
            } != 0
                && size as usize == size_of_val(&accounting)
                && accounting.TotalProcesses > 0,
            "进程树状态未知"
        );
        if accounting.ActiveProcesses != 0 {
            return Ok(None);
        }
        let mut code = 0;
        let process = self.process.as_raw_handle();
        ensure!(
            unsafe {
                WaitForSingleObject(process, 0) == WAIT_OBJECT_0
                    && GetExitCodeProcess(process, &mut code) != 0
            },
            "进程退出未确认"
        );
        Ok(Some(code))
    }
}

fn environment(linked: bool) -> Result<Vec<u16>> {
    if !linked {
        return Ok(vec![0, 0]);
    }
    // Only ordinary child-session locations. Never inherit the controller's
    // environment, proxy variables, tokens or interpreter injection settings.
    let mut block = Vec::new();
    for key in [
        "ALLUSERSPROFILE",
        "APPDATA",
        "COMMONPROGRAMFILES",
        "COMSPEC",
        "HOMEDRIVE",
        "HOMEPATH",
        "LOCALAPPDATA",
        "NUMBER_OF_PROCESSORS",
        "OS",
        "PATH",
        "PATHEXT",
        "PROCESSOR_ARCHITECTURE",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMW6432",
        "PUBLIC",
        "SYSTEMDRIVE",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "WINDIR",
    ] {
        if let Some(value) = std::env::var_os(key) {
            block.extend(key.encode_utf16());
            block.push(61);
            block.extend(value.encode_wide());
            block.push(0);
        }
    }
    ensure!(!block.is_empty() && block.len() < 32767, "分身环境不可用");
    block.push(0);
    Ok(block)
}

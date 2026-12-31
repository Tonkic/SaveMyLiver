//! Local SCM only. Never kill a process or change service startup settings.
use super::super::restart::{self, Cycle};
use super::{
    Direction, Disconnected, Service, checked_sessions, idle, original_dir, registry::Receipt,
    system_dir, verify_runtime,
};
use anyhow::{Context, Result, ensure};
use std::{
    io,
    path::Path,
    ptr::null,
    thread,
    time::{Duration, Instant},
};
use windows::core::{PCWSTR, w};
use windows_sys::Win32::System::Services::*;

fn win(ok: i32) -> Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

impl Service {
    fn open(name: PCWSTR, rights: u32) -> Result<Self> {
        let scm = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
        ensure!(!scm.is_null(), "无法连接服务管理器");
        let scm = Service(scm);
        let handle = unsafe { OpenServiceW(scm.0, name.0, rights | SERVICE_QUERY_STATUS) };
        if handle.is_null() {
            return Err(io::Error::last_os_error()).context("无法取得服务权限");
        }
        Ok(Self(handle))
    }

    fn status(&self) -> Result<SERVICE_STATUS_PROCESS> {
        let mut state = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        win(unsafe {
            QueryServiceStatusEx(
                self.0,
                SC_STATUS_PROCESS_INFO,
                (&mut state as *mut SERVICE_STATUS_PROCESS).cast(),
                size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            )
        })
        .context("无法查询服务状态")?;
        Ok(state)
    }

    fn running(&self) -> Result<u32> {
        let state = self.status()?;
        ensure!(
            state.dwCurrentState == SERVICE_RUNNING && state.dwProcessId != 0,
            "服务未运行或正在切换"
        );
        Ok(state.dwProcessId)
    }

    fn wait(&self, goal: u32) -> Result<SERVICE_STATUS_PROCESS> {
        let start = Instant::now();
        loop {
            let state = self.status()?;
            if state.dwCurrentState == goal {
                return Ok(state);
            }
            let pending = if goal == SERVICE_RUNNING {
                SERVICE_START_PENDING
            } else {
                SERVICE_STOP_PENDING
            };
            ensure!(
                state.dwCurrentState == pending,
                "服务未到达预期状态（状态 {}，错误 {}）",
                state.dwCurrentState,
                state.dwWin32ExitCode
            );
            ensure!(
                start.elapsed() < Duration::from_secs(20),
                "服务状态确认超时，未强制结束进程"
            );
            thread::sleep(Duration::from_millis(200));
        }
    }

    fn has_redirector(&self) -> Result<bool> {
        // One aligned buffer for the array followed by service names. Reject overflow.
        let mut buffer = vec![ENUM_SERVICE_STATUSW::default(); 128];
        let mut needed = 0;
        let mut count = 0;
        win(unsafe {
            EnumDependentServicesW(
                self.0,
                SERVICE_ACTIVE,
                buffer.as_mut_ptr(),
                std::mem::size_of_val(buffer.as_slice()) as u32,
                &mut needed,
                &mut count,
            )
        })
        .context("无法核实运行中的依赖服务")?;
        if count == 0 {
            return Ok(false);
        }
        ensure!(
            count == 1 && !buffer[0].lpServiceName.is_null(),
            "存在其他运行中的依赖服务，不支持立即切换"
        );
        let name = unsafe { PCWSTR(buffer[0].lpServiceName).to_string() }?;
        ensure!(
            name.eq_ignore_ascii_case("UmRdpService"),
            "存在其他运行中的依赖服务，不支持立即切换"
        );
        Ok(true)
    }

    fn config(&self) -> Result<Config> {
        // QueryServiceConfigW returns at most 8 KiB, including its strings.
        let mut buf = [0usize; 8192 / size_of::<usize>()];
        let raw = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        let mut needed = 0;
        win(unsafe { QueryServiceConfigW(self.0, raw, 8192, &mut needed) })?;
        let cfg = unsafe { &*raw };
        ensure!(
            matches!(cfg.dwStartType, SERVICE_DEMAND_START | SERVICE_AUTO_START)
                && !cfg.lpBinaryPathName.is_null(),
            "无法确认服务可重新启动"
        );
        let mut dependencies = Vec::new();
        if !cfg.lpDependencies.is_null() {
            let offset = (cfg.lpDependencies as usize)
                .checked_sub(raw as usize)
                .context("无效的服务依赖")?;
            ensure!(
                offset >= size_of::<QUERY_SERVICE_CONFIGW>()
                    && offset < 8192
                    && offset.is_multiple_of(2),
                "无效的依赖地址"
            );
            // MULTI_SZ must end inside the SCM buffer, even if malformed.
            let tail = unsafe {
                std::slice::from_raw_parts(
                    buf.as_ptr().cast::<u16>().add(offset / 2),
                    (8192 - offset) / 2,
                )
            };
            dependencies = dependency_names(tail)?;
        }
        Ok(Config {
            start: cfg.dwStartType,
            image: unsafe { PCWSTR(cfg.lpBinaryPathName).to_string() }?,
            dependencies,
        })
    }
}

fn dependency_names(mut data: &[u16]) -> Result<Vec<String>> {
    let mut names = Vec::new();
    loop {
        let end = data
            .iter()
            .position(|c| *c == 0)
            .context("服务依赖列表不完整")?;
        if end == 0 {
            return Ok(names);
        }
        let name = String::from_utf16(&data[..end])?;
        ensure!(!name.starts_with('+'), "不支持服务组依赖");
        names.push(name);
        data = &data[end + 1..];
    }
}

#[derive(PartialEq, Eq)]
struct Config {
    start: u32,
    image: String,
    dependencies: Vec<String>,
}
impl Config {
    fn ready(&self) -> Result<()> {
        for name in &self.dependencies {
            let name = windows::core::HSTRING::from(name.as_str());
            let dep = Service::open(PCWSTR(name.as_ptr()), 0)?;
            ensure!(
                dep.status()?.dwCurrentState == SERVICE_RUNNING,
                "前置依赖未运行，不自动启动其他服务"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Running(u32),
    Stopping,
    Stopped,
    Starting,
}

pub(super) fn pid() -> Result<u32> {
    Service::open(w!("TermService"), 0)?.running()
}

struct Tracked {
    service: Service,
    config: Config,
    state: State,
}

impl Tracked {
    fn open(name: PCWSTR) -> Result<Self> {
        let service = Service::open(
            name,
            SERVICE_START | SERVICE_STOP | SERVICE_ENUMERATE_DEPENDENTS | SERVICE_QUERY_CONFIG,
        )?;
        let config = service.config()?;
        config.ready()?;
        let state = State::Running(service.running()?);
        Ok(Self {
            service,
            config,
            state,
        })
    }
    fn check(&self) -> Result<()> {
        ensure!(self.service.config()? == self.config, "服务启动配置已变化");
        self.config.ready()?;
        let status = self.service.status()?;
        ensure!(
            status.dwCurrentState == SERVICE_RUNNING
                && self.state == State::Running(status.dwProcessId)
                && status.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
            "服务进程已变化或不可停止"
        );
        Ok(())
    }
    fn stop(&mut self) -> Result<()> {
        self.check()?;
        ensure!(
            !self.service.has_redirector()?,
            "存在新的活动依赖，未停止服务"
        );
        let mut status = SERVICE_STATUS::default();
        win(unsafe { ControlService(self.service.0, SERVICE_CONTROL_STOP, &mut status) })?;
        self.state = State::Stopping;
        self.service.wait(SERVICE_STOPPED)?;
        self.state = State::Stopped;
        Ok(())
    }
    fn reconcile(&mut self) -> Result<()> {
        ensure!(self.service.config()? == self.config, "服务配置已发生更改");
        match self.state {
            State::Running(_) => return self.check(),
            State::Stopping => {
                self.service.wait(SERVICE_STOPPED)?;
            }
            State::Starting | State::Stopped => {
                // A late RUNNING response without a bound PID cannot authorize a STOP.
                ensure!(
                    self.service.status()?.dwCurrentState == SERVICE_STOPPED,
                    "无法核实服务实例，不重复控制"
                );
            }
        }
        self.state = State::Stopped;
        Ok(())
    }
    fn resume(&mut self) -> Result<()> {
        if matches!(self.state, State::Running(_)) {
            return self.check();
        }
        ensure!(
            self.state == State::Stopped
                && self.service.config()? == self.config
                && self.service.status()?.dwCurrentState == SERVICE_STOPPED,
            "服务已变化或尚未停止，未重复启动"
        );
        self.config.ready()?;
        win(unsafe { StartServiceW(self.service.0, 0, null()) })?;
        self.state = State::Starting;
        let status = self.service.wait(SERVICE_RUNNING)?;
        ensure!(status.dwProcessId != 0, "无法核实启动的服务进程");
        self.state = State::Running(status.dwProcessId);
        Ok(())
    }
}

pub(super) struct Controls {
    main: Tracked,
    redirect: Option<Tracked>,
}

impl Controls {
    pub(super) fn open() -> Result<Self> {
        let main = Tracked::open(w!("TermService"))?;
        let redirect = main
            .service
            .has_redirector()?
            .then(|| Tracked::open(w!("UmRdpService")))
            .transpose()?;
        let controls = Self { main, redirect };
        controls.check_original()?;
        Ok(controls)
    }

    pub(super) fn check_original(&self) -> Result<()> {
        self.main.check()?;
        ensure!(
            self.main.service.has_redirector()? == self.redirect.is_some(),
            "远程桌面服务的依赖已变化"
        );
        if let Some(dep) = &self.redirect {
            dep.check()?;
            ensure!(!dep.service.has_redirector()?, "重定向服务有活动依赖");
        }
        Ok(())
    }

    pub(super) fn apply(
        self,
        receipt: Receipt,
        action: Direction,
        root: &Path,
        sessions: &[Disconnected],
    ) -> Result<()> {
        restart::apply(&mut Switch {
            controls: self,
            receipt,
            action,
            root,
            sessions,
            target_started: false,
        })
    }
}

struct Switch<'a> {
    controls: Controls,
    receipt: Receipt,
    action: Direction,
    root: &'a Path,
    sessions: &'a [Disconnected],
    target_started: bool,
}

impl Switch<'_> {
    fn guard(&self) -> Result<()> {
        self.receipt.verify()?;
        ensure!(
            checked_sessions(self.root)? == self.sessions,
            "用户会话已变化，请核对"
        );
        Ok(())
    }
    fn stop_pair(&mut self) -> Result<()> {
        self.guard()?;
        self.controls.main.check()?;
        if let Some(dep) = &mut self.controls.redirect
            && matches!(dep.state, State::Running(_))
        {
            ensure!(
                self.controls.main.service.has_redirector()?,
                "依赖关系已变化"
            );
            dep.stop().context("停止 UmRdpService 失败")?;
        }
        self.guard()?;
        self.controls.main.stop().context("停止 TermService 失败")
    }
    fn resume_main(&mut self) -> Result<()> {
        // WTS may not be available while TermService is down. Do not use it
        // to decide whether to bring our own stopped service back up.
        idle(self.root)?;
        self.receipt.verify()?;
        self.controls
            .main
            .resume()
            .context("启动或核实 TermService 失败")
    }
    fn resume_dependent(&mut self) -> Result<()> {
        self.guard()?;
        self.controls.main.check()?;
        if let Some(dep) = &mut self.controls.redirect {
            dep.resume().context("恢复 UmRdpService 失败")?;
        }
        Ok(())
    }
    fn verify(&self, wrapper: bool) -> Result<()> {
        self.guard()?;
        self.controls.check_original()?;
        verify_runtime(
            wrapper,
            &original_dir()?.join("rdpwrap.dll"),
            &system_dir()?.join("termsrv.dll"),
        )?;
        self.controls.check_original()?;
        self.receipt.verify()
    }
}

impl Cycle for Switch<'_> {
    fn stop_original(&mut self) -> Result<()> {
        self.stop_pair()
    }
    fn start_target(&mut self) -> Result<()> {
        self.resume_main()?;
        self.target_started = true;
        self.resume_dependent()
    }
    fn verify_target(&mut self) -> Result<()> {
        self.verify(self.action == Direction::Restore)
    }
    fn revert_config(&mut self) -> Result<()> {
        idle(self.root)?;
        self.receipt.verify()?;
        self.controls.main.reconcile()?;
        if let Some(dep) = &mut self.controls.redirect {
            dep.reconcile()?;
        }
        // Do not rewrite the provider under a running target if a new session,
        // external dependency, or an uncertain SCM outcome blocks a safe stop.
        if self.target_started {
            self.stop_pair()?;
        }
        idle(self.root)?;
        self.receipt.revert()
    }
    fn recover_original(&mut self) -> Result<()> {
        self.resume_main()?;
        self.resume_dependent()
    }
    fn verify_original(&mut self) -> Result<()> {
        self.verify(self.action == Direction::Native)
    }
    fn finish(&mut self) -> Result<()> {
        self.guard()?;
        self.controls.check_original()?;
        self.receipt.finish()
    }
}

#[cfg(test)]
#[test]
fn prerequisites_are_bounded_and_include_every_entry() {
    let encoded = |s: &str| s.encode_utf16().collect::<Vec<_>>();
    assert_eq!(
        dependency_names(&encoded("First\0Second\0\0")).unwrap(),
        ["First", "Second"]
    );
    for malformed in ["", "First", "First\0", "First\0+group\0\0"] {
        assert!(dependency_names(&encoded(malformed)).is_err());
    }
}

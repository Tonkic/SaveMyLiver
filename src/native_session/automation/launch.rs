//! Open the consent UI, not the manager or a game. The viewer already owns an STA.
use anyhow::{Context, Result, ensure};
use std::path::Path;
use windows::{
    Win32::{
        Foundation::VARIANT_FALSE,
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            TaskScheduler::*,
            Variant::VARIANT,
        },
    },
    core::{BSTR, Interface},
};

// Check before registration and again before RunEx. Cleanup must also run after
// a stale-session error or a lost RunEx response. Neither implies permission to retry.
fn once(
    check: impl Fn() -> Result<()>,
    register: impl FnOnce() -> Result<()>,
    launch: impl FnOnce() -> Result<()>,
    remove: impl FnOnce() -> Result<()>,
) -> Result<()> {
    check()?;
    register()?;
    let result = check().and_then(|_| launch());
    remove().context("未确认临时授权任务已删除，请检查 Windows 任务计划程序")?;
    result
}

pub(super) fn request(id: u32, exe: &Path, check: impl Fn() -> Result<()>) -> Result<()> {
    let session = i32::try_from(id)?;
    let path = exe.to_str().context("安装路径无效")?;
    ensure!(
        session > 0 && !path.contains(['%', '\0', '"']) && exe.is_absolute(),
        "分身或安装路径无效"
    );
    let name =
        BSTR::from(format!("SaveMyLiver-Consent-{}", uuid::Uuid::new_v4().simple()).as_str());
    let empty = VARIANT::default();
    // SAFETY: COM has been initialized in the viewer thread. No triggers or
    // credentials are registered. Only the current interactive user at LUA.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(&empty, &empty, &empty, &empty)?;
        let folder = service.GetFolder(&BSTR::from("\\"))?;
        let task = service.NewTask(0)?;
        let principal = task.Principal()?;
        principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
        principal.SetRunLevel(TASK_RUNLEVEL_LUA)?;
        let settings = task.Settings()?;
        settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
        settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
        let exec: IExecAction = task.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
        exec.SetPath(&BSTR::from(path))?;
        exec.SetWorkingDirectory(&BSTR::from(
            exe.parent()
                .and_then(Path::to_str)
                .context("无效的安装目录")?,
        ))?;
        exec.SetArguments(&BSTR::from("native-automation-agent"))?;
        let registered = std::cell::OnceCell::new();
        once(
            check,
            || {
                let entry = folder.RegisterTaskDefinition(
                    &name,
                    &task,
                    TASK_CREATE.0,
                    &empty,
                    &empty,
                    TASK_LOGON_INTERACTIVE_TOKEN,
                    &empty,
                )?;
                let _ = registered.set(entry);
                Ok(())
            },
            || {
                let entry = registered.get().context("未找到临时授权任务")?;
                let _running =
                    entry.RunEx(&empty, TASK_RUN_USE_SESSION_ID.0, session, &BSTR::new())?;
                Ok(())
            },
            || {
                folder.DeleteTask(&name, 0)?;
                Ok(())
            },
        )
    }
}

#[test]
fn consent_request_rechecks_and_cleans_up_without_replay() {
    use std::cell::Cell;
    for stale in [true, false] {
        let checks = Cell::new(0);
        let sent = Cell::new(0);
        let cleaned = Cell::new(false);
        let result = once(
            || {
                checks.set(checks.get() + 1);
                ensure!(!stale || checks.get() == 1, "changed");
                Ok(())
            },
            || Ok(()),
            || {
                sent.set(sent.get() + 1);
                anyhow::bail!("unknown")
            },
            || {
                cleaned.set(true);
                Ok(())
            },
        );
        assert!(result.is_err() && cleaned.get());
        assert_eq!(sent.get(), i32::from(!stale));
    }
}

#[test]
fn refused_or_unconfirmed_consent_request_is_not_success() {
    assert!(
        once(
            || anyhow::bail!("stop"),
            || panic!(),
            || panic!(),
            || panic!()
        )
        .is_err()
    );
    assert!(
        once(
            || Ok(()),
            || anyhow::bail!("not registered"),
            || panic!(),
            || panic!()
        )
        .is_err()
    );
    assert!(
        once(
            || Ok(()),
            || Ok(()),
            || Ok(()),
            || anyhow::bail!("not deleted")
        )
        .is_err()
    );
    assert!(once(|| Ok(()), || Ok(()), || Ok(()), || Ok(())).is_ok());
}

//! Own the close → identity check → reopen ordering. A new reference is not a new target.
use super::commands;
#[cfg(test)]
use crate::frames::Transport;
use crate::{
    binding::identity,
    channel::channel_ready,
    dispatch::direct_guard,
    frames::{self, Target},
    queue::Access,
    yomori::Local,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs::File, path::Path};

pub(super) fn verify_return(api: &Local, target: &Target) -> Result<()> {
    let windows = api.windows(&target.channel_id, target.process_exe.as_deref())?;
    rebound_ref(target, &windows)?;
    Ok(())
}

// Keep the control sequence here. Transport must never choose or rebind a window.
#[cfg(any(windows, test))]
trait RetiredCapture {
    fn original(&self) -> &Target;
    fn windows(&self) -> Result<Value>;
    fn resume(self, window_ref: Option<String>) -> Result<()>;
}

#[cfg(windows)]
impl RetiredCapture for frames::Retired<'_, '_> {
    fn original(&self) -> &Target {
        self.binding().1
    }

    fn windows(&self) -> Result<Value> {
        let (api, target) = self.binding();
        api.windows(&target.channel_id, target.process_exe.as_deref())
    }

    fn resume(self, window_ref: Option<String>) -> Result<()> {
        self.reopen(window_ref)
    }
}

#[cfg(any(windows, test))]
fn restart_capture<R: RetiredCapture>(retire: impl FnOnce() -> Result<Option<R>>) -> Result<()> {
    let Some(retired) = retire()? else {
        return Ok(());
    };
    let window_ref = verified_window_ref(retired.original(), || retired.windows())?;
    retired.resume(window_ref)
}

impl frames::Source<'_> {
    pub(super) fn reopen_after_input(&mut self) -> Result<()> {
        #[cfg(windows)]
        restart_capture(move || self.retire_after_input())?;
        Ok(())
    }
}

pub(super) fn check_activation(reply: &Value) -> Result<()> {
    let confirmed = match reply.get("status") {
        Some(status) => match status.as_str() {
            Some("already_foreground" | "foreground") => true,
            Some("activated") => reply.get("dispatched").is_none_or(|v| v == true),
            _ => false,
        },
        None => reply["foreground"] == true,
    };
    ensure!(
        confirmed
            && reply["error"].is_null()
            && ["ok", "success", "foreground"]
                .iter()
                .all(|key| reply.get(*key).is_none_or(|v| v == true)),
        "window activation unconfirmed"
    );
    Ok(())
}

// Commands enumeration rotates references. Validate the snapshot, but send only the original pin.
pub(super) fn check_pinned_window(t: &Target, list: &Value, foreground: bool) -> Result<()> {
    let (row, listed) = unique_window(t, list)?;
    let id = identity(row)?;
    ensure!(
        t.window_ref
            .as_deref()
            .is_some_and(commands::valid_reference)
            && commands::valid_reference(listed)
            && list.get("partial").is_none_or(|v| v == false)
            && ["channelId", "channel_id"].iter().all(|k| list
                .get(*k)
                .is_none_or(|v| v.as_str() == Some(t.channel_id.as_str())))
            && t.window_identity.as_ref() == Some(&id)
            && (!foreground
                || (row["foreground"] == true && row.get("input_ready").is_none_or(|v| v == true))),
        "unconfirmed pinned window; check target and original reference"
    );
    Ok(())
}

pub(super) fn direct_access(
    root: &Path,
    api: &Local,
    t: &Target,
    args: &Value,
    v2: Option<&crate::yomori::Protocol>,
) -> Result<(File, std::path::PathBuf)> {
    with_direct_access(root, api, t, args, || {
        let Some(proto) = v2 else {
            return Ok(());
        };
        if proto.input_commands
            && let Some(exe) = t.process_exe.as_deref()
        {
            ensure!(proto.window_v2, "missing v2 window binding");
            return check_pinned_window(t, &api.windows(&t.channel_id, Some(exe))?, false);
        }
        verify_input_target(api, t, proto)
    })
}

pub(super) fn motion_access(
    root: &Path,
    api: &Local,
    t: &Target,
    args: &Value,
    proto: &crate::yomori::Protocol,
) -> Result<(File, std::path::PathBuf)> {
    let permit = direct_access(root, api, t, args, Some(proto))?;
    if proto.window_v2
        && let Some(exe) = t.process_exe.as_deref()
    {
        check_activation(&api.activate_window(&t.channel_id, exe, t.window_ref.as_deref())?)?;
        if proto.input_commands {
            check_pinned_window(t, &api.windows(&t.channel_id, Some(exe))?, true)?;
        }
    }
    Ok(permit)
}

fn with_direct_access(
    root: &Path,
    api: &Local,
    t: &Target,
    args: &Value,
    verify: impl FnOnce() -> Result<()>,
) -> Result<(File, std::path::PathBuf)> {
    let access = Access::Input {
        allow_parallel: args.get("allow_busy_queue").is_none_or(|v| v == true),
    };
    direct_guard(root, &t.channel_id, args["force"] == true, || {
        channel_ready(api, &t.channel_id, access)?;
        verify()
    })
}

pub(super) fn verify_input_target(
    api: &Local,
    t: &Target,
    proto: &crate::yomori::Protocol,
) -> Result<()> {
    if let Some(exe) = t.process_exe.as_deref() {
        ensure!(
            proto.window_v2 && t.window_ref.is_some(),
            "missing v2 window binding"
        );
        checked_window_ref(t, &api.windows(&t.channel_id, Some(exe))?, false)?;
    }
    Ok(())
}

fn unique_window<'a>(t: &Target, list: &'a Value) -> Result<(&'a Value, &'a str)> {
    let exe = t.process_exe.as_deref().context("missing process")?;
    let mut rows = list["windows"]
        .as_array()
        .context("missing window list")?
        .iter()
        .filter(|r| {
            r["visible"] == true
                && r["process_exe"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(exe))
        });
    let row = rows.next().context("window disappeared")?;
    let key = row["window_ref"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("missing window reference")?;
    let [x, y] = t.client_origin;
    let [w, h] = t.size;
    ensure!(
        rows.next().is_none()
            && row["client_bounds"]
                == json!([
                    x,
                    y,
                    u64::from(x) + u64::from(w),
                    u64::from(y) + u64::from(h)
                ]),
        "ambiguous or changed window"
    );
    Ok((row, key))
}

pub(super) fn checked_window_ref(t: &Target, list: &Value, after: bool) -> Result<String> {
    let (row, key) = unique_window(t, list)?;
    let id = identity(row)?;
    let same_ref = t.window_ref.as_deref() == Some(key);
    ensure!(
        (if after {
            row["foreground"] == true
        } else {
            same_ref
        }) && t
            .window_identity
            .as_ref()
            .is_some_and(|old| old.same_window(&id, same_ref)),
        "ambiguous or changed window"
    );
    Ok(key.to_owned())
}

pub(super) fn rebound_ref(t: &Target, list: &Value) -> Result<String> {
    checked_window_ref(t, list, true)
}

fn verified_window_ref(
    t: &Target,
    windows: impl FnOnce() -> Result<Value>,
) -> Result<Option<String>> {
    if t.window_ref.is_some() && t.process_exe.is_some() {
        return rebound_ref(t, &windows()?).map(Some);
    }
    Ok(t.window_ref.clone())
}

pub(super) fn after_input(api: &Local, t: &Target) -> Result<Target> {
    let mut next = t.clone();
    next.window_ref =
        verified_window_ref(t, || api.windows(&t.channel_id, t.process_exe.as_deref()))?;
    Ok(next)
}

#[test]
fn post_input_rebind_requires_unchanged_identity_and_unique_foreground() {
    let mut row = json!({"window_ref":"fresh","process_exe":"demo.exe","pid":42,"visible":true,"foreground":true,"client_bounds":[10,20,810,620]});
    let mut target = Target {
        alias: "test".into(),
        channel_id: "test".into(),
        process_exe: Some("demo.exe".into()),
        adapter_luid: None,
        size: [800, 600],
        client_origin: [10, 20],
        transport: Transport::D3d11,
        approved: Default::default(),
        window_ref: Some("old".into()),
        window_identity: Some(identity(&row).unwrap()),
    };
    // A fresh reference is allowed after input, never before activation.
    assert!(checked_window_ref(&target, &json!({"windows":[row]}), false).is_err());
    let mut initial = row.clone();
    initial["window_ref"] = json!("old");
    initial["foreground"] = json!(false);
    assert!(checked_window_ref(&target, &json!({"windows":[initial]}), false).is_ok());
    assert!(rebound_ref(&target, &json!({"windows":[initial]})).is_err());
    initial["process_exe"] = json!("another.exe");
    assert!(checked_window_ref(&target, &json!({"windows":[initial]}), false).is_err());
    assert_eq!(
        rebound_ref(&target, &json!({"windows":[row]})).unwrap(),
        "fresh"
    );
    assert!(rebound_ref(&target, &json!({"windows":[row,row]})).is_err());
    for (key, value) in [
        ("pid", json!(43)),
        ("foreground", json!(false)),
        ("client_bounds", json!([10, 20, 811, 620])),
    ] {
        let mut changed = row.clone();
        changed[key] = value;
        assert!(rebound_ref(&target, &json!({"windows":[changed]})).is_err());
    }
    row["pid"] = Value::Null;
    target.window_identity = Some(identity(&row).unwrap());
    assert!(rebound_ref(&target, &json!({"windows":[row]})).is_err());
    target.window_ref = None;
    assert_eq!(
        verified_window_ref(&target, || panic!("no reference to rebind")).unwrap(),
        None
    );
    target.process_exe = None;
    assert_eq!(
        verified_window_ref(&target, || panic!("channel is not a window")).unwrap(),
        None
    );
}

#[test]
fn post_input_lifecycle_stops_at_first_failure() {
    use std::cell::RefCell;

    struct Retired<'a> {
        target: &'a Target,
        calls: &'a RefCell<Vec<&'static str>>,
        failure: &'static str,
    }
    impl RetiredCapture for Retired<'_> {
        fn original(&self) -> &Target {
            self.target
        }
        fn windows(&self) -> Result<Value> {
            self.calls.borrow_mut().push("list");
            ensure!(self.failure != "list", "list failed");
            Ok(
                json!({"windows":[{"window_ref":"fresh","process_exe":"demo.exe",
                "pid":42,"visible":true,"foreground": self.failure != "identity",
                "client_bounds":[10,20,810,620]}]}),
            )
        }
        fn resume(self, window_ref: Option<String>) -> Result<()> {
            self.calls.borrow_mut().push("open");
            assert_eq!(window_ref.as_deref(), Some("fresh"));
            ensure!(self.failure != "open", "open failed");
            Ok(())
        }
    }
    let target = Target {
        alias: "test".into(),
        channel_id: "test".into(),
        process_exe: Some("demo.exe".into()),
        adapter_luid: None,
        size: [800, 600],
        client_origin: [10, 20],
        transport: Transport::D3d11,
        approved: Default::default(),
        window_ref: Some("old".into()),
        window_identity: Some(identity(&json!({"pid":42})).unwrap()),
    };
    for (failure, expected, success) in [
        ("legacy", &[][..], true),
        ("close", &["close"][..], false),
        ("list", &["close", "list"][..], false),
        ("identity", &["close", "list"][..], false),
        ("open", &["close", "list", "open"][..], false),
        ("none", &["close", "list", "open"][..], true),
    ] {
        let calls = RefCell::new(Vec::new());
        let result = restart_capture(|| {
            if failure == "legacy" {
                return Ok(None);
            }
            calls.borrow_mut().push("close");
            ensure!(failure != "close", "unconfirmed close");
            Ok(Some(Retired {
                target: &target,
                calls: &calls,
                failure,
            }))
        });
        assert_eq!(calls.into_inner(), expected, "{failure}");
        assert_eq!(result.is_ok(), success, "{failure}");
        if let Err(error) = result {
            let mut out = json!({"trace":["click"],"rewards_verified":false});
            super::handoff::capture_handoff(&mut out, error);
            assert_eq!(out["reason"], "post_input_capture_failed");
            assert_eq!(out["trace"], json!(["click"]));
            assert_eq!(out["input_dispatched"], true);
        }
    }
}

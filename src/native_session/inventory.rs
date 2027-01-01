//! A single typed, bounded reply. Never expose a remote window reference or title.
use super::policy::Child;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) const MAX_BYTES: usize = 64 * 1024;
pub(super) const MAX_WINDOWS: usize = 128;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Window {
    pub process_exe: String,
    pub pid: u32,
    pub size: [u32; 2],
    pub foreground: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inventory {
    pub session_id: u32,
    pub windows: Vec<Window>,
}

pub(super) fn check_name(name: &str) -> Result<()> {
    crate::local_paths::validate_exe_name(name)?;
    ensure!(
        name.len() <= 260 && !name.chars().any(char::is_control),
        "invalid process name"
    );
    Ok(())
}

pub(super) fn station(name: &str) -> bool {
    name.split_once('#').is_some_and(|(id, suffix)| {
        id.len() >= 16
            && id.bytes().all(|b| b.is_ascii_hexdigit())
            && !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_digit())
    })
}

// A UI click belongs to the session shown when it was pressed. Never open
// the pipe for a different child, even if it is now the only active session.
pub(super) fn inspect_bound(
    expected: u32,
    active: impl FnMut() -> Result<Child>,
    receive: impl FnOnce(u32) -> Result<Vec<u8>>,
) -> Result<Value> {
    inspect(None, active, |id| {
        ensure!(id == expected, "分身已变化，请刷新状态");
        receive(id)
    })
}

pub(super) fn inspect(
    filter: Option<&str>,
    mut active: impl FnMut() -> Result<Child>,
    receive: impl FnOnce(u32) -> Result<Vec<u8>>,
) -> Result<Value> {
    if let Some(name) = filter {
        check_name(name)?;
    }
    let Child::Active(id) = active()? else {
        anyhow::bail!("请先在本机打开原生分身");
    };
    ensure!(id != 0 && id != u32::MAX, "invalid child session");
    let bytes = receive(id)?;
    ensure!(bytes.len() <= MAX_BYTES, "native reply too large");
    let mut reply: Inventory = serde_json::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("invalid native window reply"))?;
    ensure!(
        reply.session_id == id && reply.windows.len() <= MAX_WINDOWS,
        "unexpected window inventory"
    );
    for row in &reply.windows {
        check_name(&row.process_exe)?;
        ensure!(
            row.pid > 0 && row.size.iter().all(|n| (1..=65535).contains(n)),
            "invalid native window"
        );
    }
    if let Some(name) = filter {
        reply
            .windows
            .retain(|row| row.process_exe.eq_ignore_ascii_case(name));
    }
    ensure!(
        active()? == Child::Active(id),
        "子会话已变化，窗口清单已丢弃"
    );
    let mut out = Child::Active(id).report(true);
    out["windows"] = json!(reply.windows);
    out["capabilities"]["window_list"] = json!(true);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Child::*;

    fn sample() -> Value {
        json!({"session_id":3,"windows":[{"pid":31,"process_exe":"demo.exe","size":[800,600],"foreground":true}]})
    }

    #[test]
    fn station_shape_is_a_guard_not_a_session_id() {
        assert!(station("0123456789abcdef#12"));
        for name in [
            "Console",
            "RDP-Tcp#2",
            "0123456789abcdef#",
            "0123456789abcdef#1a",
            "#0",
        ] {
            assert!(!station(name));
        }
    }

    #[test]
    fn home_request_never_queries_a_replacement_session() {
        assert!(inspect_bound(3, || Ok(Active(4)), |_| panic!("opened the wrong pipe")).is_err());
        let out = inspect_bound(
            3,
            || Ok(Active(3)),
            |_| Ok(sample().to_string().into_bytes()),
        )
        .unwrap();
        assert_eq!(out["windows"][0]["process_exe"], "demo.exe");
        assert_eq!(out["input_authorized"], false);
    }

    #[test]
    fn disconnected_or_replaced_child_cannot_supply_windows() {
        for state in [
            Absent,
            Busy(3),
            Disconnected(3),
            Active(0),
            Active(u32::MAX),
        ] {
            assert!(inspect(None, || Ok(state), |_| panic!("unexpected pipe")).is_err());
        }
        let mut states = [Active(3), Active(4)].into_iter();
        assert!(
            inspect(
                None,
                || Ok(states.next().unwrap()),
                |_| Ok(sample().to_string().into_bytes())
            )
            .is_err()
        );
        assert!(
            inspect(
                None,
                || Ok(Active(4)),
                |_| Ok(sample().to_string().into_bytes())
            )
            .is_err()
        );
    }

    #[test]
    fn reject_oversize_and_unexpected_data_even_if_filtered() {
        for (key, value) in [
            ("title", json!("private")),
            ("process_exe", json!("C:\\test.exe")),
            ("pid", json!(0)),
            ("size", json!([0, 2])),
        ] {
            let mut reply = sample();
            reply["windows"][0][key] = value;
            assert!(
                inspect(
                    Some("other.exe"),
                    || Ok(Active(3)),
                    |_| Ok(reply.to_string().into_bytes())
                )
                .is_err()
            );
        }
        assert!(inspect(None, || Ok(Active(3)), |_| Ok(vec![0; MAX_BYTES + 1])).is_err());
        let mut reply = sample();
        reply["windows"] = json!(vec![reply["windows"][0].clone(); MAX_WINDOWS + 1]);
        assert!(
            inspect(
                None,
                || Ok(Active(3)),
                |_| Ok(reply.to_string().into_bytes())
            )
            .is_err()
        );
    }

    #[test]
    fn filter_is_local_and_does_not_authorize_input() {
        for (name, count) in [(None, 1), (Some("Demo.EXE"), 1), (Some("other.exe"), 0)] {
            let out = inspect(
                name,
                || Ok(Active(3)),
                |id| {
                    assert_eq!(id, 3);
                    Ok(sample().to_string().into_bytes())
                },
            )
            .unwrap();
            assert_eq!(out["windows"].as_array().unwrap().len(), count);
            assert_eq!(out["input_authorized"], false);
            assert_eq!(out["capabilities"]["window_input"], false);
            assert!(out.get("channel_id").is_none());
        }
    }
}

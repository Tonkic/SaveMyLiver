//! Windows child sessions are not Yomori channels. No frame or input is implied.
use anyhow::Result;
use serde_json::Value;

#[cfg(windows)]
mod agent;
#[cfg(any(windows, test))]
mod automation;
#[cfg(any(windows, test))]
mod environment;
#[cfg(any(windows, test))]
mod inventory;
#[cfg(windows)]
mod pipe;
#[cfg(any(windows, test))]
mod transition;
#[cfg(windows)]
pub(crate) use agent::{in_child, offer_agent, serve};
#[cfg(windows)]
pub(crate) use automation::{AutomationGrant, agent_request, discover_runtime, offer_automation};
#[cfg(windows)]
pub(crate) use policy::child_id;
#[cfg(windows)]
pub(crate) use transition::{Activation, Direction, check_runtime, request as request_transition};

#[cfg(windows)]
pub(crate) fn windows(filter: Option<&str>) -> Result<Value> {
    inventory::inspect(filter, host::active, pipe::receive)
}

#[cfg(windows)]
pub(crate) fn windows_for(id: u32) -> Result<Value> {
    inventory::inspect_bound(id, host::active, pipe::receive)
}

#[cfg(not(windows))]
pub(crate) fn windows(_filter: Option<&str>) -> Result<Value> {
    anyhow::bail!("native windows require Windows")
}

#[cfg(windows)]
mod host;
#[cfg(windows)]
mod rdp;
#[cfg(windows)]
pub(crate) use host::{launch, run, status};

#[cfg(not(windows))]
pub(crate) fn status() -> Result<Value> {
    Ok(serde_json::json!({"backend":"native", "state":"unsupported", "input_authorized":false}))
}

#[cfg(any(windows, test))]
mod policy {
    use super::*;
    use anyhow::ensure;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Child {
        Absent,
        Disconnected(u32),
        Active(u32),
        Busy(u32),
    }

    pub(crate) fn child_id(query: std::io::Result<u32>) -> Result<Option<u32>> {
        match query {
            Ok(u32::MAX) => Ok(None),
            Err(e) if e.raw_os_error() == Some(1168) => Ok(None), // ERROR_NOT_FOUND
            Ok(0) => anyhow::bail!("Windows 返回了无效的子会话编号"),
            Ok(id) => Ok(Some(id)),
            Err(e) => Err(e.into()),
        }
    }

    impl Child {
        pub(super) fn report(self, enabled: bool) -> Value {
            let (state, id) = match self {
                Self::Absent => ("absent", None),
                Self::Disconnected(id) => ("disconnected", Some(id)),
                Self::Active(id) => ("active", Some(id)),
                Self::Busy(id) => ("busy", Some(id)),
            };
            serde_json::json!({"backend":"native", "enabled":enabled, "state":state,
                "session_id":id, "input_authorized":false,
                "capabilities":{"d3d11":false,"window_input":false,"move_relative":false,"scripts":false}})
        }

        pub(super) fn check_start(self, enabled: bool, current: Self) -> Result<()> {
            ensure!(enabled, "尚未启用 Windows 子会话");
            ensure!(
                matches!(self, Self::Absent | Self::Disconnected(_)),
                "已有活动或正在切换的子会话，请在原窗口处理"
            );
            ensure!(self == current, "子会话已变化，未连接");
            Ok(())
        }

        // The RDP transport may be up before Windows has completed logon.
        pub(super) fn verify(self, current: Self) -> Result<Option<u32>> {
            match (self, current) {
                (Self::Absent, Self::Active(id)) => Ok(Some(id)),
                (Self::Disconnected(old), Self::Active(id)) if old == id => Ok(Some(id)),
                (Self::Absent, Self::Absent | Self::Busy(_)) => Ok(None),
                (Self::Disconnected(old), Self::Busy(id) | Self::Disconnected(id)) if old == id => {
                    Ok(None)
                }
                _ => anyhow::bail!("子会话编号或连接状态不符"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::policy::{Child::*, child_id};
    use std::io::Error;

    #[test]
    fn failed_lookup_is_not_an_empty_desktop() {
        assert_eq!(child_id(Ok(u32::MAX)).unwrap(), None);
        assert_eq!(child_id(Err(Error::from_raw_os_error(1168))).unwrap(), None);
        assert_eq!(child_id(Ok(2)).unwrap(), Some(2));
        assert!(child_id(Ok(0)).is_err());
        assert!(child_id(Err(Error::from_raw_os_error(5))).is_err());
    }

    #[test]
    fn start_only_with_unchanged_confirmed_target() {
        for initial in [Absent, Disconnected(2), Active(2), Busy(2)] {
            assert!(initial.check_start(false, initial).is_err());
            for current in [Absent, Disconnected(2), Disconnected(3), Active(2), Busy(2)] {
                assert_eq!(
                    initial.check_start(true, current).is_ok(),
                    initial == current && matches!(initial, Absent | Disconnected(2))
                );
            }
        }
        assert_eq!(Absent.verify(Active(3)).unwrap(), Some(3));
        assert_eq!(Disconnected(2).verify(Active(2)).unwrap(), Some(2));
        assert!(Disconnected(2).verify(Active(3)).is_err());
        assert!(Disconnected(2).verify(Busy(3)).is_err());
        assert_eq!(Disconnected(2).verify(Busy(2)).unwrap(), None);
        assert_eq!(Absent.verify(Busy(3)).unwrap(), None);
        assert_eq!(Absent.verify(Absent).unwrap(), None);
    }

    #[test]
    fn native_status_is_not_an_input_channel() {
        let report = Active(2).report(true);
        assert_eq!(report["input_authorized"], false);
        assert_eq!(report["capabilities"]["d3d11"], false);
        assert!(report.get("channel_id").is_none());
    }
}

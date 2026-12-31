//! Narrow, reversible handoff of an existing installation, not an installer.
//! No path, command or registry name can be supplied by a client or a backup.
use anyhow::{Result, ensure};

#[cfg(windows)]
mod registry;
mod restart;
#[cfg(windows)]
mod windows_host;
#[cfg(windows)]
pub(crate) use windows_host::{check_runtime, request};
#[cfg(windows)]
pub(super) fn phase() -> Result<Phase> {
    registry::phase()
}

const ORIGINAL: &str = r"%ProgramFiles%\RDP Wrapper\rdpwrap.dll";
const NATIVE: &str = r"%SystemRoot%\System32\termsrv.dll";
const PREFIX: &[u8] = b"SML1:REG_EXPAND_SZ:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Native,
    Restore,
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Activation {
    #[default]
    Service,
    Reboot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Original,
    BackedUp,
    Review,
    Restart,
    Conflict,
    Unmanaged,
}

#[derive(Clone, PartialEq, Eq)]
struct Profile {
    // Recognized REG_EXPAND_SZ templates only. Other configurations never enter a write.
    setting: Option<Direction>,
    backup: Option<Vec<u8>>,
    pending: bool,
}

fn encode(digest: &[u8; 32]) -> Vec<u8> {
    [PREFIX, ORIGINAL.as_bytes(), b"\0", digest.as_slice()].concat()
}

impl Profile {
    fn phase(&self) -> Phase {
        if self.pending {
            return Phase::Restart;
        }
        match (self.setting, &self.backup) {
            (Some(Direction::Restore), None) => Phase::Original,
            (Some(Direction::Native), Some(bytes))
                if bytes.len() == PREFIX.len() + ORIGINAL.len() + 1 + 32
                    && bytes.starts_with(&[PREFIX, ORIGINAL.as_bytes(), b"\0"].concat()) =>
            {
                Phase::BackedUp
            }
            (_, Some(_)) => Phase::Conflict,
            _ => Phase::Unmanaged,
        }
    }

    fn next(&self, action: Direction, digest: &[u8; 32]) -> Result<Self> {
        let saved = encode(digest);
        let backup = match (self.phase(), action) {
            (Phase::Original, Direction::Native) => Some(saved),
            (Phase::BackedUp, Direction::Restore) => {
                ensure!(
                    self.backup.as_ref() == Some(&saved),
                    "原组件或配置文件已变化，不能按旧备份恢复。请由管理员核对。"
                );
                None
            }
            (Phase::Restart, _) => anyhow::bail!("上次切换仍待重启，请先重启 Windows"),
            _ => anyhow::bail!("当前配置与所选方向不符或备份无效，未切换"),
        };
        Ok(Self {
            setting: Some(action),
            backup,
            pending: true,
        })
    }
}

impl Phase {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::BackedUp => "backed_up",
            Self::Restart => "restart_required",
            Self::Review => "review_required",
            Self::Conflict => "conflict",
            Self::Unmanaged => "unmanaged",
        }
    }

    pub(super) fn allow_open(self) -> Result<()> {
        ensure!(
            self != Self::Review,
            "上次服务切换未确认，请在本机核对服务和配置，不要重复提交"
        );
        ensure!(
            self != Self::Restart,
            "环境配置已保存，请先重启 Windows，再检查桌面分身"
        );
        ensure!(
            self != Self::Conflict,
            "分身环境与备份不一致，请先由管理员核对"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn original() -> Profile {
        Profile {
            setting: Some(Direction::Restore),
            backup: None,
            pending: false,
        }
    }
    #[test]
    fn only_the_original_files_round_trip_across_two_restarts() {
        let source = original();
        assert_eq!(Phase::Review.label(), "review_required");
        assert!(Phase::Review.allow_open().is_err());
        assert_eq!(source.phase().label(), "original");
        assert!(source.next(Direction::Restore, &[1; 32]).is_err());
        let mut native = source.next(Direction::Native, &[1; 32]).unwrap();
        assert!(native.phase().allow_open().is_err());
        for dir in [Direction::Native, Direction::Restore] {
            assert!(native.next(dir, &[1; 32]).is_err());
        }
        native.pending = false;
        assert_eq!(native.phase(), Phase::BackedUp);
        assert!(native.phase().allow_open().is_ok());
        assert!(native.next(Direction::Native, &[1; 32]).is_err());
        assert!(native.next(Direction::Restore, &[2; 32]).is_err());
        let mut restored = native.next(Direction::Restore, &[1; 32]).unwrap();
        assert_eq!(restored.phase(), Phase::Restart);
        restored.pending = false;
        assert!(restored == source);
    }
    #[test]
    fn nonstandard_missing_or_tampered_backup_never_authorizes_restore() {
        let mut p = Profile {
            setting: Some(Direction::Native),
            backup: None,
            pending: false,
        };
        assert_eq!(p.phase(), Phase::Unmanaged);
        assert!(p.next(Direction::Restore, &[0; 32]).is_err());
        for value in [None, Some(Direction::Restore), Some(Direction::Native)] {
            p.setting = value;
            let mut bytes = encode(&[0; 32]);
            bytes[PREFIX.len()] = b'!';
            p.backup = Some(bytes);
            assert_eq!(p.phase(), Phase::Conflict);
            assert!(p.phase().allow_open().is_err());
            assert!(p.next(Direction::Restore, &[0; 32]).is_err());
            assert!(p.next(Direction::Native, &[0; 32]).is_err());
        }
        p.backup = Some(encode(&[0; 32]));
        p.setting = Some(Direction::Restore);
        assert_eq!(p.phase(), Phase::Conflict);
        assert!(p.next(Direction::Native, &[0; 32]).is_err());
        assert!(NATIVE.ends_with(r"\termsrv.dll"));
    }
}

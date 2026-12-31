//! Identify known RDP Wrapper configurations without exposing machine paths.
//! A registry setting is not proof of which modules are loaded or of a login.
use anyhow::{Result, ensure};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Provider {
    Termsrv,
    Wrapper,
    Other,
    Unknown,
}

impl Provider {
    fn parse(raw: &str) -> Self {
        let value = raw.trim();
        let path = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(value);
        if path.is_empty() || path.contains(['\0', '"']) {
            return Self::Unknown;
        }
        let file = path.rsplit(['\\', '/']).next().unwrap_or_default();
        match file.to_ascii_lowercase().as_str() {
            "rdpwrap.dll" => Self::Wrapper,
            "termsrv.dll" => Self::Termsrv,
            "" => Self::Unknown,
            _ => Self::Other,
        }
    }

    pub(super) fn check(self) -> Result<()> {
        ensure!(
            self != Self::Wrapper,
            "检测到 RDP Wrapper 配置。它可能导致 Windows 原生分身连接超时（516）。已停止本次连接。需要保留多开时，请在首页选择 Yomori。护肝酱未修改系统服务。"
        );
        Ok(())
    }

    pub(super) fn append_to(self, mut status: Value) -> Value {
        status["rdp_provider"] = Value::from(match self {
            Self::Termsrv => "termsrv",
            Self::Wrapper => "rdp_wrapper",
            Self::Other => "other",
            Self::Unknown => "unknown",
        });
        if self == Self::Wrapper {
            status["native_connect_blocker"] = Value::from("rdp_wrapper");
        }
        status
    }
}

#[cfg(windows)]
pub(super) fn configured() -> Provider {
    use windows::core::w;
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW,
    };
    let mut buf = [0u16; 2048];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // Read the value literally. Never expand, open, or load the configured DLL.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Services\TermService\Parameters").0,
            w!("ServiceDll").0,
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if result != 0 || !size.is_multiple_of(2) {
        return Provider::Unknown;
    }
    let Some(text) = buf
        .get(..size as usize / 2)
        .and_then(|s| s.strip_suffix(&[0]))
    else {
        return Provider::Unknown;
    };
    String::from_utf16(text).map_or(Provider::Unknown, |s| Provider::parse(&s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_session::policy::Child;

    #[test]
    fn known_wrapper_blocks_before_connect_without_leaking_paths() {
        for dll in [
            r"%ProgramFiles%\RDP Wrapper\rdpwrap.dll",
            r#""D:/example/RDPWRAP.DLL""#,
            "rdpwrap.dll",
        ] {
            let provider = Provider::parse(dll);
            assert!(provider.check().is_err());
            let report = provider.append_to(Child::Absent.report(true));
            assert_eq!(report["native_connect_blocker"], "rdp_wrapper");
            assert_eq!(report["state"], "absent");
            assert_eq!(report["input_authorized"], false);
            assert!(!report.to_string().to_lowercase().contains(".dll"));
        }
    }

    #[test]
    fn missing_or_unrelated_value_does_not_diagnose_wrapper() {
        for (value, expected) in [
            ("", Provider::Unknown),
            ("abc\0rdpwrap.dll", Provider::Unknown),
            (r"%SystemRoot%\System32\termsrv.dll", Provider::Termsrv),
            (r"C:\rdpwrap.dll\custom.dll", Provider::Other),
            ("notrdpwrap.dll", Provider::Other),
        ] {
            let provider = Provider::parse(value);
            assert_eq!(provider, expected);
            assert!(provider.check().is_ok());
            assert!(
                provider
                    .append_to(Child::Absent.report(true))
                    .get("native_connect_blocker")
                    .is_none()
            );
        }
    }
}

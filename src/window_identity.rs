//! Identity evidence only. No window enumeration, titles, file access or input.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(untagged)]
enum Identifier {
    Number(u64),
    Text(String),
}

impl Identifier {
    fn nonzero(&self) -> bool {
        match self {
            Self::Number(n) => *n > 0,
            Self::Text(s) => s
                .strip_prefix("0x")
                .or_else(|| s.strip_prefix("0X"))
                .map_or_else(|| s.parse::<u64>(), |hex| u64::from_str_radix(hex, 16))
                .is_ok_and(|n| n > 0),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Deserialize)]
pub(crate) struct WindowIdentity {
    pid: Option<Identifier>,
    process_id: Option<Identifier>,
    hwnd: Option<Identifier>,
    class_name: Option<String>,
}

impl WindowIdentity {
    pub(crate) fn same_window(&self, current: &Self, same_reference: bool) -> bool {
        self == current
            && (same_reference
                || [&self.pid, &self.process_id, &self.hwnd]
                    .into_iter()
                    .flatten()
                    .any(Identifier::nonzero))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_rotation_needs_an_unchanged_nonzero_identifier() {
        let mut id = WindowIdentity::default();
        assert!(id.same_window(&id, true));
        assert!(!id.same_window(&id, false));
        for value in ["", " ", "0", "00", "0x0", "-1", "unknown"] {
            id.hwnd = Some(Identifier::Text(value.into()));
            assert!(!id.same_window(&id, false));
        }
        id.hwnd = Some(Identifier::Text("0xF0".into()));
        assert!(id.same_window(&id, false));
        let mut changed = id.clone();
        changed.class_name = Some("other".into());
        assert!(!id.same_window(&changed, true));
        changed = id.clone();
        changed.process_id = Some(Identifier::Number(42));
        assert!(!id.same_window(&changed, true));
        assert!(!id.same_window(&changed, false));
    }
}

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
    window_id: Option<String>,
    window_generation: Option<u64>,
}

impl WindowIdentity {
    pub(crate) fn has_binding(&self) -> bool {
        self.window_id.as_ref().is_some_and(|s| {
            s.len() == 24
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/'))
        }) && self.window_generation.is_some_and(|n| n > 0)
    }

    pub(crate) fn matches_public(&self, id: &str, generation: u64) -> bool {
        self.has_binding()
            && self.window_id.as_deref() == Some(id)
            && self.window_generation == Some(generation)
    }

    pub(crate) fn same_window(&self, current: &Self, same_reference: bool) -> bool {
        self == current
            && (same_reference
                || self.has_binding()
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
    fn public_identity_needs_both_fields_and_never_crosses_generations() {
        let mut w = WindowIdentity {
            window_id: Some("a".repeat(24)),
            ..Default::default()
        };
        assert!(!w.same_window(&w, false));
        w.window_generation = Some(1);
        assert!(w.same_window(&w, false));
        let mut rebuilt = w.clone();
        rebuilt.window_generation = Some(2);
        assert!(!w.same_window(&rebuilt, true));
        assert!(!w.matches_public(&"b".repeat(24), 1));
    }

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

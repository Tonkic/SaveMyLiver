use anyhow::{Context, Result};
use serde_json::Value;

pub fn token(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

pub fn digest(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn id(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| token(s))
        .context("invalid identifier")
}

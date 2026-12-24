//! Shared capture data; neither frame transport nor these types choose a window.
use super::Transport;
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct Target {
    pub alias: String,
    pub channel_id: String,
    pub process_exe: Option<String>,
    pub adapter_luid: Option<String>,
    pub size: [u32; 2],
    pub client_origin: [u32; 2],
    pub transport: Transport,
    pub approved: std::collections::HashMap<String, String>,
    pub window_ref: Option<String>,
    // Only the Windows D3D11 stream needs a post-input identity check.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub(crate) window_identity: Option<Value>,
}

pub struct Frame {
    pub meta: Value,
    pub pixels: RgbImage,
}

pub fn fresh(m: &Value) -> Result<()> {
    let t = m["capturedAtMs"].as_u64().context("missing timestamp")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    ensure!(
        now.checked_sub(t as u128).is_some_and(|d| d < 5000),
        "stale capture"
    );
    Ok(())
}

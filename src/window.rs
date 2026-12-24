//! Window identity and lease ownership belong to Yomori, never to a pack.
use crate::frames::{self, Transport};
use crate::{
    event::Graph,
    packs, queue,
    yomori::{Backend, Local},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredTarget {
    channel_id: String,
    #[serde(default)]
    process_exe: Option<String>,
    #[serde(default)]
    adapter_luid: Option<String>,
    #[serde(default)]
    size: Option<[u32; 2]>,
    #[serde(default)]
    transport: Transport,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    approved: std::collections::HashMap<String, String>,
}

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
pub fn fingerprint(img: &RgbImage, [x, y, w, h]: [u32; 4]) -> Result<String> {
    rgb_digest(img, [x, y, w, h], None)
}
fn rgb_digest(img: &RgbImage, [x, y, w, h]: [u32; 4], mask: Option<[u32; 4]>) -> Result<String> {
    ensure!(
        (8..=512).contains(&w)
            && (8..=512).contains(&h)
            && x.saturating_add(w) <= img.width()
            && y.saturating_add(h) <= img.height(),
        "region outside window"
    );
    let mut hash = Sha256::new();
    if let Some([u, v, a, b]) = mask {
        crate::event::validate_mask([x, y, w, h], false, mask, None)?;
        hash.update(b"rgb_mask_v1");
        for field in [w, h, u, v, a, b] {
            hash.update(field.to_le_bytes());
        }
    }
    for row in y..y + h {
        let start = ((row * img.width() + x) * 3) as usize;
        let bytes = &img.as_raw()[start..start + 3 * w as usize];
        if let Some([u, _, a, _]) = mask.filter(|[_, v, _, b]| (*v..*v + *b).contains(&(row - y))) {
            hash.update(&bytes[..(3 * u) as usize]);
            hash.update(&bytes[(3 * (u + a)) as usize..]);
        } else {
            hash.update(bytes);
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}
pub(crate) fn anchor(
    img: &RgbImage,
    region: [u32; 4],
    white_text: bool,
    excluded: Option<[u32; 4]>,
) -> Result<Option<String>> {
    if excluded.is_some() {
        ensure!(!white_text, "invalid RGB mask");
        return rgb_digest(img, region, excluded).map(Some);
    }
    if !white_text {
        return fingerprint(img, region).map(Some);
    }
    let [x, y, w, h] = region;
    ensure!(
        (32..=512).contains(&w)
            && (12..=512).contains(&h)
            && x.saturating_add(w) <= img.width()
            && y.saturating_add(h) <= img.height(),
        "invalid white text region"
    );
    let mut mask = Vec::with_capacity((w * h) as usize);
    let mut bright = 0;
    for row in y..y + h {
        for col in x..x + w {
            let bit = u8::from(img.get_pixel(col, row).0.iter().all(|&v| v >= 200));
            bright += u32::from(bit);
            mask.push(bit);
        }
    }
    if bright.min(w * h - bright) < (w * h / 20).max(64) {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    hash.update(b"white_text_v1");
    hash.update(w.to_le_bytes());
    hash.update(h.to_le_bytes());
    hash.update(mask);
    Ok(Some(format!("{:x}", hash.finalize())))
}
fn rect_within([x, y, w, h]: [u32; 4], [ax, ay, aw, ah]: [u32; 4]) -> bool {
    x >= ax
        && y >= ay
        && x.saturating_add(w) <= ax.saturating_add(aw)
        && y.saturating_add(h) <= ay.saturating_add(ah)
}
fn node_within_area(n: &crate::event::Node, area: [u32; 4]) -> bool {
    n.region.is_some_and(|r| rect_within(r, area))
        && n.anchors.iter().all(|a| rect_within(a.region, area))
        && n.any_anchors.iter().all(|a| rect_within(a.region, area))
}
fn configure_overlays(
    mut program: crate::modules::Program,
    enabled: bool,
) -> crate::modules::Program {
    if enabled && let Some(root) = program.graphs.get_mut(&program.name) {
        for n in &mut root.nodes {
            if n.template.is_none()
                && !n.white_text
                && n.mask.is_none()
                && n.anchors
                    .iter()
                    .any(|a| a.template.is_none() && !a.white_text && a.mask.is_none())
            {
                for anchor in &mut n.anchors {
                    anchor.adaptive_contrast = anchor.template.is_some();
                }
            }
        }
    }
    program
}
pub(crate) fn matches_node(n: &crate::event::Node, img: &RgbImage, area: [u32; 4]) -> Result<bool> {
    let matches = |[x, y, w, h]: [u32; 4],
                   white,
                   mask,
                   digest: &str,
                   adaptive: bool,
                   template: Option<&crate::recognition::Template>|
     -> Result<bool> {
        let local = [
            x.checked_sub(area[0]).context("anchor outside area")?,
            y.checked_sub(area[1]).context("anchor outside area")?,
            w,
            h,
        ];
        if let Some(template) = template {
            if adaptive {
                return template.matches_overlay(img, local);
            }
            return template.matches(img, local);
        }
        Ok(anchor(img, local, white, mask)?.as_deref() == Some(digest))
    };
    if !matches(
        n.region.context("missing region")?,
        n.white_text,
        n.mask,
        n.sha256.as_deref().context("no digest")?,
        false,
        n.template.as_ref(),
    )? {
        return Ok(false);
    }
    for a in &n.anchors {
        if !matches(
            a.region,
            a.white_text,
            a.mask,
            &a.sha256,
            a.adaptive_contrast,
            a.template.as_ref(),
        )? {
            return Ok(false);
        }
    }
    if !n.any_anchors.is_empty() {
        let mut matched_any = false;
        for a in &n.any_anchors {
            if matches(
                a.region,
                a.white_text,
                a.mask,
                &a.sha256,
                false,
                a.template.as_ref(),
            )? {
                matched_any = true;
                break;
            }
        }
        if !matched_any {
            return Ok(false);
        }
    }
    Ok(true)
}
fn hit<'a>(g: &'a Graph, img: &RgbImage, area: [u32; 4]) -> Result<&'a crate::event::Node> {
    let mut found = None;
    for n in &g.nodes {
        if n.call.is_none() && node_within_area(n, area) && matches_node(n, img, area)? {
            ensure!(found.is_none(), "ambiguous screen; handoff");
            found = Some(n)
        }
    }
    found.context("unknown screen; handoff")
}
fn post_action_changed(still_visible: [bool; 2]) -> bool {
    still_visible.iter().any(|visible| !visible)
}
fn queue_running_channel(api: &impl Backend, queue: &Value) -> Option<String> {
    if let Some(ch) = queue["channelId"].as_str().filter(|s| !s.is_empty()) {
        return Some(ch.to_owned());
    }
    let current = queue["currentTask"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "-" && *s != "－")?;
    let reply = api.call("yomori_tasks", json!({"action": "list"})).ok()?;
    let rows = reply["tasks"].as_array()?;
    let mut matches = rows
        .iter()
        .filter(|t| t["name"].as_str().is_some_and(|n| n.trim() == current))
        .filter_map(|t| t["channelId"].as_str().filter(|s| !s.is_empty()));
    let first = matches.next()?;
    if matches.all(|id| id == first) {
        Some(first.to_owned())
    } else {
        None
    }
}

fn queue_blocks_channel(queue: &Value, ch: &str, resolved_channel: Option<&str>) -> bool {
    if queue["hasAbnormal"] == true {
        return true;
    }
    if queue["isRunning"] != true {
        return false;
    }
    resolved_channel
        .or_else(|| queue["channelId"].as_str().filter(|s| !s.is_empty()))
        .is_none_or(|qch| qch == ch)
}

pub(crate) fn channel_ready(
    api: &impl Backend,
    ch: &str,
    require_idle: bool,
    require_control: bool,
) -> Result<()> {
    channel_snapshot(api, ch, require_idle, require_control).map(|_| ())
}

fn channel_snapshot(
    api: &impl Backend,
    ch: &str,
    require_idle: bool,
    require_control: bool,
) -> Result<Value> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let queue_busy = if require_idle {
        let resolved = if status["queue"]["isRunning"] == true {
            queue_running_channel(api, &status["queue"])
        } else {
            None
        };
        queue_blocks_channel(&status["queue"], ch, resolved.as_deref())
    } else {
        false
    };
    ensure!(
        !queue_busy && (!require_control || status["controlAllowed"] == true),
        "queue busy or control unavailable"
    );
    let rows = status["channels"].as_array().context("missing channels")?;
    let mut matches = rows.iter().filter(|v| v["id"] == ch);
    let c = matches.next().context("missing channel")?;
    ensure!(
        matches.next().is_none()
            && c["state"] == "Connected"
            && c["agentOnline"] == true
            && c["mcpReady"] == true
            && c["clientMode"] == "direct_gpu",
        "target not ready"
    );
    Ok(status)
}
fn idle(api: &impl Backend, ch: &str, live: bool) -> Result<()> {
    channel_ready(api, ch, true, live)
}
fn require_atomic(caps: &Value, transport: &Transport) -> Result<()> {
    let path = match transport {
        Transport::D3d11 => "yomori_frames:control",
        Transport::Png | Transport::Auto => "yomori_window_screenshot:gpu_control",
    };
    ensure!(
        caps["window_input_version"] == 2
            && caps["atomic_click"] == true
            && caps["pointer_feedback"] == true
            && caps["input_frame_sync"] == true
            && caps["max_hold_ms"].as_u64().is_some_and(|ms| ms >= 60)
            && caps["input_frame_paths"]
                .as_array()
                .is_some_and(|paths| paths.iter().any(|p| p == path)),
        "window input v2 unavailable for this capture path"
    );
    Ok(())
}
fn verified_position(r: &Value, point: [u32; 2]) -> bool {
    r["position_verified"] == true
        && r["requested_position"] == json!(point)
        && r["actual_position"] == json!(point)
}
fn click_receipt(r: &Value, key: &str, point: [u32; 2], previous: u64) -> Result<u64> {
    let number = |k: &str| r[k].as_u64().context("missing click timing or sequence");
    let seq = number("input_sequence")?;
    let pressed = number("pressed_at_us")?;
    let released = number("released_at_us")?;
    let hold = number("hold_us")?;
    ensure!(
        r["leaseId"] == key
            && verified_position(r, point)
            && r["interrupted"] == false
            && r["clock"] == "qpc_100ns"
            && seq > previous
            && pressed > 0
            && released > pressed
            && number("released_at_100ns")? / 10 == released
            && hold > 0
            && (released - pressed).abs_diff(hold) <= 1,
        "uncertain atomic click; do not retry"
    );
    Ok(seq)
}
fn send(api: &impl Backend, m: &Value, action: &str, extra: Value) -> Result<Value> {
    let mut arg = extra;
    arg["action"] = json!(action);
    arg["channel_id"] = m["channelId"].clone();
    arg["session_generation"] = m["sessionGeneration"].clone();
    if matches!(
        action,
        "acquire" | "renew" | "move" | "click" | "mouse_down" | "key_down"
    ) {
        if action != "acquire" {
            fresh(m)?;
        }
        arg["window_binding"] = m["windowBinding"].clone();
        arg["frame_seq"] = m["frameSeq"].clone();
    }
    let expected = arg["lease_id"].clone();
    let r = api.call("yomori_window_input", arg)?;
    ensure!(
        expected.is_null() || r["leaseId"].is_null() || r["leaseId"] == expected,
        "uncertain delivery: lease mismatch"
    );
    ensure!(
        r["channelId"] == m["channelId"]
            && r["sessionGeneration"] == m["sessionGeneration"]
            && r["action"] == action,
        "uncertain delivery"
    );
    Ok(r)
}
// Keep the press visible across input polls, never delay cleanup on an uncertain down.
fn hold_press(down: &Result<Value>) {
    if down.is_ok() {
        std::thread::sleep(Duration::from_millis(60));
    }
}

pub(crate) fn normalize_key_v2(raw: &str) -> String {
    let mut parts = vec![];
    for part in raw.split('+') {
        let trimmed = part.trim();
        let lower = trimmed.to_ascii_lowercase();
        let mapped = match lower.as_str() {
            "esc" | "escape" => "Esc".to_owned(),
            "enter" | "return" => "Enter".to_owned(),
            "space" => "Space".to_owned(),
            "tab" => "Tab".to_owned(),
            "backspace" => "Backspace".to_owned(),
            "up" => "Up".to_owned(),
            "down" => "Down".to_owned(),
            "left" => "Left".to_owned(),
            "right" => "Right".to_owned(),
            "ctrl" | "control" => "Ctrl".to_owned(),
            "alt" => "Alt".to_owned(),
            "shift" => "Shift".to_owned(),
            "win" | "meta" | "super" => "Win".to_owned(),
            s if s.starts_with('f')
                && s.len() >= 2
                && s[1..].bytes().all(|b| b.is_ascii_digit()) =>
            {
                s.to_ascii_uppercase()
            }
            s if s.len() == 1 && s.bytes().all(|b| b.is_ascii_alphabetic()) => {
                s.to_ascii_uppercase()
            }
            _ => trimmed.to_owned(),
        };
        parts.push(mapped);
    }
    parts.join("+")
}

// Closing a Yomori lease advances the input epoch and invalidates the frame source.
// Release each press before observing, but keep the lease until the last observation.
struct Input<'a, B> {
    api: &'a B,
    guard: &'a Path,
    lease: Option<(String, Value, Instant)>,
    uncertain: bool,
    last_click: Option<u64>,
    fence: Option<u64>,
    v2: Option<V2InputTarget>,
}

#[derive(Clone, Debug)]
struct V2InputTarget {
    channel_id: String,
    process_exe: Option<String>,
    window_ref: Option<String>,
    client_origin: [u32; 2],
    has_window_tool: bool,
    has_stop_tool: bool,
    activated: bool,
}

impl<B: Backend> Input<'_, B> {
    fn frame(&mut self, source: &mut frames::Source) -> Result<Frame> {
        let f = source.next_with_lease(self.lease.as_ref().map(|l| l.0.as_str()), self.fence)?;
        if self.v2.is_none()
            && let Some((key, _, since)) = &mut self.lease
            && since.elapsed() >= Duration::from_secs(2)
        {
            let now = Instant::now();
            send(self.api, &f.meta, "renew", json!({"lease_id":key}))?;
            *since = now;
        }
        Ok(f)
    }
    fn ensure_v2_window(&mut self) -> Result<()> {
        if let Some(v2) = &mut self.v2
            && !v2.activated
            && v2.has_window_tool
            && let Some(exe) = v2.process_exe.as_deref()
        {
            let mut req = json!({"action":"activate","channel":v2.channel_id,"process_exe":exe});
            if let Some(wref) = v2.window_ref.as_deref() {
                req["window_ref"] = json!(wref);
            }
            self.api.call("yomori_window", req)?;
            v2.activated = true;
        }
        Ok(())
    }
    fn v2_dispatch(&mut self, payload: Value) -> Result<Value> {
        self.ensure_v2_window()?;
        let Some(v2) = self.v2.clone() else {
            anyhow::bail!("missing v2 target");
        };
        let marker = File::create_new(self.guard)?;
        let sync = marker.sync_all();
        drop(marker);
        if let Err(e) = sync {
            let _ = fs::remove_file(self.guard);
            return Err(e.into());
        }
        self.uncertain = true;
        let res = self.api.call("yomori_input", payload);
        match res {
            Ok(reply) => {
                self.uncertain = false;
                let _ = fs::remove_file(self.guard);
                Ok(reply)
            }
            Err(err) => {
                if v2.has_stop_tool {
                    let _ = self.api.call(
                        "yomori_stop",
                        json!({"channel":v2.channel_id,"stop_queue":false}),
                    );
                }
                Err(err)
            }
        }
    }
    fn acquire(&mut self, m: &Value) -> Result<()> {
        if self.v2.is_some() {
            fresh(m)?;
            return Ok(());
        }
        if self.lease.is_none() {
            let marker = File::create_new(self.guard)?;
            // Before the first RPC, a local failure cannot imply uncertain delivery.
            let ready = marker
                .sync_all()
                .map_err(anyhow::Error::from)
                .and_then(|_| fresh(m));
            drop(marker);
            if let Err(error) = ready {
                fs::remove_file(self.guard)?;
                return Err(error);
            }
            let now = Instant::now();
            let acquired = send(self.api, m, "acquire", json!({}))?;
            let key = acquired["leaseId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .context("missing lease")?;
            self.lease = Some((key.to_owned(), m.clone(), now));
        }
        Ok(())
    }
    fn tap(&mut self, m: &Value, name: &str) -> Result<()> {
        if let Some(v2) = &self.v2 {
            fresh(m)?;
            let channel = v2.channel_id.clone();
            self.v2_dispatch(json!({
                "action": "key",
                "channel": channel,
                "key": normalize_key_v2(name),
                "hold_ms": 60
            }))?;
            return Ok(());
        }
        let (key, _, _) = self.lease.as_ref().context("missing lease")?;
        let args = json!({"lease_id":key,"key":name});
        self.uncertain = true;
        let down = send(self.api, m, "key_down", args.clone());
        hold_press(&down);
        let up = send(self.api, m, "key_up", args);
        down?;
        up?;
        self.uncertain = false;
        Ok(())
    }
    fn position(&mut self, m: &Value, [x, y]: [u32; 2], atomic: bool) -> Result<()> {
        if let Some(v2) = &self.v2 {
            fresh(m)?;
            let dx = v2.client_origin[0].saturating_add(x);
            let dy = v2.client_origin[1].saturating_add(y);
            let channel = v2.channel_id.clone();
            self.v2_dispatch(json!({
                "action": "move",
                "channel": channel,
                "x": dx,
                "y": dy
            }))?;
            return Ok(());
        }
        let (key, _, _) = self.lease.as_ref().context("missing lease")?;
        self.uncertain = true;
        let r = send(self.api, m, "move", json!({"lease_id":key,"x":x,"y":y}))?;
        if atomic {
            ensure!(r["leaseId"] == *key, "unconfirmed move lease");
            self.uncertain = false;
            ensure!(
                verified_position(&r, [x, y]),
                "pointer not at requested position; no click"
            );
        }
        self.uncertain = false;
        Ok(())
    }
    fn atomic(&mut self, m: &Value, point: [u32; 2]) -> Result<Value> {
        if let Some(v2) = &self.v2 {
            fresh(m)?;
            let dx = v2.client_origin[0].saturating_add(point[0]);
            let dy = v2.client_origin[1].saturating_add(point[1]);
            let channel = v2.channel_id.clone();
            let r = self.v2_dispatch(json!({
                "action": "click",
                "channel": channel,
                "button": "left",
                "x": dx,
                "y": dy,
                "hold_ms": 60
            }))?;
            return Ok(json!({
                "protocol": "v2_stateless",
                "dispatched": r["dispatched"],
                "executed_at_ms": r["executedAtMs"],
                "desktop_point": [dx, dy]
            }));
        }
        let (key, _, _) = self.lease.as_ref().context("missing lease")?;
        self.uncertain = true;
        let r = send(
            self.api,
            m,
            "click",
            json!({"lease_id":key,"button":"left","x":point[0],"y":point[1],"hold_ms":60}),
        )?;
        let seq = click_receipt(&r, key, point, self.last_click.unwrap_or(0))?;
        self.uncertain = false;
        self.last_click = Some(seq);
        self.fence = Some(seq);
        Ok(
            json!({"position_verified":true,"hold_us":r["hold_us"],"release_at_target":r["release_position"]==json!(point),"input_sequence":seq}),
        )
    }
    fn press(&mut self, m: &Value, [x, y]: [u32; 2]) -> Result<()> {
        if let Some(v2) = &self.v2 {
            fresh(m)?;
            let dx = v2.client_origin[0].saturating_add(x);
            let dy = v2.client_origin[1].saturating_add(y);
            let channel = v2.channel_id.clone();
            self.v2_dispatch(json!({
                "action": "click",
                "channel": channel,
                "button": "left",
                "x": dx,
                "y": dy,
                "hold_ms": 60
            }))?;
            return Ok(());
        }
        let (key, _, _) = self.lease.as_ref().context("missing lease")?;
        self.uncertain = true;
        let down = send(
            self.api,
            m,
            "mouse_down",
            json!({"lease_id":key,"button":"left","x":x,"y":y}),
        );
        hold_press(&down);
        let up = send(
            self.api,
            m,
            "mouse_up",
            json!({"lease_id":key,"button":"left"}),
        );
        down?;
        up?;
        self.uncertain = false;
        Ok(())
    }
}
fn with_input<B: Backend, T>(
    api: &B,
    guard: &Path,
    work: impl FnOnce(&mut Input<B>) -> Result<T>,
) -> Result<T> {
    with_input_mode(api, guard, None, work)
}

fn with_input_mode<B: Backend, T>(
    api: &B,
    guard: &Path,
    v2: Option<V2InputTarget>,
    work: impl FnOnce(&mut Input<B>) -> Result<T>,
) -> Result<T> {
    let mut input = Input {
        api,
        guard,
        lease: None,
        uncertain: false,
        last_click: None,
        fence: None,
        v2,
    };
    let result = work(&mut input);
    if let Some((key, m, _)) = input.lease {
        send(api, &m, "close", json!({"lease_id":key}))
            .context("release unconfirmed; verify window before recovery")?;
        if !input.uncertain {
            fs::remove_file(guard)?;
        }
    } else if input.uncertain && input.v2.is_some() && !guard.try_exists()? {
        if let Some(parent) = guard.parent() {
            fs::create_dir_all(parent)?;
        }
        let marker = File::create_new(guard)?;
        marker.sync_all()?;
    }
    result
}
#[cfg(test)]
pub fn click(api: &impl Backend, m: &Value, point: [u32; 2], guard: &Path) -> Result<()> {
    with_input(api, guard, |input| {
        input.acquire(m)?;
        input.press(m, point)
    })
}
fn sanitize_alias(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(96)
        .collect();
    if cleaned.is_empty() {
        "default".into()
    } else {
        cleaned
    }
}

fn validate_exe_name(exe: &str) -> Result<()> {
    ensure!(
        exe.to_ascii_lowercase().ends_with(".exe") && !exe.contains(['/', ':', '\\']),
        "process_exe must be a plain .exe filename"
    );
    Ok(())
}

pub(crate) fn resolve_channel_from_status(
    status: &Value,
    requested: Option<&str>,
) -> Result<(String, [u32; 2])> {
    let rows = status["channels"]
        .as_array()
        .context("missing Yomori channels")?;
    ensure!(!rows.is_empty(), "no configured Yomori channels");
    let extract = |row: &Value| -> Result<(String, [u32; 2])> {
        let id = row["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("channel missing id")?
            .to_owned();
        let w = row["width"].as_u64().unwrap_or(1920).clamp(8, 8192) as u32;
        let h = row["height"].as_u64().unwrap_or(1080).clamp(8, 8192) as u32;
        Ok((id, [w, h]))
    };
    if let Some(req) = requested {
        ensure!(!req.is_empty(), "channel must not be empty");
        if let Some(row) = rows.iter().find(|r| r["id"].as_str() == Some(req)) {
            return extract(row);
        }
        let matches: Vec<_> = rows
            .iter()
            .filter(|r| {
                r["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(req))
                    || r["user"]
                        .as_str()
                        .is_some_and(|u| u.eq_ignore_ascii_case(req))
            })
            .collect();
        ensure!(
            matches.len() == 1,
            if matches.is_empty() {
                "channel not found"
            } else {
                "ambiguous channel name; specify channel_id"
            }
        );
        return extract(matches[0]);
    }
    let ready: Vec<_> = rows
        .iter()
        .filter(|r| r["state"] == "Connected" && r["agentOnline"] == true && r["mcpReady"] == true)
        .collect();
    if ready.len() == 1 {
        return extract(ready[0]);
    }
    if rows.len() == 1 {
        return extract(&rows[0]);
    }
    anyhow::bail!("multiple channels configured; specify channel, channel_id, or target")
}

fn parse_bounds(v: &Value) -> Option<([u32; 2], [u32; 2])> {
    let arr = v.as_array()?;
    if arr.len() != 4 {
        return None;
    }
    let l = arr[0].as_i64()?;
    let t = arr[1].as_i64()?;
    let r = arr[2].as_i64()?;
    let b = arr[3].as_i64()?;
    let w = r.checked_sub(l)?;
    let h = b.checked_sub(t)?;
    if (8..=8192).contains(&w) && (8..=8192).contains(&h) {
        Some(([l.max(0) as u32, t.max(0) as u32], [w as u32, h as u32]))
    } else {
        None
    }
}

// Only retain identifiers, never window titles or other user content.
fn identity(row: &Value) -> Value {
    json!({"pid":row["pid"],"process_id":row["process_id"],"hwnd":row["hwnd"],"class_name":row["class_name"]})
}

fn rebound_ref(t: &Target, list: &Value) -> Result<String> {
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
    let row = rows.next().context("window disappeared after input")?;
    let key = row["window_ref"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("missing window reference")?;
    let id = identity(row);
    let [x, y] = t.client_origin;
    let [w, h] = t.size;
    let stable = ["pid", "process_id", "hwnd"].iter().any(|k| {
        id[*k].as_u64().is_some_and(|v| v > 0)
            || id[*k].as_str().is_some_and(|v| !v.is_empty() && v != "0")
    });
    ensure!(
        rows.next().is_none()
            && row["foreground"] == true
            && row["client_bounds"]
                == json!([
                    x,
                    y,
                    u64::from(x) + u64::from(w),
                    u64::from(y) + u64::from(h)
                ])
            && t.window_identity.as_ref() == Some(&id)
            && (t.window_ref.as_deref() == Some(key) || stable),
        "ambiguous or changed window after input"
    );
    Ok(key.to_owned())
}

pub(crate) fn after_input(api: &Local, t: &Target) -> Result<Target> {
    let mut next = t.clone();
    if t.window_ref.is_some() && t.process_exe.is_some() {
        next.window_ref = Some(rebound_ref(
            t,
            &api.windows(&t.channel_id, t.process_exe.as_deref())?,
        )?);
    }
    Ok(next)
}

fn capture_handoff(out: &mut Value, error: anyhow::Error) {
    out["input_dispatched"] = json!(true);
    out["handoff"] = json!(true);
    out["reason"] = json!("post_input_capture_failed");
    out["capture_error"] = json!(error.to_string().chars().take(240).collect::<String>());
    out["instruction"] = json!("输入已派发，后续画面未确认。请重新观察，不要重放输入。");
}

type WindowProbe = ([u32; 2], [u32; 2], Option<String>, Value);

fn probe_window_bounds(
    api: &Local,
    proto: &crate::yomori::Protocol,
    channel_id: &str,
    process_exe: &str,
) -> Option<WindowProbe> {
    struct Candidate {
        foreground: bool,
        area: u64,
        origin: [u32; 2],
        size: [u32; 2],
        window_ref: Option<String>,
        identity: Value,
    }
    if !proto.window_v2 {
        return None;
    }
    let list = api.windows(channel_id, Some(process_exe)).ok()?;
    let windows = list["windows"].as_array()?;
    let mut best: Option<Candidate> = None;
    for w in windows {
        if w["visible"] == false {
            continue;
        }
        let Some((origin, size)) =
            parse_bounds(&w["client_bounds"]).or_else(|| parse_bounds(&w["bounds"]))
        else {
            continue;
        };
        let foreground = w["foreground"] == true;
        let area = u64::from(size[0]) * u64::from(size[1]);
        let window_ref = w["window_ref"].as_str().map(str::to_owned);
        let better = match &best {
            None => true,
            Some(prev) => {
                (foreground && !prev.foreground)
                    || (foreground == prev.foreground && area > prev.area)
            }
        };
        if better {
            best = Some(Candidate {
                foreground,
                area,
                origin,
                size,
                window_ref,
                identity: identity(w),
            });
        }
    }
    best.map(|c| (c.origin, c.size, c.window_ref, c.identity))
}

fn read_targets_file(root: &Path) -> Result<Option<Value>> {
    let path = root.join("local/targets.json");
    if !path.try_exists()? {
        return Ok(None);
    }
    let meta = packs::plain(&path)?;
    ensure!(
        meta.is_file() && meta.len() < 1_048_576,
        "invalid targets file"
    );
    let parsed: Value = serde_json::from_slice(&fs::read(&path)?)
        .with_context(|| format!("invalid {}", path.display()))?;
    ensure!(parsed.is_object(), "targets.json must be a JSON object");
    Ok(Some(parsed))
}

pub(crate) fn registered_optional(root: &Path, api: &Local, alias: &str) -> Result<Option<Target>> {
    let Some(targets) = read_targets_file(root)? else {
        return Ok(None);
    };
    let Some(entry) = targets.get(alias).filter(|v| v.is_object()) else {
        return Ok(None);
    };
    let alias_val = json!(alias);
    let key = queue::id(&alias_val)?;
    let stored: StoredTarget = serde_json::from_value(entry.clone())?;
    Ok(Some(stored_to_target(key, stored, api, None, false)?))
}

fn stored_to_target(
    alias: &str,
    stored: StoredTarget,
    api: &Local,
    exe_override: Option<&str>,
    probe_live: bool,
) -> Result<Target> {
    let port = stored.port.unwrap_or(api.port);
    ensure!(
        port == api.port && queue::token(&stored.channel_id),
        "invalid target"
    );
    let process_exe = match exe_override {
        Some(exe) => {
            validate_exe_name(exe)?;
            Some(exe.to_owned())
        }
        None => {
            if let Some(exe) = &stored.process_exe {
                validate_exe_name(exe)?;
            }
            stored.process_exe
        }
    };
    if let Some(luid) = &stored.adapter_luid {
        ensure!(
            luid.parse::<i64>().is_ok_and(|v| v != 0),
            "invalid adapter_luid"
        );
    }
    if let Some(size) = stored.size {
        ensure!(
            size.iter().all(|n| (8..=8192).contains(n)),
            "invalid target size"
        );
    }
    let mut size = stored.size;
    let mut client_origin = [0, 0];
    let mut window_ref = None;
    let mut window_identity = None;
    if probe_live {
        if let (Some(exe), Ok(proto)) = (process_exe.as_deref(), api.protocol())
            && let Some((origin, wsize, wref, id)) =
                probe_window_bounds(api, &proto, &stored.channel_id, exe)
        {
            client_origin = origin;
            if size.is_none() {
                size = Some(wsize);
            }
            window_ref = wref;
            window_identity = Some(id);
        }
        if size.is_none()
            && let Ok(status) = api.call("yomori_status", json!({"log_lines":0}))
            && let Ok((_, desktop)) = resolve_channel_from_status(&status, Some(&stored.channel_id))
        {
            size = Some(desktop);
        }
    }
    let final_size = size.unwrap_or([1920, 1080]);
    Ok(Target {
        alias: alias.to_owned(),
        channel_id: stored.channel_id,
        process_exe,
        adapter_luid: stored.adapter_luid,
        size: final_size,
        client_origin,
        transport: stored.transport,
        approved: stored.approved,
        window_ref,
        window_identity,
    })
}

pub(crate) fn resolve_target(root: &Path, api: &Local, args: &Value, full: bool) -> Result<Target> {
    let auto_connect = args
        .get("auto_connect")
        .and_then(Value::as_bool)
        .unwrap_or(full);
    let exe_arg = args.get("process_exe").and_then(Value::as_str);
    if let Some(exe) = exe_arg {
        validate_exe_name(exe)?;
    }

    if let Some(raw_target) = args.get("target").and_then(Value::as_str)
        && let Some(targets) = read_targets_file(root)?
        && let Some(entry) = targets.get(raw_target).filter(|v| v.is_object())
    {
        let stored: StoredTarget = serde_json::from_value(entry.clone())?;
        if auto_connect {
            let _ = crate::channel::prepare_mode(api, &stored.channel_id, full);
        }
        return stored_to_target(raw_target, stored, api, exe_arg, true);
    }

    let mut requested_channel = args
        .get("channel")
        .or_else(|| args.get("channel_id"))
        .and_then(Value::as_str);
    let mut process_exe = exe_arg.map(str::to_owned);
    let raw_target = args.get("target").and_then(Value::as_str);
    if let Some(t) = raw_target {
        if t.to_ascii_lowercase().ends_with(".exe") && process_exe.is_none() {
            validate_exe_name(t)?;
            process_exe = Some(t.to_owned());
        } else if requested_channel.is_none() {
            requested_channel = Some(t);
        }
    }

    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let (channel_id, desktop_size) = resolve_channel_from_status(&status, requested_channel)?;
    if auto_connect {
        let _ = crate::channel::prepare_mode(api, &channel_id, full);
    }

    let proto = api.protocol()?;
    let (client_origin, size, window_ref, window_identity) = process_exe
        .as_deref()
        .and_then(|exe| probe_window_bounds(api, &proto, &channel_id, exe))
        .map(|(origin, size, wref, id)| (origin, size, wref, Some(id)))
        .unwrap_or(([0, 0], desktop_size, None, None));

    let alias_seed = raw_target
        .map(str::to_owned)
        .or_else(|| {
            process_exe
                .as_deref()
                .map(|exe| format!("{channel_id}_{exe}"))
        })
        .unwrap_or_else(|| channel_id.clone());

    Ok(Target {
        alias: sanitize_alias(&alias_seed),
        channel_id,
        process_exe,
        adapter_luid: None,
        size,
        client_origin,
        transport: Transport::Auto,
        approved: Default::default(),
        window_ref,
        window_identity,
    })
}

pub fn list_windows(api: &Local, args: &Value, full: bool) -> Result<Value> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let requested = args
        .get("channel")
        .or_else(|| args.get("channel_id"))
        .and_then(Value::as_str);
    let (channel_id, desktop_size) = resolve_channel_from_status(&status, requested)?;
    let auto_connect = args
        .get("auto_connect")
        .and_then(Value::as_bool)
        .unwrap_or(full);
    if auto_connect {
        let _ = crate::channel::prepare_mode(api, &channel_id, full);
    }
    let exe = args.get("process_exe").and_then(Value::as_str);
    if let Some(e) = exe {
        validate_exe_name(e)?;
    }
    let mut reply = api.windows(&channel_id, exe)?;
    reply["desktop_size"] = json!(desktop_size);
    Ok(reply)
}

pub fn run(name: &str, args: &Value) -> Result<Value> {
    let live = name == "event_execute";
    let root = packs::home()?;
    let full = crate::repair::is_full_access_in(&root)?;
    let adaptive = args["adaptive_contrast"] == true;
    if adaptive {
        ensure!(
            args.get("digest").is_some() && (!live || (args["confirm_input"] == true && full)),
            "adaptive contrast requires a digest and explicit full-mode input confirmation"
        );
    }
    let api = Local::new()?;
    let t = resolve_target(&root, &api, args, full)?;
    if name == "game_input" {
        return direct::execute(&root, &api, &t, args);
    }
    if name == "game_align" {
        return align::execute(&root, &api, &t, args);
    }
    if name == "game_navigate" {
        return navigate::execute(&root, &api, &t, args);
    }
    let read_only = matches!(
        name,
        "game_view" | "event_handoff" | "game_observe" | "event_record" | "game_wait"
    );
    let mut snapshot = Value::Null;
    if read_only {
        snapshot = channel_snapshot(&api, &t.channel_id, false, false)?;
        if matches!(name, "game_view" | "event_handoff") {
            return crate::vision::capture(&api, &t, args);
        }
        if name == "game_wait" {
            return wait::execute(&root, &api, &t, args);
        }
        if name == "event_record" {
            return recording::sample(&api, &t, args);
        }
    }
    let (_lock, guard) = if read_only {
        (None, input_pending_path(&root, Some(&t.channel_id)))
    } else if full && !live {
        (
            Some(dispatch_lock_for(&root, Some(&t.channel_id))?),
            input_pending_path(&root, Some(&t.channel_id)),
        )
    } else {
        let (lock, guard) = dispatch_guard_for(&root, Some(&t.channel_id))?;
        (Some(lock), guard)
    };
    if !live && !read_only {
        if full {
            crate::channel::prepare_mode(&api, &t.channel_id, true)?;
            channel_ready(&api, &t.channel_id, false, false)?;
        } else {
            idle(&api, &t.channel_id, false)?;
        }
    }
    if name == "game_observe" && (args["include_status"] == true || args["include_image"] == true) {
        ensure!(
            (args.get("ocr_query").is_some() || args.get("ocr_queries").is_some())
                && args["auto"] != true
                && ["frames", "regions", "minimap", "color_blob"]
                    .iter()
                    .all(|k| args.get(*k).is_none()),
            "combined observation requires OCR search only"
        );
    }
    if name == "game_observe" && (args["auto"] == true || args.get("frames").is_some()) {
        ensure!(
            args.as_object().unwrap().keys().all(|k| matches!(
                k.as_str(),
                "target"
                    | "channel"
                    | "channel_id"
                    | "process_exe"
                    | "auto_connect"
                    | "frames"
                    | "region"
                    | "auto"
                    | "ocr_language"
                    | "base_size"
            )),
            "conflicting auto mode"
        );
        let count = args
            .get("frames")
            .map_or(Some(8), Value::as_u64)
            .context("invalid frame count")? as usize;
        let area = if args.get("region").is_some() {
            recording::map_region(args, t.size)?
        } else {
            ensure!(
                args.get("base_size").is_none(),
                "base_size requires a region"
            );
            [0, 0, t.size[0], t.size[1]]
        };
        ensure!(
            (2..=32).contains(&count)
                && area[2] <= 8192
                && area[3] <= 8192
                && area[2] as usize * area[3] as usize * count <= 96_000_000,
            "analysis frame or memory budget exceeded"
        );
        let language = args["ocr_language"].as_str();
        crate::recognition::validate_mode(area, false, false, false, language)?;
        return frames::with_source(&api, &t, false, area, |source| {
            let mut samples = Vec::with_capacity(count);
            for _ in 0..count {
                samples.push(source.next()?.pixels);
            }
            let mut v = crate::analysis::analyze(&samples, language)?;
            v["region"] = json!(area);
            v["size"] = json!(t.size);
            v["transport"] = json!(source.transport_name());
            let [px, py, pw, ph]: [u32; 4] = serde_json::from_value(v["probe"].clone())?;
            if v["selected"].is_object() {
                v["selected"]["region"] = json!([area[0] + px, area[1] + py, pw, ph]);
                recording::locate(&mut v["selected"], area[0] + px, area[1] + py, t.size);
            }
            Ok(v)
        });
    }
    if name == "game_observe" {
        if let Some(raw_minimap) = args.get("minimap") {
            ensure!(
                args.get("color_blob").is_none()
                    && args.get("region").is_none()
                    && args.get("regions").is_none()
                    && args.get("template_reference").is_none()
                    && args.get("search_region").is_none()
                    && args.get("template_scales").is_none()
                    && args.get("template_size").is_none()
                    && args.get("ocr_language").is_none()
                    && args.get("ocr_engine").is_none()
                    && args.get("ocr_query").is_none()
                    && args.get("ocr_queries").is_none()
                    && args.get("mask").is_none()
                    && args["template"] != true
                    && args["white_text"] != true,
                "minimap cannot be combined with other recognition modes"
            );
            let mut spec: crate::recognition::MinimapHeadingSpec =
                serde_json::from_value(raw_minimap.clone())?;
            if let Some(base) = args.get("base_size") {
                scale_minimap_spec(&mut spec, base, t.size)?;
            }
            let validated = spec.validate(t.size)?;
            let area = validated.capture_area;
            let origin = [area[0], area[1]];
            return frames::with_source(&api, &t, false, area, |source| {
                let start = Instant::now();
                let a = source.next()?;
                let first = start.elapsed().as_micros();
                let b = source.next()?;
                let second = start.elapsed().as_micros() - first;
                let minimap = crate::recognition::confirm_minimap_heading(
                    &a.pixels, &b.pixels, &spec, &validated, origin,
                )?;
                Ok(json!({
                    "minimap": minimap,
                    "capture_area": area,
                    "size": t.size,
                    "transport": source.transport_name(),
                    "first_us": first,
                    "second_us": second,
                    "input_authorized": false
                }))
            });
        }
        if let Some(raw_blob) = args.get("color_blob") {
            ensure!(
                args.get("regions").is_none()
                    && args.get("template_reference").is_none()
                    && args.get("search_region").is_none()
                    && args.get("template_scales").is_none()
                    && args.get("template_size").is_none()
                    && args.get("ocr_language").is_none()
                    && args.get("ocr_engine").is_none()
                    && args.get("ocr_query").is_none()
                    && args.get("ocr_queries").is_none()
                    && args.get("mask").is_none()
                    && args["template"] != true
                    && args["white_text"] != true,
                "color_blob cannot be combined with other recognition modes"
            );
            let mut spec: crate::recognition::ColorBlobSpec =
                serde_json::from_value(raw_blob.clone())?;
            if spec.search_region.is_none() && args.get("region").is_some() {
                spec.search_region = Some(recording::map_region(args, t.size)?);
            } else if let Some(sr) = spec.search_region
                && let Some(base) = args.get("base_size")
            {
                spec.search_region = Some(recording::map_region(
                    &json!({"region": sr, "base_size": base}),
                    t.size,
                )?);
            } else if args.get("base_size").is_some() {
                anyhow::bail!("base_size requires region or color_blob.search_region");
            }
            let area = spec.validate(t.size)?;
            let local = [0, 0, area[2], area[3]];
            let origin = [area[0], area[1]];
            return frames::with_source(&api, &t, false, area, |source| {
                let start = Instant::now();
                let a = source.next()?;
                let first = start.elapsed().as_micros();
                let b = source.next()?;
                let second = start.elapsed().as_micros() - first;
                let blob = crate::recognition::confirm_color_blob(
                    &a.pixels, &b.pixels, &spec, local, origin,
                )?;
                Ok(json!({
                    "color_blob": blob,
                    "search_region": area,
                    "size": t.size,
                    "transport": source.transport_name(),
                    "first_us": first,
                    "second_us": second,
                    "input_authorized": false
                }))
            });
        }
        if let Some(raw_list) = args.get("regions") {
            ensure!(
                args.get("region").is_none()
                    && args.get("template_reference").is_none()
                    && args.get("search_region").is_none()
                    && args.get("template_scales").is_none()
                    && args.get("template_size").is_none()
                    && args.get("ocr_language").is_none()
                    && args.get("ocr_engine").is_none()
                    && args.get("ocr_query").is_none()
                    && args.get("ocr_queries").is_none()
                    && args.get("mask").is_none(),
                "regions cannot be combined with single-region search/mask/ocr options"
            );
            let default_white = args["white_text"] == true;
            let default_template = args["template"] == true;
            let base_size = args.get("base_size");
            let items = raw_list.as_array().context("regions must be an array")?;
            ensure!(
                (1..=32).contains(&items.len()),
                "regions must have 1..=32 entries"
            );
            struct Spec {
                id: Option<String>,
                region: [u32; 4],
                white_text: bool,
                mask: Option<[u32; 4]>,
                template: bool,
            }
            let mut specs = Vec::with_capacity(items.len());
            let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0u32, 0u32);
            for item in items {
                let (id, raw_region, white_text, mask, template) = if item.is_array() {
                    (None, item.clone(), default_white, None, default_template)
                } else if let Some(obj) = item.as_object() {
                    ensure!(
                        obj.keys().all(|k| matches!(
                            k.as_str(),
                            "id" | "region" | "white_text" | "mask" | "template"
                        )),
                        "invalid regions item field"
                    );
                    let id = match obj.get("id") {
                        Some(v) => Some(
                            v.as_str()
                                .context("regions[].id must be string")?
                                .to_owned(),
                        ),
                        None => None,
                    };
                    let raw_region = obj
                        .get("region")
                        .cloned()
                        .context("regions[].region required")?;
                    let wt = obj
                        .get("white_text")
                        .map(|v| v.as_bool().context("regions[].white_text must be boolean"))
                        .transpose()?
                        .unwrap_or(default_white);
                    let m = obj
                        .get("mask")
                        .cloned()
                        .map(serde_json::from_value)
                        .transpose()?;
                    let tpl = obj
                        .get("template")
                        .map(|v| v.as_bool().context("regions[].template must be boolean"))
                        .transpose()?
                        .unwrap_or(default_template);
                    (id, raw_region, wt, m, tpl)
                } else {
                    anyhow::bail!("each regions entry must be [x,y,w,h] or an object");
                };
                let mut map_arg = json!({"region": raw_region});
                if let Some(bs) = base_size {
                    map_arg["base_size"] = bs.clone();
                }
                let region = recording::map_region(&map_arg, t.size)?;
                let [x, y, w, h] = region;
                ensure!(
                    (8..=512).contains(&w)
                        && (8..=512).contains(&h)
                        && x.saturating_add(w) <= t.size[0]
                        && y.saturating_add(h) <= t.size[1]
                        && (!white_text || (w >= 32 && h >= 12)),
                    "invalid region size"
                );
                crate::event::validate_mask(region, white_text, mask, None)?;
                crate::recognition::validate_mode(
                    region,
                    white_text,
                    mask.is_some(),
                    template,
                    None,
                )?;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + w);
                bottom = bottom.max(y + h);
                specs.push(Spec {
                    id,
                    region,
                    white_text,
                    mask,
                    template,
                });
            }
            let area = [left, top, right - left, bottom - top];
            return frames::with_source(&api, &t, false, area, |source| {
                let start = Instant::now();
                let a = source.next()?;
                let first = start.elapsed().as_micros();
                let b = source.next()?;
                let second = start.elapsed().as_micros() - first;
                let mut out = Vec::with_capacity(specs.len());
                for s in &specs {
                    let local = [
                        s.region[0] - area[0],
                        s.region[1] - area[1],
                        s.region[2],
                        s.region[3],
                    ];
                    let mut entry = json!({
                        "region": s.region,
                        "white_text": s.white_text,
                    });
                    if let Some(id) = &s.id {
                        entry["id"] = json!(id);
                    }
                    if let Some(mask) = s.mask {
                        entry["mask"] = json!(mask);
                    }
                    if s.template {
                        let ca = image::imageops::crop_imm(
                            &a.pixels, local[0], local[1], local[2], local[3],
                        )
                        .to_image();
                        let cb = image::imageops::crop_imm(
                            &b.pixels, local[0], local[1], local[2], local[3],
                        )
                        .to_image();
                        match crate::recognition::observe(&ca, &cb, None) {
                            Ok(mut res) => {
                                recording::locate(&mut res, s.region[0], s.region[1], t.size);
                                entry["stable"] = json!(true);
                                if let Some(map) = res.as_object() {
                                    for (k, v) in map {
                                        if k != "region" {
                                            entry[k] = v.clone();
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                entry["stable"] = json!(false);
                                entry["error"] = json!(err.to_string());
                            }
                        }
                    } else {
                        let ha = anchor(&a.pixels, local, s.white_text, s.mask)?;
                        let hb = anchor(&b.pixels, local, s.white_text, s.mask)?;
                        match (ha, hb) {
                            (Some(h1), Some(h2)) if h1 == h2 => {
                                entry["stable"] = json!(true);
                                entry["sha256"] = json!(h1);
                            }
                            (None, _) | (_, None) => {
                                entry["stable"] = json!(false);
                                entry["error"] = json!("insufficient text contrast");
                            }
                            _ => {
                                entry["stable"] = json!(false);
                                entry["error"] = json!("unstable region");
                            }
                        }
                    }
                    out.push(entry);
                }
                Ok(json!({
                    "regions": out,
                    "area": area,
                    "size": t.size,
                    "transport": source.transport_name(),
                    "first_us": first,
                    "second_us": second,
                    "input_authorized": false
                }))
            });
        }
        let has_ocr_query = args.get("ocr_query").is_some() || args.get("ocr_queries").is_some();
        let ocr_scale = crate::recognition::parse_ocr_scale(args.get("ocr_scale"))?;
        let ocr_engine = crate::recognition::OcrEngineMode::parse(args.get("ocr_engine"))?;
        let explicit_ocr_engine = args.get("ocr_engine").is_some();
        let effective_ocr_lang = args
            .get("ocr_language")
            .and_then(Value::as_str)
            .or_else(|| {
                if ocr_engine == crate::recognition::OcrEngineMode::Onnx
                    || (has_ocr_query && crate::ocr_onnx::models_present())
                {
                    Some("multi")
                } else {
                    None
                }
            });
        if has_ocr_query || ocr_scale.is_some() || explicit_ocr_engine {
            ensure!(
                effective_ocr_lang.is_some(),
                "ocr_query/ocr_queries/ocr_scale/ocr_engine requires ocr_language (or ocr_engine: \"onnx\")"
            );
        }
        if let Some(lang) = effective_ocr_lang {
            let mapped_region = if args.get("region").is_some() {
                Some(recording::map_region(args, t.size)?)
            } else {
                None
            };
            let large_region = mapped_region.is_some_and(|[_, _, w, h]| w > 512 || h > 512);
            if mapped_region.is_none() || has_ocr_query || large_region {
                ensure!(
                    args.get("template_reference").is_none()
                        && args.get("search_region").is_none()
                        && args.get("template_scales").is_none()
                        && args.get("template_size").is_none()
                        && args.get("mask").is_none()
                        && args["template"] != true,
                    "ocr locator cannot be combined with template or mask options"
                );
                let area = match mapped_region {
                    Some(r) => {
                        ensure!(
                            r[2] >= 8
                                && r[3] >= 8
                                && r[0].saturating_add(r[2]) <= t.size[0]
                                && r[1].saturating_add(r[3]) <= t.size[1],
                            "OCR region outside window or too small"
                        );
                        r
                    }
                    None => {
                        ensure!(args.get("base_size").is_none(), "base_size requires region");
                        [0, 0, t.size[0], t.size[1]]
                    }
                };
                let white_text = args["white_text"] == true;
                crate::recognition::validate_mode(area, white_text, false, false, Some(lang))?;
                crate::recognition::resolve_ocr_scale(area[2], area[3], ocr_scale)?;
                let mut queries = Vec::new();
                if let Some(q) = args.get("ocr_query").and_then(Value::as_str) {
                    ensure!(!q.trim().is_empty(), "ocr_query must not be empty");
                    queries.push(q.to_owned());
                }
                if let Some(arr) = args.get("ocr_queries").and_then(Value::as_array) {
                    ensure!(
                        (1..=16).contains(&arr.len()),
                        "ocr_queries must have 1..=16 entries"
                    );
                    for v in arr {
                        let s = v.as_str().context("ocr_queries entries must be strings")?;
                        ensure!(!s.trim().is_empty(), "ocr_queries entry must not be empty");
                        queries.push(s.to_owned());
                    }
                }
                return frames::with_source(&api, &t, false, area, |source| {
                    let start = Instant::now();
                    let a = source.next()?;
                    let b = source.next()?;
                    let mut out = crate::recognition::observe_ocr_find(
                        &a.pixels,
                        &b.pixels,
                        lang,
                        white_text,
                        [area[0], area[1]],
                        t.size,
                        &queries,
                        ocr_scale,
                        ocr_engine,
                    )?;
                    out["frames"] = json!(2);
                    if args["include_image"] == true {
                        let shot = crate::vision::encode_existing_frame(
                            b.pixels,
                            &t,
                            source.transport_name(),
                            b.meta["capturedAtMs"].clone(),
                            area,
                            args,
                        )?;
                        out.as_object_mut()
                            .unwrap()
                            .extend(shot.as_object().unwrap().clone());
                    }
                    if args["include_status"] == true {
                        let state = crate::admin::state(&json!({}))?;
                        let status = &snapshot;
                        let channel = status["channels"]
                            .as_array()
                            .and_then(|rows| rows.iter().find(|row| row["id"] == t.channel_id))
                            .context("missing channel")?;
                        out["status"] = json!({"admin":state,"channel_id":t.channel_id,"process_exe":t.process_exe,"state":channel["state"],"agent_online":channel["agentOnline"],"ready":channel["mcpReady"],"client_mode":channel["clientMode"],"queue_running":status["queue"]["isRunning"],"control_allowed":status["controlAllowed"]});
                    }
                    out["region"] = json!(area);
                    out["size"] = json!(t.size);
                    out["transport"] = json!(source.transport_name());
                    out["elapsed_us"] = json!(start.elapsed().as_micros());
                    Ok(out)
                });
            }
        }
        ensure!(args.get("region").is_some(), "region or regions required");
        let region = recording::map_region(args, t.size)?;
        let [x, y, w, h] = region;
        let white_text: bool = args
            .get("white_text")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or(false);
        let mask = args
            .get("mask")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?;
        ensure!(
            (8..=512).contains(&w)
                && (8..=512).contains(&h)
                && x.saturating_add(w) <= t.size[0]
                && y.saturating_add(h) <= t.size[1]
                && (!white_text || (w >= 32 && h >= 12)),
            "invalid region size"
        );
        crate::event::validate_mask(region, white_text, mask, None)?;
        let template = args["template"] == true;
        let language = effective_ocr_lang;
        let template_reference: Option<crate::recognition::Template> = args
            .get("template_reference")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?;
        let template_size: Option<[u32; 2]> = args
            .get("template_size")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?;
        let search_region: Option<[u32; 4]> = args
            .get("search_region")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?;
        let template_scales: Option<Vec<f32>> = args
            .get("template_scales")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?;
        ensure!(
            template_reference.is_some()
                || (template_scales.is_none()
                    && template_size.is_none()
                    && search_region.is_none()),
            "template_reference required"
        );
        if template_reference.is_some() {
            ensure!(
                !template && !white_text && language.is_none() && mask.is_none(),
                "conflicting template search"
            );
            ensure!(
                template_size.is_some() && search_region.is_some(),
                "template search requires size and region"
            );
        }
        let source_region = search_region.unwrap_or(region);
        crate::recognition::validate_mode(region, white_text, mask.is_some(), template, language)?;
        return frames::with_source(&api, &t, false, source_region, |source| {
            let start = Instant::now();
            if let (Some(reference), Some(size), Some(_search)) =
                (&template_reference, template_size, search_region)
            {
                let local = [0, 0, source_region[2], source_region[3]];
                let search = |image: &RgbImage| {
                    if let Some(scales) = &template_scales {
                        crate::recognition::Template::search_template_multiscale(
                            reference, image, size, local, scales,
                        )
                    } else {
                        crate::recognition::Template::search_template(reference, image, size, local)
                    }
                };
                let mut a = search(&source.next()?.pixels)?;
                let b = search(&source.next()?.pixels)?;
                ensure!(
                    a["region"] == b["region"]
                        && a["matched"] == b["matched"]
                        && a["ambiguous"] == b["ambiguous"],
                    "unstable template position"
                );
                a["second_score"] = b["score"].clone();
                if let Some(r) = a["region"].as_array_mut() {
                    r[0] = json!(r[0].as_u64().unwrap_or(0) + u64::from(source_region[0]));
                    r[1] = json!(r[1].as_u64().unwrap_or(0) + u64::from(source_region[1]));
                }
                return Ok(
                    json!({"template_search":a,"size":t.size,"transport":source.transport_name(),"input_authorized":false}),
                );
            }
            if template || language.is_some() {
                let a = source.next()?;
                let b = source.next()?;
                let mut result = crate::recognition::observe_with_engine(
                    &a.pixels,
                    &b.pixels,
                    language.map(|tag| (tag, white_text)),
                    ocr_scale,
                    ocr_engine,
                )?;
                recording::locate(&mut result, x, y, t.size);
                result["region"] = json!(region);
                result["size"] = json!(t.size);
                result["transport"] = json!(source.transport_name());
                result["elapsed_us"] = json!(start.elapsed().as_micros());
                result["input_authorized"] = json!(false);
                return Ok(result);
            }
            let sample = |frame: Frame| {
                anchor(&frame.pixels, [0, 0, w, h], white_text, mask)?
                    .context("insufficient text contrast")
            };
            let hash = sample(source.next()?)?;
            let first = start.elapsed().as_micros();
            ensure!(hash == sample(source.next()?)?, "unstable region");
            let mut result = json!({"region":region,"white_text":white_text,"sha256":hash,"size":t.size,"transport":source.transport_name(),"input_authorized":false,"first_us":first,"second_us":start.elapsed().as_micros()-first});
            if let Some(mask) = mask {
                result["mask"] = json!(mask);
            }
            Ok(result)
        });
    }
    if name == "event_watch"
        && let Some(alternatives) = args["alternatives"].as_array()
    {
        ensure!(
            (1..=7).contains(&alternatives.len()) && args.get("candidate").is_none(),
            "expected 1..=7 additional reviewed packs"
        );
        let mut choices = Vec::new();
        for item in std::iter::once(args).chain(alternatives) {
            let id = queue::id(&item["pack"])?;
            let program = crate::plugins::get(id)?.program()?;
            ensure!(
                item["digest"] == program.digest && program.graphs[id].size == Some(t.size),
                "pack digest or size mismatch"
            );
            choices.push(configure_overlays(program, adaptive));
        }
        let first = &choices[0];
        let game = first.graphs[&first.name]
            .game_name
            .as_deref()
            .context("missing game name")?;
        ensure!(
            choices
                .iter()
                .all(|p| p.graphs[&p.name].game_name.as_deref() == Some(game)),
            "cross-game selection forbidden"
        );
        channel_ready(&api, &t.channel_id, false, false)?;
        let area =
            crate::modules::nodes_area(choices.iter().flat_map(|p| &p.graphs[&p.name].nodes))?;
        return frames::with_source(&api, &t, false, area, |source| {
            let select = |img: &RgbImage| -> Result<Value> {
                let mut selected = None;
                for p in &choices {
                    let g = &p.graphs[&p.name];
                    for n in &g.nodes {
                        if n.call.is_none() && matches_node(n, img, area)? {
                            ensure!(
                                selected.is_none()
                                    && g.entries.contains(&n.id)
                                    && n.click.is_some(),
                                "ambiguous or non-entry screen; handoff"
                            );
                            selected = Some(
                                json!({"mode":"watch","pack":p.name,"digest":p.digest,"node":n.id,"click":n.click,"reason":"before_click","frames":2,"input_authorized":false,"rewards_verified":false}),
                            );
                        }
                    }
                }
                selected.context("unknown screen; handoff")
            };
            let a = select(&source.next()?.pixels)?;
            let b = select(&source.next()?.pixels)?;
            ensure!(a == b, "unstable entry; handoff");
            Ok(b)
        });
    }
    let key = queue::id(&args["pack"])?;
    let program = if let Some(pin) = args.get("candidate") {
        ensure!(!live || full, "candidates are read-only");
        let b = crate::repair::candidate(pin)?;
        ensure!(b.meta.id == key, "candidate id mismatch");
        b.program()?
    } else {
        crate::plugins::get(key)?.program()?
    };
    let program = configure_overlays(program, adaptive);
    let digest_ok = match args.get("digest") {
        Some(d) => d == &json!(program.digest),
        None => full,
    };
    let confirm_ok = match args.get("confirm_input") {
        Some(v) => v == &json!(true),
        None => full,
    };
    ensure!(
        digest_ok
            && (name == "event_watch"
                || (live && confirm_ok && (full || t.approved.get(key) == Some(&program.digest)))),
        "local digest approval required"
    );
    let graph = &program.graphs[key];
    let max_budget = crate::repair::max_budget(full);
    ensure!(
        graph.size == Some(t.size) && graph.budget <= max_budget,
        "visual pack or smaller budget required"
    );
    let timeout_secs = match args.get("timeout_secs").and_then(Value::as_u64) {
        Some(secs) => {
            ensure!((1..=600).contains(&secs), "timeout_secs must be 1..=600");
            secs
        }
        None if full => 300,
        None => 60,
    };
    let allow_busy_queue = full && args["allow_busy_queue"] == true;
    let ignore_loop = full && args["ignore_loop"] == true;
    let segments = args
        .get("max_segments")
        .map(|v| v.as_u64().unwrap_or(0))
        .unwrap_or(1);
    ensure!((1..=4).contains(&segments), "max_segments must be 1..=4");
    if segments > 1 {
        ensure!(
            live && full
                && args["confirm_input"] == true
                && args.get("digest").is_some()
                && args.get("candidate").is_none()
                && !allow_busy_queue
                && !ignore_loop
                && program.graphs.len() == 1
                && graph.entries.len() == 1
                && graph
                    .nodes
                    .iter()
                    .all(|n| n.key.is_none() && n.call.is_none()),
            "continuous mode requires a pinned standalone click graph, full access and explicit confirmation"
        );
    }
    let mut cursor = crate::modules::Cursor::new(&program)?;
    if segments > 1 {
        ensure!(
            graph.nodes.iter().all(|n| {
                if n.id == graph.entries[0] {
                    n.skill.as_deref() == Some("click")
                        && !n.next.is_empty()
                        && !n.next.contains(&graph.entries[0])
                } else {
                    n.skill.as_deref() == Some("click_handoff") && n.next.is_empty()
                }
            }),
            "expected two-step click and confirm graph"
        );
    }
    let area = cursor.step_area(None)?;
    let stop = root.join("STOP");
    ensure!(!stop.try_exists()?, "stopped");
    let fallback = args.get("candidate").is_none() && crate::repair::enabled()?;
    if live {
        crate::channel::prepare_mode(&api, &t.channel_id, full)?;
        channel_ready(&api, &t.channel_id, !allow_busy_queue, true)?;
    }
    let proto = api.protocol()?;
    let v2_target = if live && !proto.window_input_v1 && proto.input_v2 {
        Some(V2InputTarget {
            channel_id: t.channel_id.clone(),
            process_exe: t.process_exe.clone(),
            window_ref: t.window_ref.clone(),
            client_origin: t.client_origin,
            has_window_tool: proto.window_v2,
            has_stop_tool: proto.stop_v2,
            activated: false,
        })
    } else {
        None
    };
    let mut monitor = crate::monitor::Run::begin(&t.alias, name, key, &program.digest)?;
    monitor.set_cache_frames(args["cache_frames"] == true);
    monitor.area(area);
    let cancel = monitor.cancel_path()?;
    let result = frames::with_source(&api, &t, live, area, |source| {
        let mut previous: Option<&crate::event::Node> = None;
        let mut frames = 0u32;
        let mode = if live { "live" } else { "watch" };
        let transport = source.transport_name();
        let mut trace = vec![];
        let mut segment = 1;
        let start = Instant::now();
        let check = || -> Result<()> {
            ensure!(!cancel.try_exists()?, "cancelled by user");
            ensure!(
                start.elapsed() < Duration::from_secs(timeout_secs) && !stop.try_exists()?,
                "stopped or expired"
            );
            Ok(())
        };
        with_input_mode(&api, &guard, v2_target.clone(), |input| {
            loop {
                check()?;
                let step_area = cursor.step_area(previous)?;
                source.set_area(step_area)?;
                monitor.area(step_area);
                monitor.position(cursor.position());
                monitor.check_transition()?;
                let a = monitor.timed("capture", || input.frame(source))?;
                frames += 1;
                monitor.frame_image(frames, &a.pixels)?;
                check()?;
                monitor.check_transition()?;
                if let Some(last) = previous
                    && matches_node(last, &a.pixels, step_area)?
                {
                    for other in &cursor.graph().nodes {
                        if other.call.is_none()
                            && !std::ptr::eq(other, last)
                            && node_within_area(other, step_area)
                        {
                            ensure!(
                                !matches_node(other, &a.pixels, step_area)?,
                                "ambiguous transition; handoff"
                            );
                        }
                    }
                    monitor.old_frame();
                    continue;
                }
                let graph = cursor.graph();
                let node = match monitor.timed("recognition", || hit(graph, &a.pixels, step_area)) {
                    Ok(node) => node,
                    Err(err)
                        if monitor.in_transition()
                            && err.to_string() == "unknown screen; handoff" =>
                    {
                        monitor.transient_frame();
                        continue;
                    }
                    Err(err) => return Err(err),
                };
                monitor.focus(node);
                ensure!(cursor.accepts(&node.id), "unexpected state; handoff");
                monitor.check_transition()?;
                let b = monitor.timed("capture", || input.frame(source))?;
                frames += 1;
                monitor.frame_image(frames, &b.pixels)?;
                check()?;
                monitor.check_transition()?;
                if let Some(last) = previous {
                    ensure!(
                        !matches_node(last, &b.pixels, step_area)?,
                        "previous screen returned; handoff"
                    );
                }
                ensure!(
                    monitor
                        .timed("confirmation", || hit(graph, &b.pixels, step_area))?
                        .id
                        == node.id,
                    "unstable screen; handoff"
                );
                check()?;
                monitor.confirm_transition(cursor.label(node))?;
                monitor.node(cursor.label(node));
                monitor.event(
                    "recognition",
                    json!({"node":cursor.label(node),"frame":frames}),
                );
                if node.skill.is_none() {
                    previous = None;
                    if !cursor.finish()? {
                        continue;
                    }
                    return Ok(
                        json!({"mode":mode,"transport":transport,"reason":"confirmed","graph_terminal":node.id,"trace":trace,"frames":frames,"elapsed_us":start.elapsed().as_micros(),"rewards_verified":false}),
                    );
                }
                monitor.timed("decision", || {
                    ensure!(cursor.available(), "budget exhausted");
                    Ok(())
                })?;
                if !ignore_loop
                    && monitor.should_stop_for_loop(&cursor.label(node), node.skill.as_deref())
                {
                    anyhow::bail!("repeated action; handoff");
                }
                let mut receipt = None;
                let limit = if let Some(point) = node.click {
                    if !live {
                        return Ok(
                            json!({"mode":mode,"transport":transport,"reason":"before_click","node":cursor.label(node),"click":point,"preposition":node.preposition,"atomic_click":node.atomic_click,"trace":trace,"frames":frames,"elapsed_us":start.elapsed().as_micros(),"input_authorized":false,"rewards_verified":false}),
                        );
                    }
                    channel_ready(&api, &t.channel_id, !allow_busy_queue, true)?;
                    check()?;
                    let mut control = b.meta;
                    if node.preposition {
                        if node.atomic_click && input.v2.is_none() {
                            let caps = send(&api, &control, "capabilities", json!({}))?;
                            require_atomic(&caps, &t.transport)?;
                            check()?;
                        }
                        monitor.timed("move", || {
                            input.acquire(&control)?;
                            check()?;
                            input.position(&control, point, node.atomic_click)
                        })?;
                        if input.v2.is_some() {
                            source.reopen_after_input()?;
                        }
                        for _ in 0..2 {
                            check()?;
                            let hover = monitor.timed("hover_capture", || input.frame(source))?;
                            frames += 1;
                            monitor.frame_image(frames, &hover.pixels)?;
                            check()?;
                            if let Some(last) = previous {
                                ensure!(
                                    !matches_node(last, &hover.pixels, step_area)?,
                                    "previous screen returned; handoff"
                                );
                            }
                            ensure!(
                                monitor
                                    .timed("hover_check", || hit(graph, &hover.pixels, step_area))?
                                    .id
                                    == node.id,
                                "target changed after move; no click"
                            );
                            control = hover.meta;
                        }
                        channel_ready(&api, &t.channel_id, !allow_busy_queue, true)?;
                        check()?;
                    }
                    if node.atomic_click {
                        receipt = Some(monitor.timed("input", || input.atomic(&control, point))?);
                    } else {
                        input.fence = None;
                        monitor.timed("input", || {
                            input.acquire(&control)?;
                            check()?;
                            input.press(&control, point)
                        })?;
                    }
                    2000
                } else if let Some(key) = node.key.as_deref() {
                    if !live {
                        return Ok(
                            json!({"mode":mode,"transport":transport,"reason":"before_key","node":cursor.label(node),"key":key,"trace":trace,"frames":frames,"elapsed_us":start.elapsed().as_micros(),"input_authorized":false,"rewards_verified":false}),
                        );
                    }
                    channel_ready(&api, &t.channel_id, !allow_busy_queue, true)?;
                    check()?;
                    input.fence = None;
                    monitor.timed("input", || {
                        input.acquire(&b.meta)?;
                        check()?;
                        input.tap(&b.meta, key)
                    })?;
                    2000
                } else {
                    ensure!(node.skill.as_deref() == Some("wait"), "unsupported action");
                    15000
                };
                let dispatched = Instant::now();
                trace.push(cursor.label(node));
                if let Err(error) = monitor.action(node.skill.as_deref(), frames, receipt.as_ref())
                {
                    input.uncertain = true;
                    return Err(error.context("action journal failed; do not retry"));
                }
                // Dispatch already succeeded. Publish the receipt before any fallible observation.
                if input.v2.is_some()
                    && (node.click.is_some() || node.key.is_some())
                    && let Err(error) =
                        monitor.timed("post_capture", || source.reopen_after_input())
                {
                    let mut out = monitor.handoff("post_input_capture_failed".into());
                    out["trace"] = json!(trace);
                    out["frames"] = json!(frames);
                    out["transport"] = json!(transport);
                    capture_handoff(&mut out, error);
                    return Ok(out);
                }
                if matches!(node.skill.as_deref(), Some("click_handoff" | "key_handoff")) {
                    // Only an explicitly pinned two-step root can resume a handoff.
                    let post_area = crate::modules::nodes_area([node])?;
                    source.set_area(post_area)?;
                    monitor.area(post_area);
                    let mut still_visible = [false; 2];
                    let can_resume =
                        segment < segments && trace.len() + 2 <= program.graphs[key].budget;
                    let transition_limit =
                        Duration::from_millis(node.transition_ms.unwrap_or(limit));
                    loop {
                        for visible in &mut still_visible {
                            check()?;
                            let post = monitor.timed("post_capture",||input.frame(source)).map_err(|error| {
                        anyhow::anyhow!(
                            "input released; post-action observation failed; do not retry: {error}"
                        )
                    })?;
                            frames += 1;
                            monitor.frame_image(frames, &post.pixels)?;
                            *visible = monitor.timed("post_check", || {
                                matches_node(node, &post.pixels, post_area)
                            })?;
                        }
                        if !can_resume
                            || still_visible == [false, false]
                            || dispatched.elapsed() >= transition_limit
                        {
                            break;
                        }
                    }
                    let screen_changed = post_action_changed(still_visible);
                    if can_resume
                        && dispatched.elapsed() < transition_limit
                        && still_visible == [false, false]
                    {
                        cursor.resume_entry()?;
                        previous = Some(node);
                        segment += 1;
                        monitor.start_transition(
                            dispatched,
                            node.transition_ms.unwrap_or(limit),
                            cursor.position(),
                        );
                        continue;
                    }
                    return Ok(json!({
                        "mode": mode,
                        "transport": transport,
                        "reason": if node.key.is_some() { "after_key_handoff" } else { "after_click_handoff" },
                        "handoff": true,
                        "input_dispatched": true,
                        "screen_changed": screen_changed,
                        "progress_confirmed": false,
                        "atomic_receipt":receipt,
                        "segments": segment,
                        "source_matches": still_visible,
                        "trace": trace,
                        "frames": frames,
                        "elapsed_us": start.elapsed().as_micros(),
                        "rewards_verified": false
                    }));
                }
                previous = Some(node);
                cursor.advance(node)?;
                monitor.start_transition(
                    dispatched,
                    node.transition_ms.unwrap_or(limit),
                    cursor.position(),
                );
            }
        })
    });
    monitor.stop_transition();
    // Both the lease and stream have been closed at this point. Never convert delivery or permission errors.
    let result = match result {
        Err(ref error)
            if fallback
                && crate::repair::recoverable(error)
                && !guard.try_exists()?
                && !cancel.try_exists()?
                && !stop.try_exists()? =>
        {
            Ok(monitor.handoff(error.to_string()))
        }
        Ok(mut v)
            if fallback
                && v["handoff"] == true
                && !guard.try_exists()?
                && !cancel.try_exists()?
                && !stop.try_exists()? =>
        {
            let extra = monitor.handoff(v["reason"].as_str().unwrap_or_default().to_owned());
            for (k, value) in extra.as_object().unwrap() {
                if v.get(k).is_none() {
                    v[k] = value.clone();
                }
            }
            Ok(v)
        }
        other => other,
    };
    if let Some(pin) = args.get("candidate") {
        monitor.mark_candidate(pin);
    }
    let recorded = monitor.finish(&result);
    let _ = fs::remove_file(cancel);
    if let Err(error) = recorded {
        let reason = result
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        return Err(error.context(format!(
            "{reason}; monitor unavailable; do not repeat input"
        )));
    }
    let mut output = result?;
    monitor.attach_transition(&mut output);
    Ok(output)
}

fn channel_lock_key(channel_id: &str) -> String {
    if !channel_id.is_empty()
        && channel_id.len() <= 64
        && channel_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        channel_id.to_owned()
    } else {
        let hex = format!("{:x}", Sha256::digest(channel_id.as_bytes()));
        format!("ch_{}", &hex[..16])
    }
}

pub(crate) fn input_pending_path(
    root: &std::path::Path,
    channel_id: Option<&str>,
) -> std::path::PathBuf {
    let dir = root.join("runs/rust-daily");
    match channel_id.filter(|s| !s.is_empty()) {
        Some(ch) => dir.join(format!("input.{}.pending", channel_lock_key(ch))),
        None => dir.join("input.pending"),
    }
}

pub(crate) fn list_input_pending_paths(root: &std::path::Path) -> Result<Vec<std::path::PathBuf>> {
    let dir = root.join("runs/rust-daily");
    let mut paths = Vec::new();
    let legacy = dir.join("input.pending");
    if legacy.try_exists()? {
        paths.push(legacy);
    }
    if dir.try_exists()? {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(s) = name.to_str() else {
                continue;
            };
            if s.starts_with("input.") && s.ends_with(".pending") && s != "input.pending" {
                paths.push(entry.path());
            }
        }
    }
    paths.sort();
    Ok(paths)
}

pub(crate) fn has_any_input_pending(root: &std::path::Path) -> Result<bool> {
    Ok(!list_input_pending_paths(root)?.is_empty())
}

pub(crate) fn clear_or_reject_pending(
    root: &std::path::Path,
    channel_id: &str,
    force: bool,
) -> Result<std::path::PathBuf> {
    let scoped = input_pending_path(root, Some(channel_id));
    for candidate in [input_pending_path(root, None), scoped.clone()] {
        if candidate.try_exists()? {
            if force {
                fs::remove_file(&candidate)?;
            } else {
                anyhow::bail!(
                    "input.pending exists; pass force:true or call admin_state clear:[input_pending]"
                );
            }
        }
    }
    Ok(scoped)
}

pub(crate) fn dispatch_lock_for(root: &std::path::Path, channel_id: Option<&str>) -> Result<File> {
    let dir = root.join("runs/rust-daily");
    fs::create_dir_all(&dir)?;
    let filename = match channel_id.filter(|s| !s.is_empty()) {
        Some(ch) => format!("dispatch.{}.lock", channel_lock_key(ch)),
        None => "dispatch.lock".to_owned(),
    };
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(filename))?;
    lock.try_lock()?;
    Ok(lock)
}

#[cfg(test)]
pub(crate) fn dispatch_lock(root: &std::path::Path) -> Result<File> {
    dispatch_lock_for(root, None)
}

pub(crate) fn dispatch_guard_for(
    root: &std::path::Path,
    channel_id: Option<&str>,
) -> Result<(File, std::path::PathBuf)> {
    let dir = root.join("runs/rust-daily");
    let lock = dispatch_lock_for(root, channel_id)?;
    let legacy = input_pending_path(root, None);
    let guard = input_pending_path(root, channel_id);
    ensure!(
        !legacy.try_exists()?
            && !guard.try_exists()?
            && !dir.join("pending.json").try_exists()?
            && !root.join("runs/daily/pending-scope.json").try_exists()?,
        "unresolved operation"
    );
    Ok((lock, guard))
}

#[cfg(test)]
pub(crate) fn dispatch_guard(root: &std::path::Path) -> Result<(File, std::path::PathBuf)> {
    dispatch_guard_for(root, None)
}

#[test]
fn dispatch_requires_idle_and_no_pending() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (lock, pending) = dispatch_guard(root).unwrap();
    assert!(dispatch_guard(root).is_err());
    drop(lock);
    fs::write(&pending, []).unwrap();
    assert!(dispatch_guard(root).is_err());
    fs::remove_file(pending).unwrap();
    assert!(dispatch_guard(root).is_ok());
}

#[test]
fn dispatch_lock_is_isolated_per_channel() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (lock_a, pending_a) = dispatch_guard_for(root, Some("ch_a")).unwrap();
    assert!(dispatch_guard_for(root, Some("ch_a")).is_err());
    let (lock_b, pending_b) = dispatch_guard_for(root, Some("ch_b")).unwrap();
    assert_ne!(pending_a, pending_b);
    drop(lock_a);
    drop(lock_b);
    fs::write(&pending_a, []).unwrap();
    assert!(dispatch_guard_for(root, Some("ch_a")).is_err());
    assert!(dispatch_guard_for(root, Some("ch_b")).is_ok());
    assert!(has_any_input_pending(root).unwrap());
    fs::remove_file(&pending_a).unwrap();
    assert!(!has_any_input_pending(root).unwrap());
    // Legacy global input.pending still blocks every channel
    let legacy = input_pending_path(root, None);
    fs::write(&legacy, []).unwrap();
    assert!(dispatch_guard_for(root, Some("ch_b")).is_err());
    assert!(dispatch_lock(root).is_ok());
    fs::remove_file(&legacy).unwrap();
}

#[test]
fn queue_busy_only_blocks_matching_or_unscoped_channel() {
    assert!(!queue_blocks_channel(
        &json!({"isRunning": false, "hasAbnormal": false}),
        "20a1dbbf",
        None
    ));
    assert!(!queue_blocks_channel(
        &json!({"isRunning": true, "hasAbnormal": false, "channelId": "1acafc0f"}),
        "20a1dbbf",
        None
    ));
    assert!(!queue_blocks_channel(
        &json!({"isRunning": true, "hasAbnormal": false}),
        "20a1dbbf",
        Some("1acafc0f")
    ));
    assert!(queue_blocks_channel(
        &json!({"isRunning": true, "hasAbnormal": false, "channelId": "20a1dbbf"}),
        "20a1dbbf",
        None
    ));
    assert!(queue_blocks_channel(
        &json!({"isRunning": true, "hasAbnormal": false}),
        "20a1dbbf",
        None
    ));
    assert!(queue_blocks_channel(
        &json!({"isRunning": false, "hasAbnormal": true, "channelId": "1acafc0f"}),
        "20a1dbbf",
        Some("1acafc0f")
    ));
}

#[test]
fn click_handoff_never_marks_progress_confirmed() {
    assert!(!post_action_changed([true, true]));
    assert!(post_action_changed([true, false]));
}

#[test]
fn atomic_click_requires_current_path_position_and_release() {
    let caps = json!({"window_input_version":2,"atomic_click":true,"pointer_feedback":true,"input_frame_sync":true,"max_hold_ms":1000,"input_frame_paths":["yomori_frames:control"]});
    assert!(require_atomic(&caps, &Transport::D3d11).is_ok());
    assert!(require_atomic(&caps, &Transport::Png).is_err());
    let r = json!({"leaseId":"a","input_sequence":7,"position_verified":true,"requested_position":[4,5],"actual_position":[4,5],"clock":"qpc_100ns","interrupted":false,"pressed_at_us":100,"released_at_us":60100,"released_at_100ns":601003,"hold_us":59999});
    assert_eq!(click_receipt(&r, "a", [4, 5], 6).unwrap(), 7);
    assert!(click_receipt(&r, "a", [4, 5], 7).is_err());
    for (k, v) in [
        ("leaseId", json!("b")),
        ("actual_position", json!([5, 5])),
        ("interrupted", json!(true)),
        ("released_at_100ns", Value::Null),
        ("hold_us", json!(3)),
    ] {
        let mut bad = r.clone();
        bad[k] = v;
        assert!(click_receipt(&bad, "a", [4, 5], 6).is_err());
    }
}

#[test]
fn v2_with_input_mode_recreates_guard_when_uncertain() {
    struct NoopBackend;
    impl Backend for NoopBackend {
        fn call(&self, _name: &str, _args: Value) -> Result<Value> {
            Ok(json!({"dispatched": true, "executedAtMs": 1}))
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let guard = dir.path().join("runs/rust-daily/input.pending");
    fs::create_dir_all(guard.parent().unwrap()).unwrap();
    let v2 = V2InputTarget {
        channel_id: "ch1".into(),
        process_exe: None,
        window_ref: None,
        client_origin: [0, 0],
        has_stop_tool: false,
        has_window_tool: false,
        activated: false,
    };
    let res: Result<()> = with_input_mode(&NoopBackend, &guard, Some(v2), |input| {
        input.v2_dispatch(json!({"action":"click","channel":"ch1","x":1,"y":1}))?;
        assert!(!guard.exists());
        input.uncertain = true;
        anyhow::bail!("journal write failed after dispatch")
    });
    assert!(res.is_err());
    assert!(
        guard.exists(),
        "input.pending must be recreated when v2 run exits uncertain"
    );
}

#[test]
fn read_targets_file_surfaces_invalid_json() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("local");
    fs::create_dir_all(&local).unwrap();
    fs::write(local.join("targets.json"), b"{not valid json").unwrap();
    assert!(read_targets_file(dir.path()).is_err());
}

pub(crate) fn scale_minimap_spec(
    spec: &mut crate::recognition::MinimapHeadingSpec,
    base_val: &Value,
    frame_size: [u32; 2],
) -> Result<()> {
    let base: [u32; 2] = serde_json::from_value(base_val.clone())?;
    ensure!(
        (8..=8192).contains(&base[0]) && (8..=8192).contains(&base[1]),
        "invalid base_size"
    );
    let sx = f64::from(frame_size[0]) / f64::from(base[0]);
    let sy = f64::from(frame_size[1]) / f64::from(base[1]);
    let sr = sx.min(sy);
    spec.region = recording::map_region(
        &json!({"region": spec.region, "base_size": base_val}),
        frame_size,
    )?;
    if let Some([cx, cy]) = spec.center {
        spec.center = Some([cx * sx, cy * sy]);
    }
    spec.inner_radius *= sr;
    if let Some(r) = spec.outer_radius {
        spec.outer_radius = Some(r * sr);
    }
    spec.target_min_radius *= sr;
    if let Some(r) = spec.target_max_radius {
        spec.target_max_radius = Some(r * sr);
    }
    if let Some(tb) = &mut spec.target_blob {
        if let Some(r) = tb.search_region {
            tb.search_region = Some(recording::map_region(
                &json!({"region": r, "base_size": base_val}),
                frame_size,
            )?);
        }
        if let Some([rx, ry]) = tb.reference_point {
            tb.reference_point = Some([rx * sx, ry * sy]);
        }
    }
    Ok(())
}

mod align;
mod direct;
mod navigate;
#[cfg(test)]
mod recognition_tests;
mod recording;
mod wait;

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
        window_identity: Some(identity(&row)),
    };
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
    target.window_identity = Some(identity(&row));
    assert!(rebound_ref(&target, &json!({"windows":[row]})).is_err());
}

#[test]
fn failed_post_capture_preserves_dispatch_and_trace() {
    let mut out = json!({"trace":["click"],"results":[{"ok":true}],"rewards_verified":false});
    capture_handoff(&mut out, anyhow::anyhow!("WINDOW_REF_INVALID"));
    assert_eq!(out["trace"], json!(["click"]));
    assert!(
        out["handoff"] == true
            && out["input_dispatched"] == true
            && out["results"][0]["ok"] == true
    );
    assert_eq!(out["reason"], "post_input_capture_failed");
    assert_eq!(out["rewards_verified"], false);
}

//! Window identity and lease ownership belong to Yomori, never to a pack.
use crate::{
    event::Graph,
    packs, queue,
    yomori::{Backend, Local},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::RgbImage;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::Path,
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    channel_id: String,
    process_exe: String,
    adapter_luid: String,
    size: [u32; 2],
    port: u16,
    #[serde(default)]
    approved: std::collections::HashMap<String, String>,
}
struct Frame {
    meta: Value,
    pixels: RgbImage,
}
fn fresh(m: &Value) -> Result<()> {
    let t = m["capturedAtMs"].as_u64().context("missing timestamp")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    ensure!(
        now.checked_sub(t as u128).is_some_and(|d| d < 2000),
        "stale capture"
    );
    Ok(())
}
fn capture(api: &Local, t: &Target, live: bool, previous: Option<&Value>) -> Result<Frame> {
    let access = if live { "control" } else { "observe" };
    let r=api.capture(json!({"channel_id":t.channel_id,"process_exe":t.process_exe,"adapter_luid":t.adapter_luid,"access":access}))?;
    let m = &r["structuredContent"];
    fresh(m)?;
    let [w, h] = t.size;
    ensure!(
        m["channelId"] == t.channel_id
            && m["access"] == access
            && m["forInput"] == live
            && m["width"] == w
            && m["height"] == h
            && m["frameSeq"].as_u64().is_some_and(|s| s > 0)
            && ["windowBinding", "sessionGeneration"]
                .iter()
                .all(|k| m[*k].as_str().is_some_and(|s| !s.is_empty())),
        "invalid window frame"
    );
    if let Some(p) = previous {
        ensure!(
            p["sessionGeneration"] == m["sessionGeneration"]
                && p["windowBinding"] == m["windowBinding"]
                && p["frameSeq"].as_u64() < m["frameSeq"].as_u64(),
            "window changed or reused frame"
        );
    }
    let png = STANDARD.decode(r["content"][0]["data"].as_str().context("missing image")?)?;
    let decoder =
        image::io::Reader::with_format(std::io::Cursor::new(&png), image::ImageFormat::Png);
    ensure!(
        decoder.into_dimensions()? == (w, h),
        "image dimensions changed"
    );
    let pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)?.into_rgb8();
    Ok(Frame {
        meta: m.clone(),
        pixels,
    })
}
pub fn fingerprint(img: &RgbImage, [x, y, w, h]: [u32; 4]) -> Result<String> {
    ensure!(
        (8..=512).contains(&w)
            && (8..=512).contains(&h)
            && x.saturating_add(w) <= img.width()
            && y.saturating_add(h) <= img.height(),
        "region outside window"
    );
    let mut hash = Sha256::new();
    for row in y..y + h {
        let start = ((row * img.width() + x) * 3) as usize;
        hash.update(&img.as_raw()[start..start + 3 * w as usize]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn hit<'a>(g: &'a Graph, img: &RgbImage) -> Result<&'a crate::event::Node> {
    let mut found = None;
    for n in &g.nodes {
        if fingerprint(img, n.region.context("no region")?)?
            == n.sha256.as_deref().context("no digest")?
        {
            ensure!(found.is_none(), "ambiguous screen; handoff");
            found = Some(n)
        }
    }
    found.context("unknown screen; handoff")
}
fn idle(api: &impl Backend, ch: &str, live: bool) -> Result<()> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    ensure!(
        status["queue"]["isRunning"] == false
            && status["queue"]["hasAbnormal"] == false
            && (!live || status["controlAllowed"] == true),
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
    Ok(())
}
fn send(api: &impl Backend, m: &Value, action: &str, extra: Value) -> Result<Value> {
    let mut arg = extra;
    arg["action"] = json!(action);
    arg["channel_id"] = m["channelId"].clone();
    arg["session_generation"] = m["sessionGeneration"].clone();
    if matches!(action, "acquire" | "mouse_down") {
        fresh(m)?;
        arg["window_binding"] = m["windowBinding"].clone();
        arg["frame_seq"] = m["frameSeq"].clone();
    }
    let r = api.call("yomori_window_input", arg)?;
    ensure!(
        r["channelId"] == m["channelId"]
            && r["sessionGeneration"] == m["sessionGeneration"]
            && r["action"] == action,
        "uncertain delivery"
    );
    Ok(r)
}
pub fn click(api: &impl Backend, m: &Value, [x, y]: [u32; 2], guard: &Path) -> Result<()> {
    File::create_new(guard)?.sync_all()?;
    let lease = send(api, m, "acquire", json!({}))?;
    let key = lease["leaseId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("missing lease")?;
    let down = send(
        api,
        m,
        "mouse_down",
        json!({"lease_id":key,"button":"left","x":x,"y":y}),
    );
    let up = send(api, m, "mouse_up", json!({"lease_id":key,"button":"left"}));
    send(api, m, "close", json!({"lease_id":key}))
        .context("release unconfirmed; verify window before recovery")?;
    down?;
    up?;
    fs::remove_file(guard)?;
    Ok(())
}
pub fn run(name: &str, args: &Value) -> Result<Value> {
    let live = name == "event_execute";
    let root = packs::home()?;
    let api = Local::new()?;
    let targets: Value = serde_json::from_reader(
        File::open(root.join("local/targets.json"))
            .context("local target registration required")?,
    )?;
    let t: Target = serde_json::from_value(targets[queue::id(&args["target"])?].clone())?;
    ensure!(
        t.port == api.port
            && queue::token(&t.channel_id)
            && t.size.iter().all(|n| (8..=8192).contains(n))
            && t.process_exe.to_ascii_lowercase().ends_with(".exe")
            && !t.process_exe.contains(['/', ':', '\\'])
            && t.adapter_luid.parse::<i64>()? != 0,
        "invalid target"
    );
    let dir = root.join("runs/rust-daily");
    fs::create_dir_all(&dir)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("dispatch.lock"))?;
    lock.try_lock()?;
    let guard = dir.join("input.pending");
    ensure!(
        !guard.try_exists()?
            && !dir.join("pending.json").try_exists()?
            && !root.join("runs/daily/pending-scope.json").try_exists()?,
        "unresolved operation"
    );
    idle(&api, &t.channel_id, live)?;
    if !live {
        let region = serde_json::from_value(args["region"].clone())?;
        let a = capture(&api, &t, false, None)?;
        sleep(Duration::from_millis(120));
        let b = capture(&api, &t, false, Some(&a.meta))?;
        let hash = fingerprint(&a.pixels, region)?;
        ensure!(hash == fingerprint(&b.pixels, region)?, "unstable region");
        return Ok(json!({"region":region,"sha256":hash,"size":t.size,"input_authorized":false}));
    }
    let pack = packs::call("event_context", args)?;
    let key = queue::id(&args["pack"])?;
    ensure!(
        args["confirm_input"] == true
            && args["digest"] == pack["digest"]
            && t.approved.get(key).is_some_and(|v| pack["digest"] == *v),
        "local digest approval required"
    );
    let graph: Graph = serde_json::from_value(pack["graph"].clone())?;
    ensure!(
        graph.size == Some(t.size) && graph.budget <= 32,
        "visual pack or smaller budget required"
    );
    let mut expected = std::slice::from_ref(&graph.entry);
    let mut trace = vec![];
    let mut last = None;
    let start = Instant::now();
    loop {
        let a = capture(&api, &t, true, last.as_ref())?;
        let node = hit(&graph, &a.pixels)?;
        ensure!(
            expected.contains(&node.id) && trace.last() != Some(&node.id),
            "unexpected or unchanged state; handoff"
        );
        sleep(Duration::from_millis(120));
        let b = capture(&api, &t, true, Some(&a.meta))?;
        ensure!(
            hit(&graph, &b.pixels)?.id == node.id,
            "unstable screen; handoff"
        );
        let Some(point) = node.click else {
            return Ok(
                json!({"mode":"live","graph_terminal":node.id,"trace":trace,"rewards_verified":false}),
            );
        };
        idle(&api, &t.channel_id, true)?;
        ensure!(
            trace.len() < graph.budget
                && start.elapsed() < Duration::from_secs(60)
                && !root.join("STOP").try_exists()?,
            "stopped or budget exhausted"
        );
        click(&api, &b.meta, point, &guard)?;
        trace.push(node.id.clone());
        expected = &node.next;
        last = Some(b.meta);
        sleep(Duration::from_millis(350));
    }
}

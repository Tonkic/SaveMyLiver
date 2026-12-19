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
pub struct Target {
    pub channel_id: String,
    pub process_exe: String,
    pub adapter_luid: String,
    pub size: [u32; 2],
    #[serde(default)]
    pub transport: Transport,
    port: u16,
    #[serde(default)]
    approved: std::collections::HashMap<String, String>,
}
pub struct Frame {
    pub meta: Value,
    pub pixels: RgbImage,
}
pub fn fresh(m: &Value) -> Result<()> {
    let t = m["capturedAtMs"].as_u64().context("missing timestamp")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    ensure!(
        now.checked_sub(t as u128).is_some_and(|d| d < 2000),
        "stale capture"
    );
    Ok(())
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
fn matches_node(n: &crate::event::Node, img: &RgbImage, area: [u32; 4]) -> Result<bool> {
    let [x, y, w, h] = n.region.context("missing region")?;
    Ok(fingerprint(img, [x - area[0], y - area[1], w, h])?
        == n.sha256.as_deref().context("no digest")?)
}
fn hit<'a>(g: &'a Graph, img: &RgbImage, area: [u32; 4]) -> Result<&'a crate::event::Node> {
    let mut found = None;
    for n in &g.nodes {
        if n.call.is_none() && matches_node(n, img, area)? {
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
        let region: [u32; 4] = serde_json::from_value(args["region"].clone())?;
        let [_, _, w, h] = region;
        ensure!(
            (8..=512).contains(&w) && (8..=512).contains(&h),
            "invalid region size"
        );
        return frames::with_source(&api, &t, false, region, |source| {
            let start = Instant::now();
            let hash = fingerprint(&source.next()?.pixels, [0, 0, w, h])?;
            let first = start.elapsed().as_micros();
            ensure!(
                hash == fingerprint(&source.next()?.pixels, [0, 0, w, h])?,
                "unstable region"
            );
            Ok(
                json!({"region":region,"sha256":hash,"size":t.size,"input_authorized":false,"first_us":first,"second_us":start.elapsed().as_micros()-first}),
            )
        });
    }
    let key = queue::id(&args["pack"])?;
    let program = crate::modules::Program::resolve(&packs::directory(), key)?;
    ensure!(
        args["confirm_input"] == true
            && args["digest"] == program.digest
            && t.approved.get(key) == Some(&program.digest),
        "local digest approval required"
    );
    let graph = &program.graphs[key];
    ensure!(
        graph.size == Some(t.size) && graph.budget <= 32,
        "visual pack or smaller budget required"
    );
    let area = program.area()?;
    let mut cursor = crate::modules::Cursor::new(&program)?;
    frames::with_source(&api, &t, true, area, |source| {
        let mut previous = None;
        let mut trace = vec![];
        let start = Instant::now();
        loop {
            ensure!(
                start.elapsed() < Duration::from_secs(60) && !root.join("STOP").try_exists()?,
                "stopped or expired"
            );
            let a = source.next()?;
            if let Some((last, when)) = previous
                && matches_node(last, &a.pixels, area)?
            {
                ensure!(
                    Instant::now().duration_since(when) < Duration::from_secs(2),
                    "unchanged screen; handoff"
                );
                continue;
            }
            let graph = cursor.graph();
            let node = hit(graph, &a.pixels, area)?;
            ensure!(cursor.accepts(&node.id), "unexpected state; handoff");
            let b = source.next()?;
            ensure!(
                hit(graph, &b.pixels, area)?.id == node.id,
                "unstable screen; handoff"
            );
            let Some(point) = node.click else {
                previous = None;
                if !cursor.finish()? {
                    continue;
                }
                return Ok(
                    json!({"mode":"live","graph_terminal":node.id,"trace":trace,"rewards_verified":false}),
                );
            };
            idle(&api, &t.channel_id, true)?;
            ensure!(
                cursor.available()
                    && start.elapsed() < Duration::from_secs(60)
                    && !root.join("STOP").try_exists()?,
                "stopped or budget exhausted"
            );
            click(&api, &b.meta, point, &guard)?;
            trace.push(cursor.label(node));
            previous = Some((node, Instant::now()));
            cursor.advance(node)?;
        }
    })
}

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
fn matches_node(n: &crate::event::Node, img: &RgbImage, area: [u32; 4]) -> Result<bool> {
    let matches = |[x, y, w, h]: [u32; 4],
                   white,
                   mask,
                   digest: &str,
                   template: Option<&crate::recognition::Template>|
     -> Result<bool> {
        let local = [
            x.checked_sub(area[0]).context("anchor outside area")?,
            y.checked_sub(area[1]).context("anchor outside area")?,
            w,
            h,
        ];
        if let Some(template) = template {
            return template.matches(img, local);
        }
        Ok(anchor(img, local, white, mask)?.as_deref() == Some(digest))
    };
    if !matches(
        n.region.context("missing region")?,
        n.white_text,
        n.mask,
        n.sha256.as_deref().context("no digest")?,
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
            a.template.as_ref(),
        )? {
            return Ok(false);
        }
    }
    Ok(true)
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
fn post_action_changed(still_visible: [bool; 2]) -> bool {
    still_visible.iter().any(|visible| !visible)
}
fn channel_ready(
    api: &impl Backend,
    ch: &str,
    require_idle: bool,
    require_control: bool,
) -> Result<()> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    ensure!(
        (!require_idle
            || (status["queue"]["isRunning"] == false && status["queue"]["hasAbnormal"] == false))
            && (!require_control || status["controlAllowed"] == true),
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
fn idle(api: &impl Backend, ch: &str, live: bool) -> Result<()> {
    channel_ready(api, ch, true, live)
}
fn require_atomic(caps: &Value, transport: &Transport) -> Result<()> {
    let path = match transport {
        Transport::D3d11 => "yomori_frames:control",
        Transport::Png => "yomori_window_screenshot:gpu_control",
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

// Closing a Yomori lease advances the input epoch and invalidates the frame source.
// Release each press before observing, but keep the lease until the last observation.
struct Input<'a, B> {
    api: &'a B,
    guard: &'a Path,
    lease: Option<(String, Value, Instant)>,
    uncertain: bool,
    last_click: Option<u64>,
    fence: Option<u64>,
}
impl<B: Backend> Input<'_, B> {
    fn frame(&mut self, source: &mut frames::Source) -> Result<Frame> {
        let f = source.next_with_lease(self.lease.as_ref().map(|l| l.0.as_str()), self.fence)?;
        if let Some((key, _, since)) = &mut self.lease
            && since.elapsed() >= Duration::from_secs(2)
        {
            let now = Instant::now();
            send(self.api, &f.meta, "renew", json!({"lease_id":key}))?;
            *since = now;
        }
        Ok(f)
    }
    fn acquire(&mut self, m: &Value) -> Result<()> {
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
    let mut input = Input {
        api,
        guard,
        lease: None,
        uncertain: false,
        last_click: None,
        fence: None,
    };
    let result = work(&mut input);
    if let Some((key, m, _)) = input.lease {
        send(api, &m, "close", json!({"lease_id":key}))
            .context("release unconfirmed; verify window before recovery")?;
        if !input.uncertain {
            fs::remove_file(guard)?;
        }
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
pub(crate) fn registered(root: &Path, api: &Local, alias: &Value) -> Result<Target> {
    let targets: Value = serde_json::from_reader(
        File::open(root.join("local/targets.json"))
            .context("local target registration required")?,
    )?;
    let t: Target = serde_json::from_value(targets[queue::id(alias)?].clone())?;
    ensure!(
        t.port == api.port
            && queue::token(&t.channel_id)
            && t.size.iter().all(|n| (8..=8192).contains(n))
            && t.process_exe.to_ascii_lowercase().ends_with(".exe")
            && !t.process_exe.contains(['/', ':', '\\'])
            && t.adapter_luid.parse::<i64>()? != 0,
        "invalid target"
    );
    Ok(t)
}
pub fn run(name: &str, args: &Value) -> Result<Value> {
    let live = name == "event_execute";
    let root = packs::home()?;
    let full = crate::repair::is_full_access_in(&root)?;
    let api = Local::new()?;
    let t = registered(&root, &api, &args["target"])?;
    if name == "game_input" {
        return direct::execute(&root, &api, &t, args);
    }
    let read_only = matches!(
        name,
        "game_view"
            | "game_inspect"
            | "event_handoff"
            | "game_observe"
            | "game_analyze"
            | "event_record"
    );
    if read_only {
        if full && args.get("auto_connect").is_none_or(|v| v == true) {
            let _ = crate::channel::prepare_mode(&api, &t.channel_id, true);
        }
        channel_ready(&api, &t.channel_id, false, false)?;
        if matches!(name, "game_view" | "game_inspect" | "event_handoff") {
            return crate::vision::capture(&api, &t, args);
        }
        if name == "event_record" {
            return recording::sample(&api, &t, args);
        }
    }
    let (_lock, guard) = if read_only || (full && !live) {
        (
            dispatch_lock(&root)?,
            root.join("runs/rust-daily/input.pending"),
        )
    } else {
        dispatch_guard(&root)?
    };
    if !live && !read_only {
        if full {
            crate::channel::prepare_mode(&api, &t.channel_id, true)?;
            channel_ready(&api, &t.channel_id, false, false)?;
        } else {
            idle(&api, &t.channel_id, false)?;
        }
    }
    if name == "game_analyze" || (name == "game_observe" && args["auto"] == true) {
        ensure!(
            args.as_object().unwrap().keys().all(|k| matches!(
                k.as_str(),
                "target" | "frames" | "region" | "auto" | "ocr_language" | "base_size"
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
            let [px, py, pw, ph]: [u32; 4] = serde_json::from_value(v["probe"].clone())?;
            if v["selected"].is_object() {
                v["selected"]["region"] = json!([area[0] + px, area[1] + py, pw, ph]);
                recording::locate(&mut v["selected"], area[0] + px, area[1] + py);
            }
            Ok(v)
        });
    }
    if name == "game_observe" {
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
        let language = args.get("ocr_language").and_then(Value::as_str);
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
                return Ok(json!({"template_search":a,"size":t.size,"input_authorized":false}));
            }
            if template || language.is_some() {
                let a = source.next()?;
                let b = source.next()?;
                let mut result = crate::recognition::observe(
                    &a.pixels,
                    &b.pixels,
                    language.map(|tag| (tag, white_text)),
                )?;
                recording::locate(&mut result, x, y);
                result["region"] = json!(region);
                result["size"] = json!(t.size);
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
            let mut result = json!({"region":region,"white_text":white_text,"sha256":hash,"size":t.size,"input_authorized":false,"first_us":first,"second_us":start.elapsed().as_micros()-first});
            if let Some(mask) = mask {
                result["mask"] = json!(mask);
            }
            Ok(result)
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
    let max_budget = if full { 512 } else { 32 };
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
    let area = program.area()?;
    let mut cursor = crate::modules::Cursor::new(&program)?;
    let stop = root.join("STOP");
    ensure!(!stop.try_exists()?, "stopped");
    let fallback = args.get("candidate").is_none() && crate::repair::enabled()?;
    if live {
        crate::channel::prepare_mode(&api, &t.channel_id, full)?;
        channel_ready(&api, &t.channel_id, !allow_busy_queue, true)?;
    }
    let mut monitor =
        crate::monitor::Run::begin(queue::id(&args["target"])?, name, key, &program.digest)?;
    monitor.set_cache_frames(args["cache_frames"] == true);
    monitor.area(area);
    let cancel = monitor.cancel_path()?;
    let result = frames::with_source(&api, &t, live, area, |source| {
        let mut previous: Option<&crate::event::Node> = None;
        let mut frames = 0u32;
        let mode = if live { "live" } else { "watch" };
        let mut trace = vec![];
        let start = Instant::now();
        let check = || -> Result<()> {
            ensure!(!cancel.try_exists()?, "cancelled by user");
            ensure!(
                start.elapsed() < Duration::from_secs(timeout_secs) && !stop.try_exists()?,
                "stopped or expired"
            );
            Ok(())
        };
        with_input(&api, &guard, |input| {
            loop {
                check()?;
                monitor.position(cursor.position());
                monitor.check_transition()?;
                let a = monitor.timed("capture", || input.frame(source))?;
                frames += 1;
                monitor.frame_image(frames, &a.pixels)?;
                check()?;
                monitor.check_transition()?;
                if let Some(last) = previous
                    && matches_node(last, &a.pixels, area)?
                {
                    for other in &cursor.graph().nodes {
                        if other.call.is_none() && !std::ptr::eq(other, last) {
                            ensure!(
                                !matches_node(other, &a.pixels, area)?,
                                "ambiguous transition; handoff"
                            );
                        }
                    }
                    monitor.old_frame();
                    continue;
                }
                let graph = cursor.graph();
                let node = monitor.timed("recognition", || hit(graph, &a.pixels, area))?;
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
                        !matches_node(last, &b.pixels, area)?,
                        "previous screen returned; handoff"
                    );
                }
                ensure!(
                    monitor
                        .timed("confirmation", || hit(graph, &b.pixels, area))?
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
                        json!({"mode":mode,"reason":"confirmed","graph_terminal":node.id,"trace":trace,"frames":frames,"elapsed_us":start.elapsed().as_micros(),"rewards_verified":false}),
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
                            json!({"mode":mode,"reason":"before_click","node":cursor.label(node),"click":point,"preposition":node.preposition,"atomic_click":node.atomic_click,"trace":trace,"frames":frames,"elapsed_us":start.elapsed().as_micros(),"input_authorized":false,"rewards_verified":false}),
                        );
                    }
                    channel_ready(&api, &t.channel_id, !allow_busy_queue, true)?;
                    check()?;
                    let mut control = b.meta;
                    if node.preposition {
                        if node.atomic_click {
                            let caps = send(&api, &control, "capabilities", json!({}))?;
                            require_atomic(&caps, &t.transport)?;
                            check()?;
                        }
                        monitor.timed("move", || {
                            input.acquire(&control)?;
                            check()?;
                            input.position(&control, point, node.atomic_click)
                        })?;
                        for _ in 0..2 {
                            check()?;
                            let hover = monitor.timed("hover_capture", || input.frame(source))?;
                            frames += 1;
                            monitor.frame_image(frames, &hover.pixels)?;
                            check()?;
                            if let Some(last) = previous {
                                ensure!(
                                    !matches_node(last, &hover.pixels, area)?,
                                    "previous screen returned; handoff"
                                );
                            }
                            ensure!(
                                monitor
                                    .timed("hover_check", || hit(graph, &hover.pixels, area))?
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
                            json!({"mode":mode,"reason":"before_key","node":cursor.label(node),"key":key,"trace":trace,"frames":frames,"elapsed_us":start.elapsed().as_micros(),"input_authorized":false,"rewards_verified":false}),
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
                if matches!(node.skill.as_deref(), Some("click_handoff" | "key_handoff")) {
                    // A handoff ends the entire run, including any calling module.
                    let mut still_visible = [false; 2];
                    for visible in &mut still_visible {
                        check()?;
                        let post = monitor.timed("post_capture",||input.frame(source)).map_err(|error| {
                        anyhow::anyhow!(
                            "input released; post-action observation failed; do not retry: {error}"
                        )
                    })?;
                        frames += 1;
                        monitor.frame_image(frames, &post.pixels)?;
                        *visible = monitor
                            .timed("post_check", || matches_node(node, &post.pixels, area))?;
                    }
                    let screen_changed = post_action_changed(still_visible);
                    return Ok(json!({
                        "mode": mode,
                        "reason": if node.key.is_some() { "after_key_handoff" } else { "after_click_handoff" },
                        "handoff": true,
                        "input_dispatched": true,
                        "screen_changed": screen_changed,
                        "progress_confirmed": false,
                        "atomic_receipt":receipt,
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

pub(crate) fn dispatch_lock(root: &std::path::Path) -> Result<File> {
    let dir = root.join("runs/rust-daily");
    fs::create_dir_all(&dir)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("dispatch.lock"))?;
    lock.try_lock()?;
    Ok(lock)
}

pub(crate) fn dispatch_guard(root: &std::path::Path) -> Result<(File, std::path::PathBuf)> {
    let dir = root.join("runs/rust-daily");
    let lock = dispatch_lock(root)?;
    let guard = dir.join("input.pending");
    ensure!(
        !guard.try_exists()?
            && !dir.join("pending.json").try_exists()?
            && !root.join("runs/daily/pending-scope.json").try_exists()?,
        "unresolved operation"
    );
    Ok((lock, guard))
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

mod direct;
#[cfg(test)]
mod recognition_tests;
mod recording;

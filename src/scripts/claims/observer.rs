//! No start/stop RPCs. Only observe the accepted batch and settle its own backup.
use super::*;

fn anchors(rule: &Value, size: [u32; 2]) -> Result<Vec<AnchorWatch>> {
    let exe = rule["process_exe"]
        .as_str()
        .context("missing game process")?;
    let list = rule["anchors"]
        .as_array()
        .context("missing receipt anchors")?;
    ensure!(
        !exe.is_empty() && !exe.contains(['/', '\\', ':']) && (1..=16).contains(&list.len()),
        "invalid reward screen"
    );
    list.iter()
        .map(|v| {
            parse_anchor_watch(
                v.as_object().context("invalid receipt anchor")?,
                String::new(),
                size,
            )
        })
        .collect()
}

pub(super) fn validate(recipe: &Value) -> Result<()> {
    if let Some(rule) = recipe.get("screen") {
        anchors(rule, [16384, 16384])?;
    }
    Ok(())
}

fn all(img: &image::RgbImage, area: [u32; 4], items: &[AnchorWatch]) -> Result<bool> {
    for item in items {
        let [x, y, w, h] = item.region;
        let local = [x - area[0], y - area[1], w, h];
        if crate::anchors::anchor(img, local, item.white_text, item.mask)?.as_deref()
            != Some(item.sha256.as_str())
        {
            return Ok(false);
        }
    }
    Ok(!items.is_empty())
}

fn matches(root: &Path, api: &Local, ch: &str, rule: &Value) -> Result<bool> {
    let args = json!({"channel_id":ch,"process_exe":rule["process_exe"],"auto_connect":false});
    let mut t = window::resolve_target(root, api, &args, true)?;
    ensure!(
        t.channel_id == ch
            && t.window_ref.is_some()
            && t.process_exe.as_deref() == rule["process_exe"].as_str(),
        "unconfirmed reward window"
    );
    t.transport = frames::Transport::D3d11;
    let items = anchors(rule, t.size)?;
    let area = anchors_area(&items)?;
    ensure!(
        u64::from(area[2]) * u64::from(area[3]) <= 4_194_304,
        "receipt area too large"
    );
    let tested = frames::with_source(api, &t, false, area, |source| {
        for _ in 0..2 {
            if root.join("STOP").try_exists()? || !all(&source.next()?.pixels, area, &items)? {
                return Ok(json!(false));
            }
        }
        Ok(json!(source.transport_name() == "d3d11"))
    })?;
    Ok(tested == true)
}

pub(super) fn start(root: &Path, port: u16, a: &Value, state: &Value) -> bool {
    let root = root.to_owned();
    let args = a.clone();
    let state = state.clone();
    thread::Builder::new()
        .name("reward-receipt".into())
        .spawn(move || {
            if observe(&root, port, &args, &state).is_err() {
                eprintln!("reward recovery needs review; check pending status");
            }
        })
        .is_ok()
}

fn observe(root: &Path, port: u16, a: &Value, state: &Value) -> Result<()> {
    let api = Local::new()?;
    ensure!(api.port == port, "controller changed");
    let ch = queue::id(&a["channel_id"])?;
    let b = Binding::parse(ch, a)?;
    let r = reviewed(root, a)?;
    ensure!(state["source"] == store::pin(a, &r), "recipe changed");
    let batch = state["claim_batch"]
        .as_str()
        .context("missing claim batch")?;
    let mut after = 0;
    let mut matched = false;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(900) {
        if !pending(root)? {
            return Ok(());
        }
        ensure!(store::load(root)? == *state, "pending recovery replaced");
        let watch = !matched
            && r.get("screen").is_some()
            && !root.join("STOP").try_exists()?
            && repair::is_full_access_in(root)?;
        let view = runs::snapshot(
            &api,
            ch,
            &json!({"batch_id":batch,"detail":true,"after_seq":after,"timeout_ms":if watch {1000} else {5000}}),
            true,
        )?;
        after = view["next_seq"]
            .as_u64()
            .context("missing event sequence")?;
        if view["terminal"] == true {
            finished(&view, &b.task)?;
            let _global = dispatch::dispatch_guard_for(root, None)?;
            let _guards = lock_channels(root, &api, ch)?;
            ensure!(
                reviewed(root, a)? == r && store::load(root)? == *state,
                "claim state changed"
            );
            settle(root, &api, &b, &r, state)?;
            return Ok(());
        }
        if watch
            && view["gap"] == false
            && view["state"] == "running"
            && view["currentTaskId"] == b.task
            && view["runId"] == view["currentRunId"]
            && view["runId"]
                .as_str()
                .is_some_and(crate::yomori::receipts::request_id)
            && matches(root, &api, ch, &r["screen"]).unwrap_or(false)
        {
            let check = runs::snapshot(&api, ch, &json!({"batch_id":batch}), false)?;
            if check["gap"] == false
                && check["currentRunId"] == view["runId"]
                && check["currentTaskId"] == b.task
                && check["state"] == "running"
                && store::load(root)? == *state
            {
                let result = json!({"batch":batch,"run":view["runId"],"frames":2,"matched":true});
                plugins::atomic(
                    &claim_marker(root, ch, batch),
                    result.to_string().as_bytes(),
                )?;
                matched = true;
            }
        }
    }
    bail!("claim timeout; inspect pending batch")
}

#[test]
fn all_tiers_must_match_in_the_same_frame() -> Result<()> {
    let image = image::RgbImage::new(16, 8);
    let hash = crate::anchors::anchor(&image, [0, 0, 8, 8], false, None)?.unwrap();
    let items = anchors(
        &json!({"process_exe":"game.exe","anchors":[{"region":[0,0,8,8],"sha256":hash},{"region":[8,0,8,8],"sha256":hash}]}),
        [16, 8],
    )?;
    let area = anchors_area(&items)?;
    assert!(all(&image, area, &items)?);
    let mut partial = image;
    partial.put_pixel(12, 3, image::Rgb([255, 255, 255]));
    assert!(!all(&partial, area, &items)?);
    Ok(())
}

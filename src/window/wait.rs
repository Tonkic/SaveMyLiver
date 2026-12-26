//! Read-only VRAM-driven wait primitive (`game_wait`): waits for scene readiness, stability,
//! visual change, anchor/pack match, color blob, or OCR text with dual-frame confirmation.
use super::*;
use crate::recognition::{ColorBlobSpec, find_color_blob, ocr_contains_in_frame, union_rect};
use anyhow::bail;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaitMode {
    NotBlack,
    Stable,
    Changed,
    Anchor,
    ColorBlob,
    OcrContains,
}

impl WaitMode {
    fn parse(raw: &str) -> Result<Self> {
        match raw {
            "not_black" => Ok(Self::NotBlack),
            "stable" => Ok(Self::Stable),
            "changed" => Ok(Self::Changed),
            "anchor" => Ok(Self::Anchor),
            "color_blob" => Ok(Self::ColorBlob),
            "ocr_contains" => Ok(Self::OcrContains),
            other => bail!(
                "until must be not_black, stable, changed, anchor, color_blob, or ocr_contains (got {other})"
            ),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::NotBlack => "not_black",
            Self::Stable => "stable",
            Self::Changed => "changed",
            Self::Anchor => "anchor",
            Self::ColorBlob => "color_blob",
            Self::OcrContains => "ocr_contains",
        }
    }
}

pub(crate) enum AnchorCheck {
    Single {
        region: [u32; 4],
        sha256: String,
        white_text: bool,
        mask: Option<[u32; 4]>,
    },
    Packs(Vec<(String, crate::event::Graph)>),
}

pub(crate) struct WaitLoopConfig {
    pub mode: WaitMode,
    pub min_luma: f64,
    pub allow_black: bool,
    pub threshold: f64,
    pub confirm_frames: u32,
    pub since_digest: Option<String>,
    pub poll: Duration,
    pub timeout: Duration,
}

pub(crate) struct WaitOutcome {
    pub matched: bool,
    pub reason: &'static str,
    pub frames: u32,
    pub elapsed_ms: u128,
    pub mean_luma: f64,
    pub change_digest: Option<String>,
    pub detail: Value,
    pub last_frame: Option<(RgbImage, Value)>,
}

pub(crate) fn run_wait_loop<N, E, C>(
    cfg: &WaitLoopConfig,
    mut next_frame: N,
    mut eval_custom: E,
    check_stop: C,
) -> Result<WaitOutcome>
where
    N: FnMut() -> Result<(RgbImage, Value)>,
    E: FnMut(&RgbImage) -> Result<Option<Value>>,
    C: Fn() -> Result<bool>,
{
    let start = Instant::now();
    let needed = cfg.confirm_frames.max(1);
    let mut streak = 0u32;
    let mut frames = 0u32;
    let deadline = start + cfg.timeout;
    let mut baseline_pixels: Option<RgbImage> = None;
    let mut baseline_digest = cfg.since_digest.clone();
    let mut last_luma = 0.0f64;
    let mut last_digest: Option<String> = None;
    let mut last_detail = Value::Null;
    let mut last_frame: Option<(RgbImage, Value)> = None;

    let reason = 'wait: loop {
        if check_stop()? {
            break "stopped";
        }
        if Instant::now() >= deadline {
            break "timeout";
        }
        let (pixels, meta) = next_frame()?;
        frames += 1;
        // A blocking read may return late. Count it, but do not start recognition.
        if Instant::now() >= deadline {
            break "timeout";
        }
        let luma = crate::vision::mean_luma(&pixels);
        let digest = crate::analysis::digest(&pixels);

        let (hit, detail) = match cfg.mode {
            WaitMode::NotBlack => (
                luma >= cfg.min_luma,
                json!({"mean_luma": (luma * 100.0).round() / 100.0, "min_luma": cfg.min_luma}),
            ),
            WaitMode::Stable => {
                if !cfg.allow_black && luma < cfg.min_luma {
                    (
                        false,
                        json!({"mean_luma": (luma * 100.0).round() / 100.0, "waiting_not_black": true}),
                    )
                } else if let Some((prev, _)) = &last_frame {
                    let diff = crate::vision::frame_diff(prev, &pixels);
                    (
                        diff <= cfg.threshold,
                        json!({"frame_diff": (diff * 10000.0).round() / 10000.0, "threshold": cfg.threshold}),
                    )
                } else {
                    (false, json!({"baseline_captured": true}))
                }
            }
            WaitMode::Changed => {
                if baseline_digest.is_none() && baseline_pixels.is_none() {
                    baseline_digest = Some(digest.clone());
                    baseline_pixels = Some(pixels.clone());
                    (false, json!({"baseline_digest": digest}))
                } else if !cfg.allow_black && luma < cfg.min_luma {
                    (
                        false,
                        json!({"mean_luma": (luma * 100.0).round() / 100.0, "waiting_not_black": true}),
                    )
                } else {
                    let digest_changed = baseline_digest
                        .as_deref()
                        .is_some_and(|base| base != digest.as_str());
                    let pixel_diff = baseline_pixels
                        .as_ref()
                        .map(|b| crate::vision::frame_diff(b, &pixels));
                    let changed = match pixel_diff {
                        Some(d) => d >= cfg.threshold || digest_changed,
                        None => digest_changed,
                    };
                    (
                        changed,
                        json!({
                            "digest_changed": digest_changed,
                            "frame_diff": pixel_diff.map(|d| (d * 10000.0).round() / 10000.0),
                            "threshold": cfg.threshold
                        }),
                    )
                }
            }
            WaitMode::Anchor | WaitMode::ColorBlob | WaitMode::OcrContains => {
                if Instant::now() >= deadline {
                    break "timeout";
                }
                match eval_custom(&pixels)? {
                    Some(info) => (true, info),
                    None => (false, Value::Null),
                }
            }
        };

        // Commit evidence only for a check that finished inside the wait budget.
        if check_stop()? {
            break "stopped";
        }
        if Instant::now() >= deadline {
            break "timeout";
        }
        last_luma = luma;
        last_digest = Some(digest);
        last_detail = detail;
        last_frame = Some((pixels, meta));
        streak = if hit { streak + 1 } else { 0 };
        if streak >= needed {
            break "matched";
        }

        let wake = (Instant::now() + cfg.poll).min(deadline);
        while let Some(left) = wake.checked_duration_since(Instant::now()) {
            if check_stop()? {
                break 'wait "stopped";
            }
            std::thread::sleep(left.min(Duration::from_millis(250)));
        }
    };
    Ok(WaitOutcome {
        matched: reason == "matched",
        reason,
        frames,
        elapsed_ms: start.elapsed().as_millis(),
        mean_luma: (last_luma * 100.0).round() / 100.0,
        change_digest: last_digest,
        detail: last_detail,
        last_frame,
    })
}

pub(super) fn execute(root: &Path, api: &Local, t: &Target, args: &Value) -> Result<Value> {
    let mode = WaitMode::parse(args["until"].as_str().context("until required")?)?;
    let timeout_secs = match args.get("timeout_secs") {
        None | Some(Value::Null) => 15u64,
        Some(v) => {
            let s = v.as_u64().context("timeout_secs must be an integer")?;
            ensure!((1..=600).contains(&s), "timeout_secs must be 1..=600");
            s
        }
    };
    let poll_ms = match args.get("poll_ms") {
        None | Some(Value::Null) => 150u64,
        Some(v) => {
            let m = v.as_u64().context("poll_ms must be an integer")?;
            ensure!((50..=15000).contains(&m), "poll_ms must be 50..=15000");
            m
        }
    };
    let confirm_frames = match args.get("confirm_frames") {
        None | Some(Value::Null) => 2u32,
        Some(v) => {
            let c = v.as_u64().context("confirm_frames must be an integer")?;
            ensure!((1..=4).contains(&c), "confirm_frames must be 1..=4");
            c as u32
        }
    };
    let min_luma = match args.get("min_luma") {
        None | Some(Value::Null) => 18.0f64,
        Some(v) => {
            let l = v.as_f64().context("min_luma must be a number")?;
            ensure!(
                l.is_finite() && (0.0..=255.0).contains(&l),
                "min_luma must be 0..=255"
            );
            l
        }
    };
    let allow_black = args["allow_black"] == true;
    let default_threshold = if mode == WaitMode::Changed {
        0.02
    } else {
        0.008
    };
    let threshold = match args.get("threshold") {
        None | Some(Value::Null) => default_threshold,
        Some(v) => {
            let th = v.as_f64().context("threshold must be a number")?;
            ensure!(
                th.is_finite() && (0.0005..=0.5).contains(&th),
                "threshold must be 0.0005..=0.5"
            );
            th
        }
    };
    let since_digest = match args.get("since_digest") {
        None | Some(Value::Null) => None,
        Some(v) => {
            ensure!(queue::digest(v), "invalid since_digest");
            Some(v.as_str().unwrap().to_owned())
        }
    };
    if args["include_image"] == true {
        // Validate encoding parameters upfront before waiting.
        crate::vision::EncodeOpts::from_args(args)?;
    }

    let explicit_region = if args.get("region").is_some_and(|v| !v.is_null()) {
        let r = recording::map_region(args, t.size)?;
        ensure!(
            r[2] > 0
                && r[3] > 0
                && r[0].saturating_add(r[2]) <= t.size[0]
                && r[1].saturating_add(r[3]) <= t.size[1],
            "region outside window"
        );
        Some(r)
    } else {
        ensure!(
            args.get("base_size").is_none() || mode == WaitMode::ColorBlob,
            "base_size requires region"
        );
        None
    };

    let mut anchor_check: Option<AnchorCheck> = None;
    let mut blob_spec: Option<ColorBlobSpec> = None;
    struct OcrWaitConfig {
        lang: String,
        white: bool,
        queries: Vec<String>,
        scale: Option<u32>,
        engine: crate::recognition::OcrEngineMode,
    }
    let mut ocr_cfg: Option<OcrWaitConfig> = None;

    let capture_area = match mode {
        WaitMode::NotBlack | WaitMode::Stable | WaitMode::Changed => {
            explicit_region.unwrap_or([0, 0, t.size[0], t.size[1]])
        }
        WaitMode::Anchor => {
            let has_pack = args.get("pack").is_some_and(|v| !v.is_null());
            let has_packs = args.get("packs").is_some_and(|v| !v.is_null());
            let has_sha = args.get("sha256").is_some_and(|v| !v.is_null());
            ensure!(
                usize::from(has_pack) + usize::from(has_packs) + usize::from(has_sha) == 1,
                "until=anchor requires exactly one of: pack, packs, or (region+sha256)"
            );
            if has_pack || has_packs {
                let ids: Vec<String> = if has_pack {
                    vec![queue::id(&args["pack"])?.to_owned()]
                } else {
                    let arr = args["packs"].as_array().context("packs must be an array")?;
                    ensure!(
                        (1..=8).contains(&arr.len()),
                        "packs must have 1..=8 entries"
                    );
                    arr.iter()
                        .map(|v| queue::id(v).map(str::to_owned))
                        .collect::<Result<Vec<_>>>()?
                };
                let mut graphs = Vec::with_capacity(ids.len());
                let mut area: Option<[u32; 4]> = None;
                for id in ids {
                    let mut prog = crate::plugins::get(&id)?.program()?;
                    let graph = prog.graphs.remove(&id).context("missing root graph")?;
                    ensure!(
                        graph.size == Some(t.size),
                        "pack '{id}' size does not match target window"
                    );
                    let visual: Vec<&crate::event::Node> =
                        graph.nodes.iter().filter(|n| n.call.is_none()).collect();
                    let a = crate::modules::nodes_area(visual)?;
                    area = Some(match area {
                        None => a,
                        Some(prev) => union_rect(prev, a),
                    });
                    graphs.push((id, graph));
                }
                anchor_check = Some(AnchorCheck::Packs(graphs));
                area.context("empty packs area")?
            } else {
                let r = explicit_region.context("until=anchor with sha256 requires region")?;
                let sha_val = &args["sha256"];
                ensure!(queue::digest(sha_val), "invalid sha256");
                let white_text = args["white_text"] == true;
                let mask: Option<[u32; 4]> = args
                    .get("mask")
                    .cloned()
                    .filter(|v| !v.is_null())
                    .map(serde_json::from_value)
                    .transpose()?;
                ensure!(
                    (8..=512).contains(&r[2])
                        && (8..=512).contains(&r[3])
                        && (!white_text || (r[2] >= 32 && r[3] >= 12)),
                    "invalid anchor region size"
                );
                validate_mask(r, white_text, mask, None)?;
                anchor_check = Some(AnchorCheck::Single {
                    region: r,
                    sha256: sha_val.as_str().unwrap().to_owned(),
                    white_text,
                    mask,
                });
                r
            }
        }
        WaitMode::ColorBlob => {
            let raw = args
                .get("color_blob")
                .context("until=color_blob requires color_blob")?;
            let mut spec: ColorBlobSpec = serde_json::from_value(raw.clone())?;
            if spec.search_region.is_none() && explicit_region.is_some() {
                spec.search_region = explicit_region;
            } else if let Some(sr) = spec.search_region
                && let Some(base) = args.get("base_size")
            {
                spec.search_region = Some(recording::map_region(
                    &json!({"region": sr, "base_size": base}),
                    t.size,
                )?);
            }
            let area = spec.validate(t.size)?;
            blob_spec = Some(spec);
            area
        }
        WaitMode::OcrContains => {
            let ocr_engine = crate::recognition::OcrEngineMode::parse(args.get("ocr_engine"))?;
            let lang = args
                .get("ocr_language")
                .and_then(Value::as_str)
                .or_else(|| {
                    if ocr_engine == crate::recognition::OcrEngineMode::Onnx
                        || (ocr_engine == crate::recognition::OcrEngineMode::Auto
                            && crate::ocr_onnx::models_present())
                    {
                        Some("multi")
                    } else {
                        None
                    }
                })
                .context("until=ocr_contains requires ocr_language (or ocr_engine: \"onnx\")")?;
            let white_text = args["white_text"] == true;
            let mut queries = Vec::new();
            if let Some(q) = args.get("ocr_text").and_then(Value::as_str) {
                ensure!(!q.trim().is_empty(), "ocr_text must not be empty");
                queries.push(q.to_owned());
            }
            if let Some(arr) = args.get("ocr_texts").and_then(Value::as_array) {
                ensure!(
                    (1..=16).contains(&arr.len()),
                    "ocr_texts must have 1..=16 entries"
                );
                for v in arr {
                    let s = v.as_str().context("ocr_texts entries must be strings")?;
                    ensure!(!s.trim().is_empty(), "ocr_texts entry must not be empty");
                    queries.push(s.to_owned());
                }
            }
            ensure!(
                !queries.is_empty(),
                "until=ocr_contains requires ocr_text or ocr_texts"
            );
            let area = explicit_region.unwrap_or([0, 0, t.size[0], t.size[1]]);
            let ocr_scale = crate::recognition::parse_ocr_scale(args.get("ocr_scale"))?;
            crate::recognition::resolve_ocr_scale(area[2], area[3], ocr_scale)?;
            crate::recognition::validate_mode(area, white_text, false, false, Some(lang))?;
            ocr_cfg = Some(OcrWaitConfig {
                lang: lang.to_owned(),
                white: white_text,
                queries,
                scale: ocr_scale,
                engine: ocr_engine,
            });
            area
        }
    };

    let stop_file = root.join("STOP");
    let cfg = WaitLoopConfig {
        mode,
        min_luma,
        allow_black,
        threshold,
        confirm_frames,
        since_digest,
        poll: Duration::from_millis(poll_ms),
        timeout: Duration::from_secs(timeout_secs),
    };
    let origin = [capture_area[0], capture_area[1]];

    let mut saved: Option<(WaitOutcome, String)> = None;
    frames::with_source(api, t, false, capture_area, |source| {
        let transport = source.transport_name().to_owned();
        let outcome = run_wait_loop(
            &cfg,
            || {
                let f = source.next()?;
                Ok((f.pixels, f.meta))
            },
            |pixels| match mode {
                WaitMode::Anchor => match anchor_check.as_ref().unwrap() {
                    AnchorCheck::Single {
                        region,
                        sha256,
                        white_text,
                        mask,
                    } => {
                        let local = [
                            region[0] - capture_area[0],
                            region[1] - capture_area[1],
                            region[2],
                            region[3],
                        ];
                        if anchor(pixels, local, *white_text, *mask)?.as_deref()
                            == Some(sha256.as_str())
                        {
                            Ok(Some(json!({"matched_anchor": "region", "region": region})))
                        } else {
                            Ok(None)
                        }
                    }
                    AnchorCheck::Packs(packs) => {
                        for (pid, graph) in packs {
                            for node in &graph.nodes {
                                if node.call.is_none() && matches_node(node, pixels, capture_area)?
                                {
                                    return Ok(Some(json!({
                                        "matched_anchor": format!("{pid}::{}", node.id),
                                        "pack": pid,
                                        "node": node.id
                                    })));
                                }
                            }
                        }
                        Ok(None)
                    }
                },
                WaitMode::ColorBlob => {
                    let spec = blob_spec.as_ref().unwrap();
                    let local = [0, 0, capture_area[2], capture_area[3]];
                    let res = find_color_blob(pixels, spec, local, origin)?;
                    if let Some(blob) = res.blob {
                        Ok(Some(json!({
                            "centroid": blob.centroid,
                            "region": blob.region,
                            "area": blob.area,
                            "candidates": res.candidates
                        })))
                    } else {
                        Ok(None)
                    }
                }
                WaitMode::OcrContains => {
                    let oc = ocr_cfg.as_ref().unwrap();
                    ocr_contains_in_frame(
                        pixels,
                        &oc.lang,
                        oc.white,
                        origin,
                        Some(t.size),
                        &oc.queries,
                        oc.scale,
                        oc.engine,
                    )
                }
                _ => Ok(None),
            },
            || Ok(stop_file.try_exists()?),
        )?;
        saved = Some((outcome, transport));
        Ok(Value::Null)
    })?;
    let (outcome, transport) = saved.context("missing wait outcome")?;

    let mut out = json!({
        "until": mode.as_str(),
        "matched": outcome.matched,
        "reason": outcome.reason,
        "frames": outcome.frames,
        "elapsed_ms": outcome.elapsed_ms,
        "mean_luma": outcome.mean_luma,
        "change_digest": outcome.change_digest,
        "detail": outcome.detail,
        "transport": transport,
        "target": t.alias,
        "channel_id": t.channel_id,
        "process_exe": t.process_exe,
        "window_size": t.size,
        "capture_area": capture_area,
        "input_authorized": false
    });

    if args["include_image"] == true
        && let Some(shot) = wait_image(outcome, t, &transport, capture_area, args, |options| {
            crate::vision::capture(api, t, options)
        })?
    {
        if let Some(img) = shot.get("image") {
            out["image"] = img.clone();
        }
        out["capture"] = json!({
            "transport": shot["transport"],
            "captured_at_ms": shot["captured_at_ms"],
            "image_size": shot["image_size"],
            "format": shot["format"],
            "mean_luma": shot["mean_luma"],
            "image_digest": shot["image_digest"],
            "collage_layout": shot["collage_layout"]
        });
    }
    Ok(out)
}

fn wait_image(
    outcome: WaitOutcome,
    t: &Target,
    transport: &str,
    capture_area: [u32; 4],
    args: &Value,
    capture: impl FnOnce(&Value) -> Result<Value>,
) -> Result<Option<Value>> {
    let has_collage = !args["regions"].is_null();
    if !has_collage
        && capture_area == [0, 0, t.size[0], t.size[1]]
        && let Some((pixels, meta)) = outcome.last_frame
    {
        return crate::vision::encode_existing_frame(
            pixels,
            t,
            transport,
            meta["capturedAtMs"].clone(),
            capture_area,
            args,
        )
        .map(Some);
    }
    // A timeout or STOP may reuse the last complete observation, never take a new one.
    if !outcome.matched {
        return Ok(None);
    }
    // The condition's ROI is not a crop request for the result image.
    let mut options = crate::vision::forward_image_args(args);
    options.as_object_mut().unwrap().remove("region");
    capture(&options).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn interrupted_wait_reuses_only_an_existing_full_frame() -> Result<()> {
        let target = Target {
            alias: "test".into(),
            channel_id: "test".into(),
            process_exe: None,
            adapter_luid: None,
            size: [16, 16],
            client_origin: [0, 0],
            transport: Transport::D3d11,
            approved: Default::default(),
            window_ref: None,
            window_identity: None,
        };
        let full = [0, 0, 16, 16];
        let local = [2, 2, 8, 8];
        let args = json!({"include_image":true});
        let collage = json!({"include_image":true,"regions":[local]});
        for reason in ["timeout", "stopped"] {
            for (area, options, available, reuse) in [
                (full, &args, true, true),
                (local, &args, true, false),
                (full, &collage, true, false),
                (full, &args, false, false),
            ] {
                let outcome = WaitOutcome {
                    matched: false,
                    reason,
                    frames: u32::from(available),
                    elapsed_ms: 0,
                    mean_luma: 0.0,
                    change_digest: None,
                    detail: Value::Null,
                    last_frame: available
                        .then(|| (RgbImage::new(area[2], area[3]), json!({"capturedAtMs":42}))),
                };
                let shot = wait_image(outcome, &target, "d3d11", area, options, |_| {
                    panic!("unexpected recapture")
                })?;
                assert_eq!(shot.is_some(), reuse);
                if let Some(image) = shot {
                    assert_eq!(image["captured_at_ms"], 42);
                    assert_eq!(image["image_size"], json!([16, 16]));
                    assert_eq!(image["image"]["type"], "image");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn deadline_prevents_an_extra_poll_and_preserves_the_last_observation() -> Result<()> {
        let cfg = WaitLoopConfig {
            mode: WaitMode::NotBlack,
            min_luma: 20.0,
            allow_black: false,
            threshold: 0.01,
            confirm_frames: 1,
            since_digest: None,
            poll: Duration::from_millis(1500),
            timeout: Duration::from_secs(1),
        };
        let mut calls = 0;
        let result = run_wait_loop(
            &cfg,
            || {
                calls += 1;
                let level = if calls == 1 { 0 } else { 255 };
                Ok((
                    RgbImage::from_pixel(8, 8, Rgb([level; 3])),
                    json!({"frame":calls}),
                ))
            },
            |_| panic!("unexpected custom check"),
            || Ok(false),
        )?;
        assert_eq!(calls, 1);
        assert_eq!(result.frames, 1);
        assert!(!result.matched);
        assert_eq!(result.reason, "timeout");
        assert_eq!(result.last_frame.unwrap().1["frame"], 1);
        Ok(())
    }

    #[test]
    fn late_capture_or_recognition_cannot_confirm_a_wait() -> Result<()> {
        let cfg = WaitLoopConfig {
            mode: WaitMode::Anchor,
            min_luma: 20.0,
            allow_black: false,
            threshold: 0.01,
            confirm_frames: 1,
            since_digest: None,
            poll: Duration::ZERO,
            timeout: Duration::from_millis(100),
        };
        for slow_capture in [true, false] {
            let mut checks = 0;
            let result = run_wait_loop(
                &cfg,
                || {
                    if slow_capture {
                        std::thread::sleep(cfg.timeout);
                    }
                    Ok((RgbImage::new(8, 8), Value::Null))
                },
                |_| {
                    checks += 1;
                    if !slow_capture {
                        std::thread::sleep(cfg.timeout);
                    }
                    Ok(Some(json!({"matched_anchor":"late"})))
                },
                || Ok(false),
            )?;
            assert_eq!(checks, usize::from(!slow_capture));
            assert!(!result.matched);
            assert_eq!(result.reason, "timeout");
            assert_eq!(result.frames, 1);
            assert!(result.detail.is_null());
        }
        Ok(())
    }

    #[test]
    fn wait_loop_handles_not_black_stable_changed_custom_and_timeout() -> Result<()> {
        let black = RgbImage::from_pixel(32, 18, Rgb([0, 0, 0]));
        let mid = RgbImage::from_pixel(32, 18, Rgb([100, 120, 140]));
        let bright = RgbImage::from_pixel(32, 18, Rgb([200, 210, 220]));

        // 1. not_black skips loading black frames and requires 2 consecutive bright frames
        let seq1 = [
            black.clone(),
            black.clone(),
            mid.clone(),
            black.clone(),
            mid.clone(),
            mid.clone(),
        ];
        let mut i = 0usize;
        let r1 = run_wait_loop(
            &WaitLoopConfig {
                mode: WaitMode::NotBlack,
                min_luma: 20.0,
                allow_black: false,
                threshold: 0.01,
                confirm_frames: 2,
                since_digest: None,
                poll: Duration::ZERO,
                timeout: Duration::from_secs(5),
            },
            || {
                let f = seq1[i.min(seq1.len() - 1)].clone();
                i += 1;
                Ok((f, json!({})))
            },
            |_| Ok(None),
            || Ok(false),
        )?;
        assert!(r1.matched);
        assert_eq!(r1.reason, "matched");
        assert_eq!(r1.frames, 6);

        // 2. stable ignores black frames by default, waits for two stable non-black frames
        let seq2 = [
            black.clone(),
            black.clone(),
            mid.clone(),
            bright.clone(),
            bright.clone(),
            bright.clone(),
        ];
        let mut j = 0usize;
        let r2 = run_wait_loop(
            &WaitLoopConfig {
                mode: WaitMode::Stable,
                min_luma: 20.0,
                allow_black: false,
                threshold: 0.01,
                confirm_frames: 2,
                since_digest: None,
                poll: Duration::ZERO,
                timeout: Duration::from_secs(5),
            },
            || {
                let f = seq2[j.min(seq2.len() - 1)].clone();
                j += 1;
                Ok((f, json!({})))
            },
            |_| Ok(None),
            || Ok(false),
        )?;
        assert!(r2.matched);
        assert_eq!(r2.frames, 6);

        // 3. changed captures baseline on frame 1 and confirms shift on frames 3-4
        let seq3 = [mid.clone(), mid.clone(), bright.clone(), bright.clone()];
        let mut k = 0usize;
        let r3 = run_wait_loop(
            &WaitLoopConfig {
                mode: WaitMode::Changed,
                min_luma: 15.0,
                allow_black: false,
                threshold: 0.05,
                confirm_frames: 2,
                since_digest: None,
                poll: Duration::ZERO,
                timeout: Duration::from_secs(5),
            },
            || {
                let f = seq3[k.min(seq3.len() - 1)].clone();
                k += 1;
                Ok((f, json!({})))
            },
            |_| Ok(None),
            || Ok(false),
        )?;
        assert!(r3.matched);
        assert_eq!(r3.frames, 4);

        // 4. STOP abort stops immediately
        let r4 = run_wait_loop(
            &WaitLoopConfig {
                mode: WaitMode::NotBlack,
                min_luma: 20.0,
                allow_black: false,
                threshold: 0.01,
                confirm_frames: 2,
                since_digest: None,
                poll: Duration::ZERO,
                timeout: Duration::from_secs(5),
            },
            || Ok((black.clone(), json!({}))),
            |_| Ok(None),
            || Ok(true),
        )?;
        assert!(!r4.matched);
        assert_eq!(r4.reason, "stopped");
        assert_eq!(r4.frames, 0);

        // 5. timeout expires cleanly
        let r5 = run_wait_loop(
            &WaitLoopConfig {
                mode: WaitMode::NotBlack,
                min_luma: 20.0,
                allow_black: false,
                threshold: 0.01,
                confirm_frames: 2,
                since_digest: None,
                poll: Duration::ZERO,
                timeout: Duration::ZERO,
            },
            || Ok((black.clone(), json!({}))),
            |_| Ok(None),
            || Ok(false),
        )?;
        assert!(!r5.matched);
        assert_eq!(r5.reason, "timeout");
        assert_eq!(r5.frames, 0);

        // 6. long poll interval (10s) interrupts promptly on STOP without waiting full poll_ms
        let checks = std::cell::Cell::new(0u32);
        let r6 = run_wait_loop(
            &WaitLoopConfig {
                mode: WaitMode::NotBlack,
                min_luma: 20.0,
                allow_black: false,
                threshold: 0.01,
                confirm_frames: 2,
                since_digest: None,
                poll: Duration::from_secs(10),
                timeout: Duration::from_secs(600),
            },
            || Ok((black.clone(), json!({}))),
            |_| Ok(None),
            || {
                let c = checks.get() + 1;
                checks.set(c);
                // Pass the checks before capture, after evaluation and before the first sleep.
                Ok(c >= 4)
            },
        )?;
        assert!(!r6.matched);
        assert_eq!(r6.reason, "stopped");
        assert_eq!(r6.frames, 1);
        assert!(r6.last_frame.is_some());
        assert!(
            r6.elapsed_ms < 2000,
            "long poll did not stop promptly: {}ms",
            r6.elapsed_ms
        );
        Ok(())
    }
}

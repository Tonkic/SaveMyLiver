//! Explicit, local-only activity stills. Never replay inputs or load a saved frame for control.
use crate::{binding, channel, frames, packs, queue, vision, yomori::Local};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

fn check_window(list: &Value, t: &frames::Target) -> Result<()> {
    let exe = t.process_exe.as_deref().context("game window required")?;
    let [x, y] = t.client_origin;
    let [w, h] = t.size;
    let right = u64::from(x) + u64::from(w);
    let bottom = u64::from(y) + u64::from(h);
    let mut matches = list["windows"]
        .as_array()
        .context("missing window list")?
        .iter()
        .filter(|row| {
            row["visible"] == true
                && row["process_exe"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(exe))
        });
    let row = matches.next().context("game window missing")?;
    ensure!(
        matches.next().is_none()
            && row["foreground"] == true
            && row["client_bounds"] == json!([x, y, right, bottom])
            && row["window_ref"].as_str() == t.window_ref.as_deref(),
        "ambiguous or changed game window"
    );
    Ok(())
}

pub(super) fn capture(id: &str, args: &Value) -> Result<Value> {
    let kind = queue::id(&args["kind"])?;
    let area @ [_, _, w, h]: [u32; 4] = serde_json::from_value(args["region"].clone())?;
    ensure!(
        args["confirm_save"] == true && (1..=4096).contains(&w) && (1..=4096).contains(&h),
        "confirm saving a cropped game region"
    );
    let root = packs::home()?;
    let api = Local::new()?;
    // Do not connect, change access mode, or acquire an input lease for a still.
    let mut t = binding::observe(&root, &api, args, None)?;
    ensure!(t.size != [w, h], "choose a crop that excludes private UI");
    channel::channel_ready(&api, &t.channel_id, queue::Access::Observe)?;
    t.transport = frames::Transport::D3d11;
    let verify = || check_window(&api.windows(&t.channel_id, t.process_exe.as_deref())?, &t);
    verify()?;
    let mut captured = None;
    frames::with_source_opts(&api, &t, false, area, true, |source| {
        // Explicit D3D11 disables runtime fallback; reject compatibility sources before reading.
        ensure!(source.transport_name() == "d3d11", "D3D11 required");
        captured = Some(source.next()?);
        Ok(Value::Null)
    })?;
    verify()?;
    let frame = captured.context("missing keyframe")?;
    frames::fresh(&frame.meta)?;
    ensure!(frame.pixels.dimensions() == (w, h), "capture size changed");
    let ms = frame.meta["capturedAtMs"]
        .as_u64()
        .context("missing capture time")?;
    let mut out = save(&root, id, kind, ms, &frame.pixels)?;
    out["channel_id"] = json!(t.channel_id);
    out["process_exe"] = json!(t.process_exe);
    out["window_size"] = json!(t.size);
    out["region"] = json!(area);
    out["transport"] = json!("d3d11");
    Ok(out)
}

fn save(root: &Path, id: &str, kind: &str, ms: u64, image: &image::RgbImage) -> Result<Value> {
    ensure!(
        queue::token(id) && queue::token(kind),
        "invalid activity or kind"
    );
    let group = format!("{:x}", Sha256::digest(id.as_bytes()));
    let mut dir = root.to_owned();
    for part in ["runs", "keyframes", &group] {
        dir.push(part);
        fs::create_dir_all(&dir)?;
        ensure!(packs::plain(&dir)?.is_dir(), "invalid keyframe directory");
    }
    let png = vision::encode_rgb(image, vision::ImageFormat::Png, 100)?;
    let file = format!("{ms}-{kind}-{}.png", uuid::Uuid::new_v4());
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    temp.write_all(&png)?;
    temp.flush()?;
    temp.persist_noclobber(dir.join(&file))?;
    Ok(json!({
        "saved_keyframe":format!("runs/keyframes/{group}/{file}"),
        "kind":kind,"captured_at_ms":ms,"frames":1,"input_authorized":false,
        "image_size":[image.width(),image.height()],"format":"png",
        "image_digest":format!("{:x}",Sha256::digest(&png)),
        "image":{"type":"image","mimeType":"image/png","data":STANDARD.encode(&png)}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyframes_are_the_native_image_and_never_overwrite() -> Result<()> {
        let home = tempfile::tempdir()?;
        let img = image::RgbImage::new(32, 16);
        let one = save(home.path(), "demo", "success", 1234, &img)?;
        let two = save(home.path(), "demo", "success", 1234, &img)?;
        assert_ne!(one["saved_keyframe"], two["saved_keyframe"]);
        let reply = vision::content(one);
        let meta = &reply["structuredContent"];
        assert_eq!(meta["input_authorized"], false);
        assert!(meta.get("image").is_none());
        let path = meta["saved_keyframe"].as_str().unwrap();
        assert!(path.starts_with("runs/keyframes/") && path.contains("/1234-success-"));
        let bytes = fs::read(home.path().join(path))?;
        assert_eq!(reply["content"][1]["mimeType"], "image/png");
        assert_eq!(reply["content"][1]["data"], STANDARD.encode(&bytes));
        assert_eq!(image::load_from_memory(&bytes)?.to_rgb8(), img);
        assert!(save(home.path(), "../x", "success", 1, &img).is_err());
        assert!(save(home.path(), "demo", "../x", 1, &img).is_err());
        Ok(())
    }

    #[test]
    fn refuse_window_change_or_multiple_visible_matches() {
        let t = frames::Target {
            alias: "demo".into(),
            channel_id: "test".into(),
            process_exe: Some("game.exe".into()),
            adapter_luid: None,
            size: [800, 600],
            client_origin: [10, 20],
            transport: frames::Transport::D3d11,
            approved: Default::default(),
            window_ref: Some("window-1".into()),
            window_identity: None,
        };
        let mut row = json!({"process_exe":"game.exe","client_bounds":[10,20,810,620],
            "window_ref":"window-1","foreground":true,"visible":true});
        assert!(check_window(&json!({"windows":[row]}), &t).is_ok());
        assert!(check_window(&json!({"windows":[row,row]}), &t).is_err());
        row["window_ref"] = json!("window-2");
        assert!(check_window(&json!({"windows":[row]}), &t).is_err());
    }

    #[test]
    fn reject_unconfirmed_or_redirected_saves_before_capture() {
        let valid = json!({"activity_id":"demo","channel":"demo","process_exe":"demo.exe",
            "kind":"success","region":[10,20,32,16],"confirm_save":true});
        for (field, value) in [
            ("path", json!("file.png")),
            ("confirm_save", json!(false)),
            ("kind", json!("untrusted")),
            ("activity_id", json!("../x")),
        ] {
            let mut args = valid.clone();
            args[field] = value;
            assert!(crate::service::dispatch("game_keyframe", args).is_err());
        }
        let mut invalid = valid;
        invalid["region"] = json!([0, 0, 0, 0]);
        assert!(capture("demo", &invalid).is_err());
    }
}

//! Images are only produced on explicit observation requests, never stored in the run journal.
use crate::{frames, window::Target, yomori::Local};
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Cursor;

pub fn capture(api: &Local, t: &Target, args: &Value) -> Result<Value> {
    let [width, height] = t.size;
    let region = if let Some(v) = args.get("region") {
        let r: [u32; 4] = serde_json::from_value(v.clone())?;
        ensure!(
            (1..=1024).contains(&r[2]) && (1..=1024).contains(&r[3]),
            "crop must be 1..1024 pixels per side"
        );
        r
    } else {
        [0, 0, width, height]
    };
    frames::with_source(api, t, false, region, |s| {
        let frame = s.next()?;
        let mut image = DynamicImage::ImageRgb8(frame.pixels);
        if args["annotate"] == true {
            let regions: Vec<[u32; 4]> = args
                .get("annotations")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?
                .unwrap_or_default();
            let point = args
                .get("point")
                .cloned()
                .map(serde_json::from_value)
                .transpose()?;
            image = DynamicImage::ImageRgb8(crate::analysis::annotate(
                image.to_rgb8(),
                &regions,
                point,
            )?);
        }
        if args.get("region").is_none() && (width > 960 || height > 540) {
            image = image.thumbnail(960, 540);
        }
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png)?;
        let hash = format!("{:x}", Sha256::digest(bytes.get_ref()));
        let change_digest = crate::analysis::digest(&image.to_rgb8());
        let unchanged =
            args["if_changed_since"] == hash || args["if_changed_since"] == change_digest;
        let mut out = json!({"input_authorized":false,"captured_at_ms":frame.meta["capturedAtMs"],"window_size":t.size,"region":region,"image_size":[image.width(),image.height()],"image_digest":hash,"change_digest":change_digest,"unchanged":unchanged});
        if !unchanged {
            out["image"] = json!({"type":"image","mimeType":"image/png","data":STANDARD.encode(bytes.get_ref())});
        }
        Ok(out)
    })
}
pub fn content(mut v: Value) -> Value {
    let image = v.as_object_mut().and_then(|m| m.remove("image"));
    let mut content = vec![json!({"type":"text","text":v.to_string()})];
    if let Some(item) = image {
        content.push(item);
    }
    json!({"content":content,"structuredContent":v})
}

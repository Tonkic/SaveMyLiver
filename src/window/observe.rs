//! Read-only feature extraction. The only frame operation here is a bounded read.
use super::geometry;
use crate::{
    anchors::{anchor, validate_mask},
    frames::Frame,
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::time::Instant;

pub(super) trait Stream {
    fn next(&mut self) -> Result<Frame>;
    fn transport_name(&self) -> &'static str;
}

pub(super) trait Screens {
    fn size(&self) -> [u32; 2];
    fn read(
        &self,
        area: [u32; 4],
        work: impl FnOnce(&mut dyn Stream) -> Result<Value>,
    ) -> Result<Value>;
    fn status(&self) -> Result<Value>;
    fn image(&self, frame: Frame, transport: &str, area: [u32; 4], args: &Value) -> Result<Value>;
}

pub(super) fn analyze(screens: &impl Screens, args: &Value) -> Result<Value> {
    if args["include_status"] == true || args["include_image"] == true {
        ensure!(
            (args.get("ocr_query").is_some() || args.get("ocr_queries").is_some())
                && args["auto"] != true
                && ["frames", "regions", "minimap", "color_blob"]
                    .iter()
                    .all(|k| args.get(*k).is_none()),
            "combined observation requires OCR search only"
        );
    }
    if args["auto"] == true || args.get("frames").is_some() {
        return automatic(screens, args);
    }
    if let Some(spec) = args.get("minimap") {
        return minimap(screens, args, spec);
    }
    if let Some(spec) = args.get("color_blob") {
        return blob(screens, args, spec);
    }
    if let Some(list) = args.get("regions") {
        return regions(screens, args, list);
    }
    region(screens, args)
}

fn automatic(screens: &impl Screens, args: &Value) -> Result<Value> {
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
        geometry::map_region(args, screens.size())?
    } else {
        ensure!(
            args.get("base_size").is_none(),
            "base_size requires a region"
        );
        [0, 0, screens.size()[0], screens.size()[1]]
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
    screens.read(area, |source| {
        let mut samples = Vec::with_capacity(count);
        for _ in 0..count {
            samples.push(source.next()?.pixels);
        }
        let mut v = crate::analysis::analyze(&samples, language)?;
        v["region"] = json!(area);
        v["size"] = json!(screens.size());
        v["transport"] = json!(source.transport_name());
        let [px, py, pw, ph]: [u32; 4] = serde_json::from_value(v["probe"].clone())?;
        if v["selected"].is_object() {
            v["selected"]["region"] = json!([area[0] + px, area[1] + py, pw, ph]);
            geometry::locate(
                &mut v["selected"],
                area[0] + px,
                area[1] + py,
                screens.size(),
            );
        }
        Ok(v)
    })
}

fn minimap(screens: &impl Screens, args: &Value, raw_minimap: &Value) -> Result<Value> {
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
        geometry::scale_minimap_spec(&mut spec, base, screens.size())?;
    }
    let validated = spec.validate(screens.size())?;
    let area = validated.capture_area;
    let origin = [area[0], area[1]];
    screens.read(area, |source| {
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
            "size": screens.size(),
            "transport": source.transport_name(),
            "first_us": first,
            "second_us": second,
            "input_authorized": false
        }))
    })
}

fn blob(screens: &impl Screens, args: &Value, raw_blob: &Value) -> Result<Value> {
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
    let mut spec: crate::recognition::ColorBlobSpec = serde_json::from_value(raw_blob.clone())?;
    if spec.search_region.is_none() && args.get("region").is_some() {
        spec.search_region = Some(geometry::map_region(args, screens.size())?);
    } else if let Some(sr) = spec.search_region
        && let Some(base) = args.get("base_size")
    {
        spec.search_region = Some(geometry::map_region(
            &json!({"region": sr, "base_size": base}),
            screens.size(),
        )?);
    } else if args.get("base_size").is_some() {
        anyhow::bail!("base_size requires region or color_blob.search_region");
    }
    let area = spec.validate(screens.size())?;
    let local = [0, 0, area[2], area[3]];
    let origin = [area[0], area[1]];
    screens.read(area, |source| {
        let start = Instant::now();
        let a = source.next()?;
        let first = start.elapsed().as_micros();
        let b = source.next()?;
        let second = start.elapsed().as_micros() - first;
        let blob =
            crate::recognition::confirm_color_blob(&a.pixels, &b.pixels, &spec, local, origin)?;
        Ok(json!({
            "color_blob": blob,
            "search_region": area,
            "size": screens.size(),
            "transport": source.transport_name(),
            "first_us": first,
            "second_us": second,
            "input_authorized": false
        }))
    })
}

fn regions(screens: &impl Screens, args: &Value, raw_list: &Value) -> Result<Value> {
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
        let region = geometry::map_region(&map_arg, screens.size())?;
        let [x, y, w, h] = region;
        ensure!(
            (8..=512).contains(&w)
                && (8..=512).contains(&h)
                && x.saturating_add(w) <= screens.size()[0]
                && y.saturating_add(h) <= screens.size()[1]
                && (!white_text || (w >= 32 && h >= 12)),
            "invalid region size"
        );
        validate_mask(region, white_text, mask, None)?;
        crate::recognition::validate_mode(region, white_text, mask.is_some(), template, None)?;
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
    screens.read(area, |source| {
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
                let ca =
                    image::imageops::crop_imm(&a.pixels, local[0], local[1], local[2], local[3])
                        .to_image();
                let cb =
                    image::imageops::crop_imm(&b.pixels, local[0], local[1], local[2], local[3])
                        .to_image();
                match crate::recognition::observe(&ca, &cb, None) {
                    Ok(mut res) => {
                        geometry::locate(&mut res, s.region[0], s.region[1], screens.size());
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
            "size": screens.size(),
            "transport": source.transport_name(),
            "first_us": first,
            "second_us": second,
            "input_authorized": false
        }))
    })
}

fn region(screens: &impl Screens, args: &Value) -> Result<Value> {
    let has_ocr_query = args.get("ocr_query").is_some() || args.get("ocr_queries").is_some();
    let ocr_scale = crate::recognition::parse_ocr_scale(args.get("ocr_scale"))?;
    let ocr_engine = crate::recognition::OcrEngineMode::parse(args.get("ocr_engine"))?;
    let explicit_ocr_engine = args.get("ocr_engine").is_some();
    let effective_ocr_lang = ocr_engine.language(args, has_ocr_query);
    if has_ocr_query || ocr_scale.is_some() || explicit_ocr_engine {
        ensure!(
            effective_ocr_lang.is_some(),
            "ocr_query/ocr_queries/ocr_scale/ocr_engine requires ocr_language (or ocr_engine: \"onnx\")"
        );
    }
    if let Some(lang) = effective_ocr_lang {
        let mapped_region = if args.get("region").is_some() {
            Some(geometry::map_region(args, screens.size())?)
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
                            && r[0].saturating_add(r[2]) <= screens.size()[0]
                            && r[1].saturating_add(r[3]) <= screens.size()[1],
                        "OCR region outside window or too small"
                    );
                    r
                }
                None => {
                    ensure!(args.get("base_size").is_none(), "base_size requires region");
                    [0, 0, screens.size()[0], screens.size()[1]]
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
            return screens.read(area, |source| {
                let start = Instant::now();
                let a = source.next()?;
                let b = source.next()?;
                let mut out = crate::recognition::observe_ocr_find(
                    &a.pixels,
                    &b.pixels,
                    lang,
                    white_text,
                    [area[0], area[1]],
                    screens.size(),
                    &queries,
                    ocr_scale,
                    ocr_engine,
                )?;
                out["frames"] = json!(2);
                if args["include_image"] == true {
                    let shot = screens.image(b, source.transport_name(), area, args)?;
                    out.as_object_mut()
                        .unwrap()
                        .extend(shot.as_object().unwrap().clone());
                }
                if args["include_status"] == true {
                    out["status"] = screens.status()?;
                }
                out["region"] = json!(area);
                out["size"] = json!(screens.size());
                out["transport"] = json!(source.transport_name());
                out["elapsed_us"] = json!(start.elapsed().as_micros());
                Ok(out)
            });
        }
    }
    ensure!(args.get("region").is_some(), "region or regions required");
    let region = geometry::map_region(args, screens.size())?;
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
            && x.saturating_add(w) <= screens.size()[0]
            && y.saturating_add(h) <= screens.size()[1]
            && (!white_text || (w >= 32 && h >= 12)),
        "invalid region size"
    );
    validate_mask(region, white_text, mask, None)?;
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
            || (template_scales.is_none() && template_size.is_none() && search_region.is_none()),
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
    screens.read(source_region, |source| {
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
                json!({"template_search":a,"size":screens.size(),"transport":source.transport_name(),"input_authorized":false}),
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
            geometry::locate(&mut result, x, y, screens.size());
            result["region"] = json!(region);
            result["size"] = json!(screens.size());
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
        let mut result = json!({"region":region,"white_text":white_text,"sha256":hash,"size":screens.size(),"transport":source.transport_name(),"input_authorized":false,"first_us":first,"second_us":start.elapsed().as_micros()-first});
        if let Some(mask) = mask {
            result["mask"] = json!(mask);
        }
        Ok(result)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Pair(Cell<u8>);
    impl Stream for Pair {
        fn next(&mut self) -> Result<Frame> {
            let index = self.0.get();
            ensure!(index < 2, "extra capture");
            self.0.set(index + 1);
            let mut pixels = RgbImage::new(32, 16);
            pixels.put_pixel(17, 1, image::Rgb([index * 255, 0, 0]));
            Ok(Frame {
                pixels,
                meta: json!({"frameSeq":index+1}),
            })
        }
        fn transport_name(&self) -> &'static str {
            "offline"
        }
    }
    impl Screens for Pair {
        fn size(&self) -> [u32; 2] {
            [64, 64]
        }
        fn read(
            &self,
            area: [u32; 4],
            work: impl FnOnce(&mut dyn Stream) -> Result<Value>,
        ) -> Result<Value> {
            assert_eq!(area, [8, 8, 32, 16]);
            assert_eq!(self.0.replace(1), 0);
            let mut stream = Pair(Cell::new(0));
            let out = work(&mut stream)?;
            assert_eq!(stream.0.get(), 2);
            Ok(out)
        }
        fn status(&self) -> Result<Value> {
            panic!("no status request")
        }
        fn image(&self, _: Frame, _: &str, _: [u32; 4], _: &Value) -> Result<Value> {
            panic!("no image export")
        }
    }
    #[test]
    fn invalid_regions_are_rejected_before_opening_a_stream() {
        let screens = Pair(Cell::new(0));
        for args in [
            json!({"regions":[[8,8,16,16]],"region":[8,8,16,16]}),
            json!({"regions":[[8,8,16,16]],"ocr_query":"text"}),
            json!({"regions":[[8,8,16,16]],"mask":[1,1,2,2]}),
            json!({"regions":[[8,8,16,16],[56,0,16,16]]}),
        ] {
            assert!(analyze(&screens, &args).is_err());
            assert_eq!(screens.0.get(), 0);
        }
    }

    #[test]
    fn regions_use_one_pair_and_reject_mixed_modes_before_capture() -> Result<()> {
        let screens = Pair(Cell::new(0));
        let mut args = json!({"regions":[[8,8,16,16],[24,8,16,16]],"include_image":true});
        assert!(analyze(&screens, &args).is_err());
        assert_eq!(screens.0.get(), 0);
        args["include_image"] = json!(false);
        let out = analyze(&screens, &args)?;
        assert_eq!(out["input_authorized"], false);
        assert_eq!(out["regions"][0]["stable"], true);
        assert_eq!(out["regions"][1]["stable"], false);
        Ok(())
    }
}

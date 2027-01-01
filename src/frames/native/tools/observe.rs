use super::*;
use crate::{
    anchors,
    recognition::{self, ColorBlobSpec, MinimapHeadingSpec, OcrEngineMode},
};

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Observe {
    region: Option<Area>,
    base_size: Option<Size>,
    white_text: bool,
    mask: Option<Area>,
    template: bool,
    color_blob: Option<ColorBlobSpec>,
    minimap: Option<MinimapHeadingSpec>,
    ocr_language: Option<String>,
    ocr_engine: Option<Value>,
    ocr_scale: Option<Value>,
    ocr_query: Option<String>,
    ocr_queries: Option<Vec<String>>,
    auto: bool,
    frames: Option<usize>,
}

pub(super) struct Ocr {
    pub language: String,
    pub queries: Vec<String>,
    pub scale: Option<u32>,
    pub engine: OcrEngineMode,
}

impl Ocr {
    pub fn parse(
        language: Option<String>,
        engine: Option<&Value>,
        scale: Option<&Value>,
        query: Option<String>,
        queries: Option<Vec<String>>,
    ) -> Result<Self> {
        let engine = OcrEngineMode::parse(engine)?;
        let language = language
            .or_else(|| {
                (engine == OcrEngineMode::Onnx
                    || (engine == OcrEngineMode::Auto && crate::ocr_onnx::models_present()))
                .then(|| "multi".to_owned())
            })
            .context("ocr_language or ONNX required")?;
        let scale = recognition::parse_ocr_scale(scale)?;
        ensure!(
            queries.as_ref().is_none_or(|q| !q.is_empty()),
            "empty OCR queries"
        );
        let mut queries = queries.unwrap_or_default();
        queries.extend(query);
        ensure!(
            queries.len() <= 16 && queries.iter().all(|q| !q.trim().is_empty()),
            "invalid OCR queries"
        );
        Ok(Self {
            language,
            queries,
            scale,
            engine,
        })
    }

    pub fn validate(&self, area: Area, white: bool) -> Result<()> {
        ensure!(area[2] >= 8 && area[3] >= 8, "small OCR area");
        recognition::validate_mode(area, white, false, false, Some(&self.language))?;
        recognition::resolve_ocr_scale(area[2], area[3], self.scale)?;
        Ok(())
    }
}

pub(super) fn blob_area(
    spec: &mut ColorBlobSpec,
    area: Option<Area>,
    base: Option<Size>,
    size: Size,
) -> Result<Area> {
    ensure!(
        spec.search_region.is_none() || area.is_none(),
        "conflicting color search regions"
    );
    spec.search_region = Some(checked(spec.search_region.or(area), base, size)?);
    spec.validate(size)
}

pub(super) fn validate_anchor(area: Area, white: bool, mask: Option<Area>) -> Result<()> {
    let [_, _, w, h] = area;
    ensure!(
        (8..=512).contains(&w) && (8..=512).contains(&h) && (!white || (w >= 32 && h >= 12)),
        "invalid anchor size"
    );
    anchors::validate_mask(area, white, mask, None)
}

pub(super) fn run(options: Value, next: &mut Read<'_>) -> Result<Value> {
    let opts: Observe = serde_json::from_value(options)?;
    let auto = opts.auto || opts.frames.is_some();
    let ocr = opts.ocr_query.is_some()
        || opts.ocr_queries.is_some()
        || opts.ocr_engine.is_some()
        || opts.ocr_scale.is_some()
        || (!auto && opts.ocr_language.is_some());
    let exclusive = [
        auto,
        ocr,
        opts.color_blob.is_some(),
        opts.minimap.is_some(),
        opts.template,
        opts.mask.is_some(),
    ];
    ensure!(
        exclusive.into_iter().filter(|v| *v).count() <= 1
            && (!opts.white_text || ocr || !exclusive.contains(&true))
            && (opts.mask.is_none() || opts.base_size.is_none())
            && (opts.minimap.is_none() || (opts.region.is_none() && opts.base_size.is_none())),
        "conflicting native observation modes"
    );
    ensure!(
        opts.region.is_some() || auto || ocr || opts.color_blob.is_some() || opts.minimap.is_some(),
        "region required"
    );
    let count = opts.frames.unwrap_or(if auto { 8 } else { 2 });
    ensure!((2..=32).contains(&count), "invalid observation count");
    let a = next()?.pixels;
    let size: Size = a.dimensions().into();
    let mut out = if let Some(mut spec) = opts.color_blob {
        let area = blob_area(&mut spec, opts.region, opts.base_size, size)?;
        let b = next()?.pixels;
        let blob = recognition::confirm_color_blob(&a, &b, &spec, area, [0, 0])?;
        json!({"color_blob":blob,"search_region":area})
    } else if let Some(spec) = opts.minimap {
        let validated = spec.validate(size)?;
        let b = next()?.pixels;
        let map = recognition::confirm_minimap_heading(&a, &b, &spec, &validated, [0, 0])?;
        json!({"minimap":map,"capture_area":validated.capture_area})
    } else {
        let r = checked(opts.region, opts.base_size, size)?;
        let [x, y, w, h] = r;
        let white = opts.white_text;
        let mut result = if auto {
            ensure!(
                w >= 8 && h >= 8 && w as usize * h as usize * count <= 96_000_000,
                "analysis budget exceeded"
            );
            recognition::validate_mode(r, false, false, false, opts.ocr_language.as_deref())?;
            let mut samples = vec![crop(&a, r)];
            for _ in 1..count {
                samples.push(crop(&next()?.pixels, r));
            }
            let mut result = crate::analysis::analyze(&samples, opts.ocr_language.as_deref())?;
            if result["selected"].is_object() {
                let [u, v, pw, ph]: Area = serde_json::from_value(result["probe"].clone())?;
                result["selected"]["region"] = json!([x + u, y + v, pw, ph]);
            }
            result
        } else if ocr {
            let spec = Ocr::parse(
                opts.ocr_language,
                opts.ocr_engine.as_ref(),
                opts.ocr_scale.as_ref(),
                opts.ocr_query,
                opts.ocr_queries,
            )?;
            spec.validate(r, white)?;
            recognition::observe_ocr_find(
                &crop(&a, r),
                &crop(&next()?.pixels, r),
                &spec.language,
                white,
                [x, y],
                size,
                &spec.queries,
                spec.scale,
                spec.engine,
            )?
        } else {
            validate_anchor(r, white, opts.mask)?;
            recognition::validate_mode(r, white, opts.mask.is_some(), opts.template, None)?;
            let b = next()?.pixels;
            if opts.template {
                recognition::observe(&crop(&a, r), &crop(&b, r), None)?
            } else {
                let digest = |im| {
                    anchors::anchor(im, r, white, opts.mask)?.context("insufficient text contrast")
                };
                let hash = digest(&a)?;
                ensure!(hash == digest(&b)?, "unstable region");
                let mut item = json!({"sha256":hash,"white_text":white});
                if let Some(mask) = opts.mask {
                    item["mask"] = json!(mask);
                }
                item
            }
        };
        result["region"] = json!(r);
        result
    };
    out["size"] = json!(size);
    out["frames"] = json!(count);
    Ok(out)
}

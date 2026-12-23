//! Pure-Rust ONNX Runtime (DirectML GPU + CPU fallback) PP-OCRv6 text detector and recognizer.
//!
//! Models are stored exclusively in the user data directory (`%LOCALAPPDATA%\SaveMyLiver\models\ocr\ppocrv6`),
//! verified by SHA-256 on download and first load, with zero Python runtime dependency.
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

use crate::recognition::{OcrLine, normalize_ocr_text};
use anyhow::{Context, Result, ensure};
use image::{
    RgbImage,
    imageops::{self, FilterType},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const DET_FILENAME: &str = "PP-OCRv6_det_small.onnx";
pub const DET_URL: &str = "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv6/det/PP-OCRv6_det_small.onnx";
pub const DET_SHA256: &str = "090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f";

pub const REC_FILENAME: &str = "PP-OCRv6_rec_small.onnx";
pub const REC_URL: &str = "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv6/rec/PP-OCRv6_rec_small.onnx";
pub const REC_SHA256: &str = "6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884";

const DET_MIN_SIDE: f64 = 736.0;
const DET_MAX_SIDE: f64 = 1920.0;
const DET_THRESH: f32 = 0.30;
const DET_BOX_THRESH: f32 = 0.50;
const DET_UNCLIP_RATIO: f64 = 1.55;
const DET_MAX_CANDIDATES: usize = 500;
const REC_HEIGHT: u32 = 48;
const REC_MAX_WIDTH: u32 = 1280;
const REC_BATCH: usize = 8;
const REC_MIN_SCORE: f32 = 0.50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrEngineMode {
    Auto,
    Onnx,
    Winrt,
}

impl OcrEngineMode {
    pub fn parse(raw: Option<&Value>) -> Result<Self> {
        match raw {
            None | Some(Value::Null) => Ok(Self::Auto),
            Some(v) => match v
                .as_str()
                .context("ocr_engine must be 'auto', 'onnx', or 'winrt'")?
            {
                "auto" => Ok(Self::Auto),
                "onnx" => Ok(Self::Onnx),
                "winrt" => Ok(Self::Winrt),
                other => {
                    anyhow::bail!("ocr_engine must be 'auto', 'onnx', or 'winrt' (got {other})")
                }
            },
        }
    }
}

pub fn model_dir() -> Result<PathBuf> {
    if let Some(custom) = std::env::var_os("SML_OCR_MODEL_DIR") {
        let p = PathBuf::from(custom);
        ensure!(
            p.is_absolute(),
            "SML_OCR_MODEL_DIR must be an absolute path"
        );
        return Ok(p);
    }
    Ok(crate::packs::home()?
        .join("models")
        .join("ocr")
        .join("ppocrv6"))
}

pub fn models_present() -> bool {
    let Ok(dir) = model_dir() else {
        return false;
    };
    let det = dir.join(DET_FILENAME);
    let rec = dir.join(REC_FILENAME);
    det.metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 100_000)
        && rec
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 100_000)
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn ensure_model_file(
    dir: &Path,
    filename: &str,
    url: &str,
    expected_sha256: &str,
) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let dest = dir.join(filename);
    if dest.is_file() {
        let actual = sha256_file(&dest)?;
        if actual == expected_sha256 {
            return Ok(dest);
        }
        let _ = fs::remove_file(&dest);
    }
    ensure!(url.starts_with("https://"), "model URL must use HTTPS");
    let client = reqwest::blocking::Client::builder()
        .user_agent("SaveMyLiver/0.1 (Windows; Rust)")
        .timeout(std::time::Duration::from_secs(180))
        .build()?;
    let mut resp = client
        .get(url)
        .send()
        .with_context(|| format!("failed to download OCR model {filename}"))?;
    ensure!(
        resp.status().is_success(),
        "OCR model download HTTP {} for {filename}",
        resp.status()
    );
    let part = dir.join(format!("{filename}.part.{}", std::process::id()));
    let write_res = (|| -> Result<String> {
        let mut out = fs::File::create(&part)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            ensure!(
                total <= 256 * 1024 * 1024,
                "OCR model exceeds 256 MB safety limit"
            );
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        out.sync_all()?;
        Ok(format!("{:x}", hasher.finalize()))
    })();
    match write_res {
        Ok(actual) => {
            if actual != expected_sha256 {
                let _ = fs::remove_file(&part);
                anyhow::bail!(
                    "SHA-256 mismatch for {filename}: expected {expected_sha256}, got {actual}"
                );
            }
            fs::rename(&part, &dest)?;
            Ok(dest)
        }
        Err(err) => {
            let _ = fs::remove_file(&part);
            Err(err)
        }
    }
}

pub(crate) fn det_resize_dims(orig_w: u32, orig_h: u32) -> (u32, u32) {
    let w = f64::from(orig_w.max(1));
    let h = f64::from(orig_h.max(1));
    let min_side = w.min(h);
    let max_side = w.max(h);
    let mut ratio = if min_side < DET_MIN_SIDE {
        (DET_MIN_SIDE / min_side).min(3.0)
    } else {
        1.0
    };
    if max_side * ratio > DET_MAX_SIDE {
        ratio = DET_MAX_SIDE / max_side;
    }
    let round32 = |v: f64| -> u32 { (((v / 32.0).round() as u32).max(1)) * 32 };
    (round32(w * ratio), round32(h * ratio))
}

#[derive(Debug, Clone)]
pub(crate) struct DetBox {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub score: f32,
}

pub(crate) fn det_postprocess(
    prob: &[f32],
    det_w: usize,
    det_h: usize,
    orig_w: u32,
    orig_h: u32,
) -> Vec<DetBox> {
    if det_w == 0 || det_h == 0 || prob.len() < det_w * det_h {
        return Vec::new();
    }
    let n = det_w * det_h;
    let mut bin = vec![0u8; n];
    for (b, &p) in bin.iter_mut().zip(&prob[..n]) {
        if p > DET_THRESH {
            *b = 1;
        }
    }
    // 3x3 dilation matching PP-OCRv6 config (`use_dilation: true`)
    let mut dilated = vec![0u8; n];
    for y in 0..det_h {
        let y0 = y.saturating_sub(1);
        let y1 = (y + 1).min(det_h - 1);
        for x in 0..det_w {
            if bin[y * det_w + x] == 0 {
                continue;
            }
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(det_w - 1);
            for yy in y0..=y1 {
                let row = yy * det_w;
                for xx in x0..=x1 {
                    dilated[row + xx] = 1;
                }
            }
        }
    }

    let mut visited = vec![0u8; n];
    let mut queue = VecDeque::new();
    let mut boxes = Vec::new();
    let sx = f64::from(orig_w) / det_w as f64;
    let sy = f64::from(orig_h) / det_h as f64;

    for y in 0..det_h {
        for x in 0..det_w {
            let idx = y * det_w + x;
            if dilated[idx] == 0 || visited[idx] != 0 {
                continue;
            }
            visited[idx] = 1;
            queue.push_back((x, y));
            let (mut min_x, mut max_x) = (x, x);
            let (mut min_y, mut max_y) = (y, y);
            let mut count = 0usize;

            while let Some((cx, cy)) = queue.pop_front() {
                count += 1;
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);

                let ny0 = cy.saturating_sub(1);
                let ny1 = (cy + 1).min(det_h - 1);
                let nx0 = cx.saturating_sub(1);
                let nx1 = (cx + 1).min(det_w - 1);
                for ny in ny0..=ny1 {
                    let row = ny * det_w;
                    for nx in nx0..=nx1 {
                        let ni = row + nx;
                        if dilated[ni] != 0 && visited[ni] == 0 {
                            visited[ni] = 1;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }

            let bw = max_x - min_x + 1;
            let bh = max_y - min_y + 1;
            if bw < 3 || bh < 3 || count < 12 {
                continue;
            }
            // Box score computed over original undilated probability map (`score_mode: fast`)
            let mut sum = 0.0f64;
            let mut area = 0usize;
            for yy in min_y..=max_y {
                let row = yy * det_w;
                for xx in min_x..=max_x {
                    sum += f64::from(prob[row + xx]);
                    area += 1;
                }
            }
            let score = (sum / area.max(1) as f64) as f32;
            if score < DET_BOX_THRESH {
                continue;
            }

            // DBNet unclip expansion for axis-aligned horizontal UI text boxes
            let bw_f = bw as f64;
            let bh_f = bh as f64;
            let raw_pad = (bw_f * bh_f * DET_UNCLIP_RATIO) / (2.0 * (bw_f + bh_f));
            // Subtract ~0.8px already contributed by 3x3 dilation
            let pad = (raw_pad - 0.8).clamp(1.5, bw_f.min(bh_f) * 1.25);
            let ox0 = ((min_x as f64 - pad) * sx)
                .floor()
                .clamp(0.0, f64::from(orig_w.saturating_sub(1))) as u32;
            let oy0 = ((min_y as f64 - pad) * sy)
                .floor()
                .clamp(0.0, f64::from(orig_h.saturating_sub(1))) as u32;
            let ox1 = (((max_x + 1) as f64 + pad) * sx)
                .ceil()
                .clamp(f64::from(ox0 + 1), f64::from(orig_w)) as u32;
            let oy1 = (((max_y + 1) as f64 + pad) * sy)
                .ceil()
                .clamp(f64::from(oy0 + 1), f64::from(orig_h)) as u32;
            if ox1 > ox0 + 1 && oy1 > oy0 + 1 {
                boxes.push(DetBox {
                    x0: ox0,
                    y0: oy0,
                    x1: ox1,
                    y1: oy1,
                    score,
                });
            }
        }
    }

    if boxes.len() > DET_MAX_CANDIDATES {
        boxes.sort_by(|a, b| b.score.total_cmp(&a.score));
        boxes.truncate(DET_MAX_CANDIDATES);
    }
    boxes.sort_by(|a, b| {
        let ay = a.y0 / 12;
        let by = b.y0 / 12;
        ay.cmp(&by).then_with(|| a.x0.cmp(&b.x0))
    });
    boxes
}

pub(crate) fn ctc_decode(
    probs: &[f32],
    steps: usize,
    classes: usize,
    dict: &[String],
) -> Option<(String, f32)> {
    if steps == 0 || classes == 0 || probs.len() < steps * classes {
        return None;
    }
    let mut text = String::new();
    let mut prev = 0usize;
    let mut score_sum = 0.0f64;
    let mut count = 0usize;

    for t in 0..steps {
        let row = &probs[t * classes..(t + 1) * classes];
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (c, &v) in row.iter().enumerate() {
            if v > best_val {
                best_val = v;
                best_idx = c;
            }
        }
        if best_idx != 0 && best_idx != prev {
            if let Some(ch) = dict.get(best_idx) {
                text.push_str(ch);
            }
            score_sum += f64::from(best_val);
            count += 1;
        }
        prev = best_idx;
    }

    if count == 0 {
        return None;
    }
    let trimmed = text.trim().to_owned();
    if trimmed.is_empty() {
        return None;
    }
    let mean_score = (score_sum / count as f64) as f32;
    if mean_score < REC_MIN_SCORE {
        return None;
    }
    Some((trimmed, mean_score))
}

#[cfg(not(windows))]
pub fn recognize_onnx(_: &RgbImage) -> Result<(String, Vec<OcrLine>, Vec<Value>, &'static str)> {
    anyhow::bail!("ONNX DirectML OCR requires Windows")
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use ort::{ep, session::Session, value::Tensor};
    use std::sync::{Mutex, OnceLock};

    struct Engine {
        det: Session,
        det_input: String,
        rec: Session,
        rec_input: String,
        dict: Vec<String>,
        provider: &'static str,
    }

    static ENGINE: OnceLock<Mutex<Engine>> = OnceLock::new();

    fn build_session(
        env: &ort::environment::Environment,
        path: &Path,
    ) -> Result<(Session, &'static str)> {
        let dml_attempt = (|| -> Result<Session> {
            let dml = ep::DirectML::default()
                .with_performance_preference(ep::directml::PerformancePreference::HighPerformance)
                .build();
            let mut builder = Session::builder(env)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .with_parallel_execution(false)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .with_memory_pattern(false)
                .map_err(|e| anyhow::anyhow!("{e}"))?
                .with_execution_providers([dml])
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            builder
                .commit_from_file(path)
                .map_err(|e| anyhow::anyhow!("{e}"))
        })();
        if let Ok(sess) = dml_attempt {
            return Ok((sess, "onnx_directml"));
        }
        let mut builder = Session::builder(env)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .with_memory_pattern(false)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let sess = builder
            .commit_from_file(path)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok((sess, "onnx_cpu"))
    }

    fn init_engine() -> Result<Mutex<Engine>> {
        let dir = model_dir()?;
        let det_path = ensure_model_file(&dir, DET_FILENAME, DET_URL, DET_SHA256)?;
        let rec_path = ensure_model_file(&dir, REC_FILENAME, REC_URL, REC_SHA256)?;
        let env = ort::init()
            .with_name("savemyliver-ocr")
            .build()
            .map_err(|e| anyhow::anyhow!("failed to initialize ONNX Runtime: {e}"))?;
        let (det, det_ep) = build_session(&env, &det_path)?;
        let (rec, rec_ep) = build_session(&env, &rec_path)?;
        let det_input = det
            .inputs()
            .first()
            .map(|i| i.name().to_owned())
            .context("det model missing input")?;
        let rec_input = rec
            .inputs()
            .first()
            .map(|i| i.name().to_owned())
            .context("rec model missing input")?;
        let raw_chars = rec
            .metadata()
            .map_err(|e| anyhow::anyhow!("failed to read rec metadata: {e}"))?
            .custom("character")
            .context("PP-OCRv6 rec model missing embedded character dictionary")?;
        let mut dict = Vec::with_capacity(18_712);
        dict.push(String::new()); // index 0 = CTC blank
        for line in raw_chars.lines() {
            dict.push(line.to_owned());
        }
        dict.push(" ".to_owned()); // final index = space
        let provider = if det_ep == "onnx_directml" && rec_ep == "onnx_directml" {
            "onnx_directml"
        } else {
            "onnx_cpu"
        };
        Ok(Mutex::new(Engine {
            det,
            det_input,
            rec,
            rec_input,
            dict,
            provider,
        }))
    }

    fn get_engine() -> Result<&'static Mutex<Engine>> {
        if let Some(cached) = ENGINE.get() {
            return Ok(cached);
        }
        let created = init_engine()?;
        let _ = ENGINE.set(created);
        ENGINE
            .get()
            .context("ONNX OCR engine initialization failed")
    }

    pub fn recognize(img: &RgbImage) -> Result<(String, Vec<OcrLine>, Vec<Value>, &'static str)> {
        let mutex = get_engine()?;
        let mut eng = mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("ONNX OCR engine lock poisoned"))?;
        let (orig_w, orig_h) = img.dimensions();
        let (det_w, det_h) = det_resize_dims(orig_w, orig_h);
        let resized = if det_w == orig_w && det_h == orig_h {
            img.clone()
        } else {
            imageops::resize(img, det_w, det_h, FilterType::Triangle)
        };

        let plane = (det_w as usize) * (det_h as usize);
        let mut det_buf = vec![0.0f32; 3 * plane];
        let (b_ch, rest) = det_buf.split_at_mut(plane);
        let (g_ch, r_ch) = rest.split_at_mut(plane);
        for (i, px) in resized.pixels().enumerate() {
            b_ch[i] = f32::from(px[2]) / 127.5 - 1.0;
            g_ch[i] = f32::from(px[1]) / 127.5 - 1.0;
            r_ch[i] = f32::from(px[0]) / 127.5 - 1.0;
        }

        let det_tensor = Tensor::from_array(([1usize, 3, det_h as usize, det_w as usize], det_buf))
            .map_err(|e| anyhow::anyhow!("det tensor build failed: {e}"))?;
        let det_input_name = eng.det_input.clone();
        let det_prob = {
            let outputs = eng
                .det
                .run(ort::inputs![det_input_name.as_str() => det_tensor])
                .map_err(|e| anyhow::anyhow!("det inference failed: {e}"))?;
            let (shape, data) = outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| anyhow::anyhow!("det output extract failed: {e}"))?;
            let out_h = shape.get(2).copied().unwrap_or(det_h as i64) as usize;
            let out_w = shape.get(3).copied().unwrap_or(det_w as i64) as usize;
            (out_w, out_h, data.to_vec())
        };

        let mut det_boxes = det_postprocess(&det_prob.2, det_prob.0, det_prob.1, orig_w, orig_h);
        if det_boxes.is_empty() && orig_w <= 512 && orig_h <= 96 && orig_w >= 8 && orig_h >= 8 {
            det_boxes.push(DetBox {
                x0: 0,
                y0: 0,
                x1: orig_w,
                y1: orig_h,
                score: 1.0,
            });
        }
        if det_boxes.is_empty() {
            return Ok((String::new(), Vec::new(), Vec::new(), eng.provider));
        }

        // Group crops by aspect ratio for minimal padding waste in rec batches
        let mut order: Vec<usize> = (0..det_boxes.len()).collect();
        order.sort_by(|&a, &b| {
            let ba = &det_boxes[a];
            let bb = &det_boxes[b];
            let ra = f64::from(ba.x1 - ba.x0) / f64::from((ba.y1 - ba.y0).max(1));
            let rb = f64::from(bb.x1 - bb.x0) / f64::from((bb.y1 - bb.y0).max(1));
            ra.total_cmp(&rb)
        });

        let rec_input_name = eng.rec_input.clone();
        let mut results: Vec<(usize, OcrLine, f32)> = Vec::with_capacity(det_boxes.len());

        for chunk in order.chunks(REC_BATCH) {
            let batch_n = chunk.len();
            let mut crops = Vec::with_capacity(batch_n);
            let mut max_rw = 8u32;
            for &idx in chunk {
                let b = &det_boxes[idx];
                let cw = (b.x1 - b.x0).max(1);
                let ch = (b.y1 - b.y0).max(1);
                let rw = ((f64::from(REC_HEIGHT) * f64::from(cw) / f64::from(ch)).ceil() as u32)
                    .clamp(8, REC_MAX_WIDTH);
                max_rw = max_rw.max(rw);
                let crop = imageops::crop_imm(img, b.x0, b.y0, cw, ch).to_image();
                let scaled = imageops::resize(&crop, rw, REC_HEIGHT, FilterType::Triangle);
                crops.push((idx, scaled, rw));
            }
            let batch_w = (max_rw.div_ceil(8) * 8) as usize;
            let rec_h = REC_HEIGHT as usize;
            let ch_stride = rec_h * batch_w;
            let item_stride = 3 * ch_stride;
            let mut rec_buf = vec![0.0f32; batch_n * item_stride];

            for (bi, (_, scaled, rw)) in crops.iter().enumerate() {
                let base = bi * item_stride;
                let rw_u = *rw as usize;
                for y in 0..rec_h {
                    let row_off = y * batch_w;
                    for x in 0..rw_u {
                        let px = scaled.get_pixel(x as u32, y as u32);
                        rec_buf[base + row_off + x] = f32::from(px[2]) / 127.5 - 1.0;
                        rec_buf[base + ch_stride + row_off + x] = f32::from(px[1]) / 127.5 - 1.0;
                        rec_buf[base + 2 * ch_stride + row_off + x] =
                            f32::from(px[0]) / 127.5 - 1.0;
                    }
                }
            }

            let rec_tensor = Tensor::from_array(([batch_n, 3, rec_h, batch_w], rec_buf))
                .map_err(|e| anyhow::anyhow!("rec tensor build failed: {e}"))?;
            let (steps, classes, out_vec) = {
                let outputs = eng
                    .rec
                    .run(ort::inputs![rec_input_name.as_str() => rec_tensor])
                    .map_err(|e| anyhow::anyhow!("rec inference failed: {e}"))?;
                let (shape, data) = outputs[0]
                    .try_extract_tensor::<f32>()
                    .map_err(|e| anyhow::anyhow!("rec output extract failed: {e}"))?;
                let steps = shape.get(1).copied().unwrap_or(0) as usize;
                let classes = shape.get(2).copied().unwrap_or(0) as usize;
                (steps, classes, data.to_vec())
            };

            let item_elems = steps * classes;
            for (bi, (idx, _, _)) in crops.iter().enumerate() {
                if item_elems == 0 || (bi + 1) * item_elems > out_vec.len() {
                    continue;
                }
                let slice = &out_vec[bi * item_elems..(bi + 1) * item_elems];
                if let Some((text, score)) = ctc_decode(slice, steps, classes, &eng.dict) {
                    let b = &det_boxes[*idx];
                    let x = f64::from(b.x0);
                    let y = f64::from(b.y0);
                    let w = f64::from(b.x1 - b.x0);
                    let h = f64::from(b.y1 - b.y0);
                    let compact = normalize_ocr_text(&text);
                    results.push((
                        *idx,
                        OcrLine {
                            text,
                            compact,
                            rect: [x, y, w, h],
                            center: [x + w / 2.0, y + h / 2.0],
                        },
                        score,
                    ));
                }
            }
        }

        // Restore original reading order (sorted det_boxes index)
        results.sort_by_key(|(idx, _, _)| *idx);
        let mut lines = Vec::with_capacity(results.len());
        let mut boxes_json = Vec::with_capacity(results.len());
        for (_, line, score) in results {
            boxes_json.push(json!({
                "text": line.text,
                "rect": line.rect,
                "score": (f64::from(score) * 10_000.0).round() / 10_000.0
            }));
            lines.push(line);
        }
        let full_text = lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Ok((full_text, lines, boxes_json, eng.provider))
    }
}

#[cfg(windows)]
pub fn recognize_onnx(img: &RgbImage) -> Result<(String, Vec<OcrLine>, Vec<Value>, &'static str)> {
    win_impl::recognize(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn det_resize_and_postprocess_extract_reading_order_boxes() {
        assert_eq!(det_resize_dims(1920, 1080), (1920, 1088));
        assert_eq!(det_resize_dims(640, 360), (1312, 736));
        assert_eq!(det_resize_dims(128, 32), (384, 96));

        // Synthetic 160x96 probability map with two crisp boxes and one low-score noise patch
        let (dw, dh) = (160usize, 96usize);
        let mut prob = vec![0.0f32; dw * dh];
        // Box 1 (top-left): x=20..60, y=12..24, score=0.9
        for y in 12..24 {
            for x in 20..60 {
                prob[y * dw + x] = 0.9;
            }
        }
        // Box 2 (bottom-right): x=80..130, y=60..72, score=0.85
        for y in 60..72 {
            for x in 80..130 {
                prob[y * dw + x] = 0.85;
            }
        }
        // Low-score noise (below DET_BOX_THRESH=0.5): x=10..30, y=70..80, score=0.35
        for y in 70..80 {
            for x in 10..30 {
                prob[y * dw + x] = 0.35;
            }
        }

        let boxes = det_postprocess(&prob, dw, dh, 1920, 1080);
        assert_eq!(boxes.len(), 2);
        assert!(boxes[0].y0 < boxes[1].y0);
        assert!(boxes[0].x0 < 260 && boxes[0].x1 > 700);
        assert!(boxes[1].x0 < 980 && boxes[1].x1 > 1540);
    }

    #[test]
    fn ctc_decode_collapses_repeats_drops_blanks_and_filters_low_score() {
        let dict: Vec<String> = vec!["".into(), "货".into(), "币".into(), " ".into()];
        let classes = dict.len();
        // Timesteps: [blank, 货, 货, blank, 币, space, 货]
        let seq = [
            (0, 0.99),
            (1, 0.95),
            (1, 0.92),
            (0, 0.98),
            (2, 0.90),
            (3, 0.88),
            (1, 0.91),
        ];
        let mut probs = vec![0.0f32; seq.len() * classes];
        for (t, &(idx, p)) in seq.iter().enumerate() {
            probs[t * classes + idx] = p;
        }
        let (text, score) = ctc_decode(&probs, seq.len(), classes, &dict).unwrap();
        assert_eq!(text, "货币 货");
        assert!(score > 0.89);

        // Low-confidence sequence (< 0.50) rejected
        let low_seq = [(1, 0.30), (2, 0.35)];
        let mut low = vec![0.0f32; low_seq.len() * classes];
        for (t, &(idx, p)) in low_seq.iter().enumerate() {
            low[t * classes + idx] = p;
        }
        assert!(ctc_decode(&low, low_seq.len(), classes, &dict).is_none());
    }

    #[test]
    fn ocr_engine_mode_parses_valid_and_rejects_invalid() {
        assert_eq!(OcrEngineMode::parse(None).unwrap(), OcrEngineMode::Auto);
        assert_eq!(
            OcrEngineMode::parse(Some(&json!("auto"))).unwrap(),
            OcrEngineMode::Auto
        );
        assert_eq!(
            OcrEngineMode::parse(Some(&json!("onnx"))).unwrap(),
            OcrEngineMode::Onnx
        );
        assert_eq!(
            OcrEngineMode::parse(Some(&json!("winrt"))).unwrap(),
            OcrEngineMode::Winrt
        );
        assert!(OcrEngineMode::parse(Some(&json!("tesseract"))).is_err());
    }
}

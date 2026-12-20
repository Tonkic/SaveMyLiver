//! Fixed-location edge templates for the fast path. OCR is observation only.
use anyhow::{Result, ensure};
use image::RgbImage;
use image::imageops::{self, FilterType};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const MIN_SCORE: f64 = 0.99;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    edges_v1: Vec<i8>,
}

pub fn validate_mode(
    [_, _, w, h]: [u32; 4],
    white: bool,
    masked: bool,
    template: bool,
    language: Option<&str>,
) -> Result<()> {
    ensure!(
        [white || language.is_some(), masked, template]
            .into_iter()
            .filter(|x| *x)
            .count()
            <= 1,
        "conflicting recognition modes"
    );
    if template {
        ensure!(
            (256..=16384).contains(&w.saturating_mul(h)),
            "template must contain 256..16384 pixels"
        );
    }
    if let Some(tag) = language {
        ensure!(
            (2..=32).contains(&tag.len())
                && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "invalid OCR language"
        );
    }
    Ok(())
}

impl Template {
    // Each 2x2 cell stores signed horizontal and vertical contrasts, not its color.
    fn extract(img: &RgbImage, region: [u32; 4]) -> Result<Self> {
        validate_mode(region, false, false, true, None)?;
        let [x, y, w, h] = region;
        ensure!(
            x.saturating_add(w) <= img.width() && y.saturating_add(h) <= img.height(),
            "template outside frame"
        );
        let luma = |u, v| {
            let [r, g, b] = img.get_pixel(u, v).0.map(i32::from);
            (77 * r + 150 * g + 29 * b) / 256
        };
        let mut edges_v1 = Vec::with_capacity((w.div_ceil(2) * h.div_ceil(2) * 2) as usize);
        for j in (y..y + h).step_by(2) {
            for i in (x..x + w).step_by(2) {
                let right = (i + 1).min(x + w - 1);
                let bottom = (j + 1).min(y + h - 1);
                let (a, b, c, d) = (
                    luma(i, j),
                    luma(right, j),
                    luma(i, bottom),
                    luma(right, bottom),
                );
                edges_v1.extend([((b + d - a - c) / 4) as i8, ((c + d - a - b) / 4) as i8]);
            }
        }
        Ok(Self { edges_v1 })
    }
    fn digest(&self, w: u32, h: u32) -> String {
        let mut hash = Sha256::new();
        hash.update(b"edges_v1");
        hash.update(w.to_le_bytes());
        hash.update(h.to_le_bytes());
        hash.update(self.edges_v1.iter().map(|&x| x as u8).collect::<Vec<_>>());
        format!("{:x}", hash.finalize())
    }
    fn energy(&self) -> i64 {
        self.edges_v1.iter().map(|&x| i64::from(x).pow(2)).sum()
    }
    fn distinctive(&self) -> bool {
        self.energy() >= 64 * self.edges_v1.len() as i64
            && self
                .edges_v1
                .iter()
                .filter(|x| x.unsigned_abs() >= 12)
                .count()
                >= 32
    }
    pub fn validate(&self, region: [u32; 4], digest: &str) -> Result<()> {
        validate_mode(region, false, false, true, None)?;
        let [_, _, w, h] = region;
        ensure!(
            self.edges_v1.len() == (2 * w.div_ceil(2) * h.div_ceil(2)) as usize
                && self.distinctive()
                && self.digest(w, h) == digest,
            "invalid edge template"
        );
        Ok(())
    }
    fn score(&self, other: &Self) -> f64 {
        if self.edges_v1.len() != other.edges_v1.len()
            || !self.distinctive()
            || !other.distinctive()
        {
            return 0.0;
        }
        let dot: i64 = self
            .edges_v1
            .iter()
            .zip(&other.edges_v1)
            .map(|(&a, &b)| i64::from(a) * i64::from(b))
            .sum();
        dot as f64 / ((self.energy() as f64) * (other.energy() as f64)).sqrt()
    }
    pub fn matches(&self, img: &RgbImage, region: [u32; 4]) -> Result<bool> {
        Ok(self.score(&Self::extract(img, region)?) >= MIN_SCORE)
    }

    pub fn search_template(
        reference: &Template,
        image: &RgbImage,
        size: [u32; 2],
        area: [u32; 4],
    ) -> Result<Value> {
        Self::search_template_multiscale(reference, image, size, area, &[1.0])
    }
    pub fn search_template_multiscale(
        reference: &Template,
        image: &RgbImage,
        size: [u32; 2],
        area: [u32; 4],
        scales: &[f32],
    ) -> Result<Value> {
        let [tw, th] = size;
        let [x, y, w, h] = area;
        ensure!(
            !scales.is_empty() && scales.len() <= 8,
            "invalid template scales"
        );
        ensure!(
            scales
                .iter()
                .all(|s| s.is_finite() && (0.5..=2.0).contains(s)),
            "template scales must be between 0.5 and 2.0"
        );
        ensure!(
            (256..=16384).contains(&tw.saturating_mul(th))
                && x.saturating_add(w) <= image.width()
                && y.saturating_add(h) <= image.height(),
            "invalid template search area"
        );
        ensure!(
            reference.distinctive()
                && reference.edges_v1.len() == (tw.div_ceil(2) * th.div_ceil(2) * 2) as usize,
            "invalid reference dimensions"
        );
        let mut matches = 0;
        let mut budget = 64_000_000u64;
        let mut seen = std::collections::HashSet::new();
        let mut best = 0.0;
        let mut at = None;
        let mut best_scale = 1.0;
        for &scale in scales {
            let cw = ((tw as f32 * scale).round() as u32).max(2);
            let ch = ((th as f32 * scale).round() as u32).max(2);
            if cw > w || ch > h || !seen.insert((cw, ch)) {
                continue;
            }
            let cost = u64::from(w - cw + 1) * u64::from(h - ch + 1) * u64::from(tw * th);
            ensure!(cost <= budget, "narrow template search area");
            budget -= cost;
            for yy in y..=y + h - ch {
                for xx in x..=x + w - cw {
                    let candidate = if (cw, ch) == (tw, th) {
                        Self::extract(image, [xx, yy, tw, th])?
                    } else {
                        let crop = imageops::crop_imm(image, xx, yy, cw, ch).to_image();
                        let resized = imageops::resize(&crop, tw, th, FilterType::Nearest);
                        Self::extract(&resized, [0, 0, tw, th])?
                    };
                    let score = reference.score(&candidate);
                    if score >= MIN_SCORE {
                        matches += 1;
                    }
                    if score > best {
                        best = score;
                        at = Some([xx, yy, cw, ch]);
                        best_scale = scale;
                    }
                }
            }
        }
        ensure!(!seen.is_empty(), "template larger than search area");
        Ok(
            json!({"region":at,"scale":best_scale,"score":best,"min_score":MIN_SCORE,"matched":matches==1,"ambiguous":matches>1,"input_authorized":false}),
        )
    }
}

pub fn observe(a: &RgbImage, b: &RgbImage, ocr: Option<(&str, bool)>) -> Result<Value> {
    ensure!(a.dimensions() == b.dimensions(), "frame dimensions changed");
    if let Some((language, white)) = ocr {
        return read_text(a, b, language, white);
    }
    let (w, h) = a.dimensions();
    let region = [0, 0, w, h];
    let template = Template::extract(a, region)?;
    let score = template.score(&Template::extract(b, region)?);
    ensure!(score >= MIN_SCORE, "unstable or low contrast template");
    Ok(
        json!({"template":template,"sha256":template.digest(w,h),"score":score,"min_score":MIN_SCORE}),
    )
}

#[cfg(not(windows))]
fn read_text(_: &RgbImage, _: &RgbImage, _: &str, _: bool) -> Result<Value> {
    anyhow::bail!("OCR requires Windows")
}

#[cfg(windows)]
fn read_text(a: &RgbImage, b: &RgbImage, language: &str, white: bool) -> Result<Value> {
    use anyhow::Context;
    use windows::{
        Globalization::Language,
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Security::Cryptography::CryptographicBuffer,
        core::HSTRING,
    };
    let lang = Language::CreateLanguage(&HSTRING::from(language))?;
    let engine =
        OcrEngine::TryCreateFromLanguage(&lang).context("Windows OCR language unavailable")?;
    let read = |img: &RgbImage| -> Result<(String, Vec<Value>)> {
        let (w, h) = img.dimensions();
        let enhanced;
        let (input, pad) = if white {
            enhanced = RgbImage::from_fn(w + 32, h + 32, |x, y| {
                if x < 16 || y < 16 || x >= w + 16 || y >= h + 16 {
                    return image::Rgb([255; 3]);
                }
                let p = img.get_pixel(x - 16, y - 16);
                let min = i32::from(p[0].min(p[1]).min(p[2]));
                image::Rgb([(128 + 4 * (200 - min)).clamp(0, 255) as u8; 3])
            });
            (&enhanced, 0)
        } else {
            (img, 16)
        };
        let scaled = image::imageops::resize(
            input,
            input.width() * 2,
            input.height() * 2,
            image::imageops::FilterType::Triangle,
        );
        let (width, height) = (scaled.width() + 2 * pad, scaled.height() + 2 * pad);
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for px in pixels.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        for (x, y, p) in scaled.enumerate_pixels() {
            let i = (((y + pad) * width + x + pad) * 4) as usize;
            pixels[i..i + 3].copy_from_slice(&[p[2], p[1], p[0]]);
        }
        let buffer = CryptographicBuffer::CreateFromByteArray(&pixels)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
        )?;
        let result = engine.RecognizeAsync(&bitmap)?.get()?;
        let text = result.Text()?.to_string();
        let origin = if white { 32.0 } else { 16.0 };
        let lines = result.Lines()?;
        let mut boxes = Vec::new();
        for i in 0..lines.Size()? {
            let words = lines.GetAt(i)?.Words()?;
            for j in 0..words.Size()? {
                let word = words.GetAt(j)?;
                let r = word.BoundingRect()?;
                boxes.push(json!({"text":word.Text()?.to_string(),"rect":[((r.X-origin)/2.0).max(0.0),((r.Y-origin)/2.0).max(0.0),(r.Width/2.0),(r.Height/2.0)]}));
            }
        }
        Ok((text.trim().to_owned(), boxes))
    };
    let (first, first_boxes) = read(a)?;
    let (second, second_boxes) = read(b)?;
    ensure!(
        stable_words(&first_boxes, &second_boxes),
        "unstable OCR position"
    );
    ensure!(
        !first.is_empty() && first == second,
        "empty or unstable OCR text"
    );
    Ok(
        json!({"ocr_language":language,"white_text":white,"text":first,"boxes":first_boxes,"reference_only":true}),
    )
}

#[cfg(any(windows, test))]
fn stable_words(a: &[Value], b: &[Value]) -> bool {
    !a.is_empty()
        && a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a["text"].is_string()
                && a["text"] == b["text"]
                && (0..4).all(|i: usize| {
                    a["rect"][i]
                        .as_f64()
                        .zip(b["rect"][i].as_f64())
                        .is_some_and(|(x, y)| (x - y).abs() <= 2.0)
                })
        })
}

#[test]
fn word_position_tolerance() {
    let word = |x| [json!({"text":"ok","rect":[x,2,4,8]})];
    assert!(stable_words(&word(0.0), &word(2.0)));
    assert!(!stable_words(&word(0.0), &word(2.1)));
    assert!(!stable_words(&[], &[]));
}

#[test]
fn bounded_unique_search() -> Result<()> {
    let patch = RgbImage::from_fn(16, 16, |x, y| {
        image::Rgb([((x * 73 + y * 97 + x * y * 17) % 256) as u8; 3])
    });
    let t = Template::extract(&patch, [0, 0, 16, 16])?;
    let mut img = RgbImage::new(40, 22);
    imageops::replace(&mut img, &patch, 3, 5);
    let search = |im: &RgbImage, area| Template::search_template(&t, im, [16, 16], area);
    let found = search(&img, [0, 0, 40, 22])?;
    assert_eq!(found["region"], json!([3, 5, 16, 16]));
    assert_eq!(found["matched"], true);
    imageops::replace(&mut img, &patch, 23, 5);
    let duplicate = search(&img, [0, 0, 40, 22])?;
    assert_eq!(duplicate["ambiguous"], true);
    assert_eq!(duplicate["matched"], false);
    assert!(search(&img, [0, 0, 15, 16]).is_err());
    assert!(search(&img, [1, 0, 40, 22]).is_err());
    assert!(
        search(&RgbImage::new(520, 520), [0, 0, 520, 520])
            .unwrap_err()
            .to_string()
            .contains("narrow")
    );
    let big = imageops::resize(&patch, 32, 32, FilterType::Nearest);
    let scaled =
        Template::search_template_multiscale(&t, &big, [16, 16], [0, 0, 32, 32], &[1.0, 2.0, 2.0])?;
    assert_eq!(scaled["matched"], true);
    assert_eq!(scaled["scale"], 2.0);
    Ok(())
}

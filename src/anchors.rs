//! Exact visual anchors for analysis, graph validation and execution. No window or input access.
use anyhow::{Result, ensure};
use image::RgbImage;
use sha2::{Digest, Sha256};

/// Mask coordinates are relative to the region; a click is in window coordinates.
pub fn validate_mask(
    [x, y, w, h]: [u32; 4],
    white: bool,
    mask: Option<[u32; 4]>,
    point: Option<[u32; 2]>,
) -> Result<()> {
    if let Some([u, v, a, b]) = mask {
        let area = u64::from(w) * u64::from(h);
        let excluded = u64::from(a) * u64::from(b);
        ensure!(
            !white
                && a > 0
                && b > 0
                && u.checked_add(a).is_some_and(|end| end <= w)
                && v.checked_add(b).is_some_and(|end| end <= h)
                && excluded <= area / 2
                && area - excluded >= 64,
            "invalid RGB mask"
        );
        if let Some([px, py]) = point {
            let inside = |pos: u32, origin, offset, size| {
                pos.checked_sub(origin)
                    .is_some_and(|p| (offset..offset + size).contains(&p))
            };
            ensure!(
                !inside(px, x, u, a) || !inside(py, y, v, b),
                "masked click point"
            );
        }
    }
    Ok(())
}

pub fn fingerprint(img: &RgbImage, region: [u32; 4]) -> Result<String> {
    rgb_digest(img, region, None)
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
        validate_mask([x, y, w, h], false, mask, None)?;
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

pub fn anchor(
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

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn mask_binds_geometry_and_only_skips_excluded_pixels() -> Result<()> {
        let mut img = RgbImage::new(16, 8);
        let region = [0, 0, 16, 8];
        let mask = Some([0, 0, 4, 4]);
        let expected = rgb_digest(&img, region, mask)?;
        assert_eq!(
            expected,
            "ba9a7dd8a9dfa339923ce4d0942f422c6f39b9cf2a6f2d7d7880e53cea3dbc21"
        );
        assert_ne!(expected, rgb_digest(&img, region, Some([1, 0, 4, 4]))?);
        assert_eq!(
            fingerprint(&img, region)?,
            format!("{:x}", Sha256::digest([0u8; 384]))
        );
        img.put_pixel(3, 3, Rgb([255; 3]));
        assert_eq!(expected, rgb_digest(&img, region, mask)?);
        img.put_pixel(4, 3, Rgb([255; 3]));
        assert_ne!(expected, rgb_digest(&img, region, mask)?);
        let text = RgbImage::from_fn(32, 12, |x, _| Rgb([if x < 16 { 200 } else { 199 }; 3]));
        assert_eq!(
            anchor(&text, [0, 0, 32, 12], true, None)?.unwrap(),
            "4e954ed199e05d24468fd04742977c320017f726c84500aca1f5e656c487a98f"
        );
        Ok(())
    }

    #[test]
    fn mask_respects_window_origin_and_exclusive_edges() -> Result<()> {
        let region = [100, 50, 16, 8];
        let half = Some([3, 0, 8, 8]);
        for point in [[103, 50], [110, 57]] {
            assert!(validate_mask(region, false, half, Some(point)).is_err());
        }
        for point in [[102, 50], [111, 57], [103, 58], [1, 1]] {
            validate_mask(region, false, half, Some(point))?;
        }
        assert!(validate_mask(region, false, Some([0, 0, 9, 8]), None).is_err());
        assert!(validate_mask(region, false, Some([u32::MAX, 0, 1, 1]), None).is_err());
        let img = RgbImage::new(32, 12);
        assert_eq!(anchor(&img, [0, 0, 32, 12], true, None)?, None);
        assert!(anchor(&img, [0, 0, 32, 12], true, half).is_err());
        Ok(())
    }
}

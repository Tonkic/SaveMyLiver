use crate::analysis::{analyze, change_score};
use image::{Rgb, RgbImage};

#[test]
fn downsample_change_filter_ignores_small_noise_but_sees_panel_change() {
    let a = RgbImage::from_pixel(80, 60, Rgb([100, 100, 100]));
    let mut noise = a.clone();
    noise.put_pixel(3, 3, Rgb([255, 255, 255]));
    assert!(change_score(&a, &noise).unwrap() < 0.01);
    let mut panel = a.clone();
    for y in 0..30 {
        for x in 40..80 {
            panel.put_pixel(x, y, Rgb([220, 220, 220]));
        }
    }
    assert!(change_score(&a, &panel).unwrap() > 0.01);
}

#[test]
fn analysis_reports_dynamic_grid_and_recommendation() {
    let a = RgbImage::from_pixel(80, 60, Rgb([100, 100, 100]));
    let mut b = a.clone();
    for y in 0..30 {
        for x in 40..80 {
            b.put_pixel(x, y, Rgb([220, 220, 220]));
        }
    }
    let v = analyze(&[a.clone(), b.clone(), a, b]).unwrap();
    assert!(
        v["dynamic_regions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["change_rate"] == 1.0)
    );
    assert_eq!(v["input_authorized"], false);
}

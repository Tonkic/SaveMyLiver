use crate::analysis::{analyze, change_score};
use image::{Rgb, RgbImage};
use serde_json::json;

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
    let v = analyze(&[a.clone(), b.clone(), a, b], None).unwrap();
    assert!(
        v["dynamic_regions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["change_rate"] == 1.0)
    );
    assert_eq!(v["input_authorized"], false);
}

#[test]
fn analysis_returns_auto_mask_and_method_scores() {
    let a = RgbImage::from_pixel(80, 60, Rgb([30, 30, 30]));
    let mut b = a.clone();
    for y in 0..10 {
        for x in 0..10 {
            b.put_pixel(x, y, Rgb([240, 240, 240]));
        }
    }
    let expected = crate::anchors::anchor(&a, [0, 0, 80, 60], false, Some([0, 0, 10, 10])).unwrap();
    let v = analyze(&[a.clone(), b.clone(), a, b], None).unwrap();
    assert_eq!(v["selected"]["mask"], json!([0, 0, 10, 10]));
    assert_eq!(v["selected"]["sha256"].as_str(), expected.as_deref());
    assert_eq!(v["input_authorized"], false);
    assert!(
        v["auto_mask_candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == &json!([0, 0, 10, 10]))
    );
    assert_eq!(v["recognition_methods"].as_array().unwrap().len(), 4);
    assert!(v["recommended"].is_string());
}

#[test]
fn channel_edges_and_no_fallback() {
    let a = RgbImage::new(81, 61);
    for color in [[0, 255, 0], [0, 0, 255]] {
        let mut b = a.clone();
        for y in 50..61 {
            for x in 70..81 {
                b.put_pixel(x, y, Rgb(color));
            }
        }
        let v = analyze(&[a.clone(), b], None).unwrap();
        assert_eq!(v["auto_mask_candidates"], json!([[70, 50, 11, 11]]));
        assert_eq!(v["selected"]["mask"], json!([70, 50, 11, 11]));
    }
    let v = analyze(&[a, RgbImage::from_pixel(81, 61, Rgb([255; 3]))], None).unwrap();
    assert_eq!(v["recommended"], "none");
    assert!(v["selected"].is_null());
    assert!(
        v["recognition_methods"][3]["failure"]
            .as_str()
            .unwrap()
            .contains("not requested")
    );
}

use super::*;
use crate::{event::validate, modules::Program};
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

fn graph() -> Value {
    let digest = "a".repeat(64);
    json!({"size":[96,48],"entry":"start","budget":1,"nodes":[
        {"id":"start","region":[8,8,32,16],"sha256":digest,"skill":"click","click":[9,9],"next":["end"],"transition_ms":100,"anchors":[{"region":[48,8,16,16],"sha256":digest}]},
        {"id":"end","region":[8,8,32,16],"sha256":digest,"next":[]}
    ]})
}

#[test]
fn rejects_invalid_anchors_masks_and_deadlines() -> Result<()> {
    validate(&graph())?;
    for patch in [
        json!({"mask":[0,0,2,2]}),
        json!({"mask":[2,1,31,16]}),
        json!({"mask":[0,0,32,9]}),
        json!({"mask":[0,0,0,1]}),
        json!({"mask":[0,0,4294967295u32,2]}),
        json!({"white_text":true,"mask":[3,3,4,4]}),
        json!({"transition_ms":99}),
        json!({"transition_ms":15001}),
        json!({"skill":"click_handoff","next":[]}),
    ] {
        let mut raw = graph();
        raw["nodes"][0]
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(validate(&raw).is_err(), "{patch}");
    }
    for region in [[8, 8, 32, 16], [90, 0, 16, 16], [u32::MAX, 1, 8, 8]] {
        let mut raw = graph();
        raw["nodes"][0]["anchors"][0]["region"] = json!(region);
        assert!(validate(&raw).is_err());
    }
    let mut raw = graph();
    raw["nodes"][0]["anchors"] = json!(
        (0..4)
            .map(|i| json!({"region":[i*8,0,8,8],"sha256":"a".repeat(64)}))
            .collect::<Vec<_>>()
    );
    assert!(validate(&raw).is_err());
    let mut raw = graph();
    raw["nodes"][0]["anchors"][0]["sha256"] = json!("bad");
    assert!(validate(&raw).is_err());
    let mut raw = graph();
    raw["nodes"][1]["transition_ms"] = json!(100);
    assert!(validate(&raw).is_err());
    assert!(validate(&json!({"entry":"a","budget":1,"nodes":[{"id":"a","skill":"wait","transition_ms":100,"next":["a"]}]})).is_err());
    Ok(())
}

#[test]
fn separate_frames_cannot_supply_different_anchors() -> Result<()> {
    let mut raw = graph();
    let area = [8, 8, 56, 16];
    let img = RgbImage::new(56, 16);
    raw["nodes"][0]["sha256"] = json!(fingerprint(&img, [0, 0, 32, 16])?);
    raw["nodes"][0]["anchors"][0]["sha256"] = json!(fingerprint(&img, [40, 0, 16, 16])?);
    let (g, _) = validate(&raw)?;
    assert_eq!(hit(&g, &img, area)?.id, "start");
    for x in [0, 40] {
        let mut frame = img.clone();
        frame.put_pixel(x, 0, Rgb([1; 3]));
        assert!(!matches_node(&g.nodes[0], &frame, area)?);
    }
    raw["nodes"][1]["sha256"] = raw["nodes"][0]["sha256"].clone();
    assert!(hit(&validate(&raw)?.0, &img, area).is_err());
    Ok(())
}

#[test]
fn module_anchors_expand_capture_but_calls_cannot_match_pixels() -> Result<()> {
    let child = graph();
    let (_, pin) = validate(&child)?;
    let mut root = graph();
    root["nodes"][0] = json!({"id":"start","call":{"pack":"child","digest":pin},"next":["end"]});
    let p = Program::from_reader("root", |name| {
        let raw = if name == "child" {
            child.clone()
        } else {
            root.clone()
        };
        let (g, d) = validate(&raw)?;
        Ok((raw, g, d))
    })?;
    assert_eq!(p.area()?, [8, 8, 56, 16]);
    root["nodes"][0]["anchors"] = child["nodes"][0]["anchors"].clone();
    assert!(validate(&root).is_err());
    Ok(())
}

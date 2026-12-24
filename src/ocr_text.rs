//! Common OCR result in crop-local coordinates, independent of the recognition engine.
#[derive(Debug, Clone)]
pub struct OcrLine {
    pub text: String,
    pub compact: String,
    pub rect: [f64; 4],
    pub center: [f64; 2],
}

impl OcrLine {
    #[cfg(any(windows, test))]
    pub fn new(text: String, rect: [f64; 4]) -> Self {
        let [x, y, w, h] = rect;
        Self {
            compact: normalize_ocr_text(&text),
            text,
            rect,
            center: [x + w / 2.0, y + h / 2.0],
        }
    }
}

pub fn normalize_ocr_text(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

#[test]
fn line_preserves_text_and_fractional_crop_coordinates() {
    let text = "Start\u{3000}游 戏\t";
    let rect = [0.5, 1.25, 3.5, 7.0];
    let line = OcrLine::new(text.into(), rect);
    assert_eq!(line.text, text);
    assert_eq!(line.compact, "start游戏");
    assert_eq!(line.rect, rect);
    assert_eq!(line.center, [2.25, 4.75]);
}

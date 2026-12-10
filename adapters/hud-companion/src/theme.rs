//! Design tokens faithfully adapted from the AegisHUD warm-charcoal/amber specification
//! with four selectable dark glass themes.

use crate::canvas::Rgba;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    #[default]
    Amber,
    Jade,
    Frost,
    Crimson,
}

impl ThemeId {
    pub const ALL: [ThemeId; 4] = [
        ThemeId::Amber,
        ThemeId::Jade,
        ThemeId::Frost,
        ThemeId::Crimson,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeId::Amber => "amber",
            ThemeId::Jade => "jade",
            ThemeId::Frost => "frost",
            ThemeId::Crimson => "crimson",
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            ThemeId::Amber => "琥珀炭黑",
            ThemeId::Jade => "翡翠幽林",
            ThemeId::Frost => "极光冰蓝",
            ThemeId::Crimson => "绯樱暮影",
        }
    }

    pub fn tagline_zh(self) -> &'static str {
        match self {
            ThemeId::Amber => "低眩光 · 默认",
            ThemeId::Jade => "护眼 · 冷静",
            ThemeId::Frost => "通透 · 科技",
            ThemeId::Crimson => "微醺 · 质感",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "amber" | "default" | "slate" => Ok(ThemeId::Amber),
            "jade" | "emerald" | "green" => Ok(ThemeId::Jade),
            "frost" | "cobalt" | "blue" => Ok(ThemeId::Frost),
            "crimson" | "sakura" | "rose" => Ok(ThemeId::Crimson),
            other => Err(format!(
                "invalid theme '{other}'; expected one of: amber, jade, frost, crimson"
            )),
        }
    }

    pub fn closest_for_rgb(r: u8, g: u8, b: u8) -> Self {
        let (h, s, _) = rgb_to_hsl(r, g, b);
        if s < 0.14 {
            return ThemeId::Amber;
        }
        if (75.0..175.0).contains(&h) {
            ThemeId::Jade
        } else if (175.0..285.0).contains(&h) {
            ThemeId::Frost
        } else if (285.0..352.0).contains(&h) {
            ThemeId::Crimson
        } else {
            ThemeId::Amber
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            ThemeId::Amber => ThemePalette {
                shell_bg: Rgba::new(22, 21, 19, 215),
                outline: Rgba::new(178, 158, 136, 220),
                on_surface: Rgba::new(244, 246, 250, 255),
                on_surface_variant: Rgba::new(216, 195, 173, 255),
                primary: Rgba::new(255, 193, 116, 255),
                primary_container: Rgba::new(245, 158, 11, 255),
                on_primary_container: Rgba::new(42, 23, 0, 255),
                tertiary: Rgba::new(143, 213, 255, 255),
                success: Rgba::new(16, 185, 129, 255),
                on_success_container: Rgba::new(110, 231, 183, 255),
                error: Rgba::new(255, 180, 171, 255),
                on_error_container: Rgba::new(255, 218, 214, 255),
                swatch: [
                    Rgba::new(23, 22, 20, 255),
                    Rgba::new(245, 158, 11, 255),
                    Rgba::new(251, 191, 36, 255),
                ],
            },
            ThemeId::Jade => ThemePalette {
                shell_bg: Rgba::new(14, 24, 21, 215),
                outline: Rgba::new(124, 176, 156, 220),
                on_surface: Rgba::new(244, 248, 246, 255),
                on_surface_variant: Rgba::new(178, 214, 200, 255),
                primary: Rgba::new(110, 231, 183, 255),
                primary_container: Rgba::new(16, 185, 129, 255),
                on_primary_container: Rgba::new(5, 46, 22, 255),
                tertiary: Rgba::new(125, 211, 252, 255),
                success: Rgba::new(52, 211, 153, 255),
                on_success_container: Rgba::new(110, 231, 183, 255),
                error: Rgba::new(255, 180, 171, 255),
                on_error_container: Rgba::new(255, 218, 214, 255),
                swatch: [
                    Rgba::new(15, 23, 21, 255),
                    Rgba::new(16, 185, 129, 255),
                    Rgba::new(52, 211, 153, 255),
                ],
            },
            ThemeId::Frost => ThemePalette {
                shell_bg: Rgba::new(15, 21, 32, 215),
                outline: Rgba::new(140, 166, 206, 220),
                on_surface: Rgba::new(244, 246, 252, 255),
                on_surface_variant: Rgba::new(186, 204, 228, 255),
                primary: Rgba::new(125, 211, 252, 255),
                primary_container: Rgba::new(56, 189, 248, 255),
                on_primary_container: Rgba::new(8, 34, 52, 255),
                tertiary: Rgba::new(196, 181, 253, 255),
                success: Rgba::new(16, 185, 129, 255),
                on_success_container: Rgba::new(110, 231, 183, 255),
                error: Rgba::new(255, 180, 171, 255),
                on_error_container: Rgba::new(255, 218, 214, 255),
                swatch: [
                    Rgba::new(17, 22, 34, 255),
                    Rgba::new(56, 189, 248, 255),
                    Rgba::new(125, 211, 252, 255),
                ],
            },
            ThemeId::Crimson => ThemePalette {
                shell_bg: Rgba::new(24, 18, 22, 215),
                outline: Rgba::new(186, 144, 162, 220),
                on_surface: Rgba::new(248, 240, 244, 255),
                on_surface_variant: Rgba::new(218, 192, 204, 255),
                primary: Rgba::new(253, 164, 175, 255),
                primary_container: Rgba::new(251, 113, 133, 255),
                on_primary_container: Rgba::new(66, 8, 20, 255),
                tertiary: Rgba::new(255, 193, 116, 255),
                success: Rgba::new(16, 185, 129, 255),
                on_success_container: Rgba::new(110, 231, 183, 255),
                error: Rgba::new(255, 180, 171, 255),
                on_error_container: Rgba::new(255, 218, 214, 255),
                swatch: [
                    Rgba::new(26, 20, 24, 255),
                    Rgba::new(251, 113, 133, 255),
                    Rgba::new(253, 164, 175, 255),
                ],
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub shell_bg: Rgba,
    pub outline: Rgba,
    pub on_surface: Rgba,
    pub on_surface_variant: Rgba,
    pub primary: Rgba,
    pub primary_container: Rgba,
    pub on_primary_container: Rgba,
    pub tertiary: Rgba,
    pub success: Rgba,
    pub on_success_container: Rgba,
    pub error: Rgba,
    pub on_error_container: Rgba,
    pub swatch: [Rgba; 3],
}

pub fn parse_hex_rgb(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

pub fn format_hex_rgb([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

impl ThemePalette {
    /// Synthesize a harmonious translucent dark frosted-glass HUD palette anchored to a
    /// character's signature RGB accent color while keeping text and primary buttons legible.
    pub fn from_accent_rgb(r: u8, g: u8, b: u8) -> Self {
        let (h, s, _) = rgb_to_hsl(r, g, b);
        let accent_sat = s.clamp(0.58, 0.90);
        let glass_sat = (s * 0.34).clamp(0.10, 0.28);

        let shell_rgb = hsl_to_rgb(h, glass_sat, 0.095);
        let outline_rgb = hsl_to_rgb(h, (s * 0.30).clamp(0.14, 0.28), 0.66);

        let pri_cont_rgb = hsl_to_rgb(h, accent_sat, 0.56);
        let pri_rgb = hsl_to_rgb(h, (accent_sat + 0.06).min(0.96), 0.76);
        // Choose crisp white or deep ink based on perceptual luminance so button text stays sharp
        let luma = 0.299 * f32::from(pri_cont_rgb[0])
            + 0.587 * f32::from(pri_cont_rgb[1])
            + 0.114 * f32::from(pri_cont_rgb[2]);
        let on_pri_rgb = if luma < 152.0 {
            [250, 252, 255]
        } else {
            hsl_to_rgb(h, (accent_sat * 0.70).min(0.75), 0.09)
        };

        let tert_rgb = hsl_to_rgb((h + 38.0) % 360.0, 0.80, 0.78);

        ThemePalette {
            shell_bg: Rgba::new(shell_rgb[0], shell_rgb[1], shell_rgb[2], 215),
            outline: Rgba::new(outline_rgb[0], outline_rgb[1], outline_rgb[2], 220),
            on_surface: Rgba::new(244, 246, 250, 255),
            on_surface_variant: Rgba::new(192, 204, 222, 255),
            primary: Rgba::new(pri_rgb[0], pri_rgb[1], pri_rgb[2], 255),
            primary_container: Rgba::new(pri_cont_rgb[0], pri_cont_rgb[1], pri_cont_rgb[2], 255),
            on_primary_container: Rgba::new(on_pri_rgb[0], on_pri_rgb[1], on_pri_rgb[2], 255),
            tertiary: Rgba::new(tert_rgb[0], tert_rgb[1], tert_rgb[2], 255),
            success: Rgba::new(16, 185, 129, 255),
            on_success_container: Rgba::new(110, 231, 183, 255),
            error: Rgba::new(255, 180, 171, 255),
            on_error_container: Rgba::new(255, 218, 214, 255),
            swatch: [
                Rgba::new(shell_rgb[0], shell_rgb[1], shell_rgb[2], 255),
                Rgba::new(pri_cont_rgb[0], pri_cont_rgb[1], pri_cont_rgb[2], 255),
                Rgba::new(pri_rgb[0], pri_rgb[1], pri_rgb[2], 255),
            ],
        }
    }
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-5 {
        return (35.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - rf).abs() < 1e-5 {
        ((gf - bf) / d) + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-5 {
        ((bf - rf) / d) + 2.0
    } else {
        ((rf - gf) / d) + 4.0
    };
    h *= 60.0;
    (h % 360.0, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    [
        ((r1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((g1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((b1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parser_and_dynamic_character_palettes_work() {
        assert_eq!(parse_hex_rgb("#4D6BFE"), Some([0x4D, 0x6B, 0xFE]));
        assert_eq!(parse_hex_rgb("f472b6"), Some([0xF4, 0x72, 0xB6]));
        assert_eq!(parse_hex_rgb("#xyz"), None);

        assert_eq!(ThemeId::closest_for_rgb(0x4D, 0x6B, 0xFE), ThemeId::Frost);
        assert_eq!(ThemeId::closest_for_rgb(0x34, 0xD3, 0x99), ThemeId::Jade);
        assert_eq!(ThemeId::closest_for_rgb(0xF4, 0x72, 0xB6), ThemeId::Crimson);
        assert_eq!(ThemeId::closest_for_rgb(0xD9, 0x77, 0x57), ThemeId::Amber);

        let whale_pal = ThemePalette::from_accent_rgb(0x4D, 0x6B, 0xFE);
        let amber_pal = ThemePalette::from_accent_rgb(0xF5, 0x9E, 0x0B);
        let march_pal = ThemePalette::from_accent_rgb(0xF4, 0x72, 0xB6);
        assert!(whale_pal.primary_container.b > whale_pal.primary_container.r);
        assert!(march_pal.primary_container.r > march_pal.primary_container.g);
        // Deep royal blue CTA gets crisp white text; bright amber CTA gets deep dark ink
        assert!(whale_pal.on_primary_container.r > 235 && whale_pal.on_primary_container.b > 235);
        assert!(amber_pal.on_primary_container.r < 60 && amber_pal.on_primary_container.g < 60);
        assert_eq!(whale_pal.shell_bg.a, 215);
    }
}

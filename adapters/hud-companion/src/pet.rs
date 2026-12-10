//! Desktop pet pack discovery and frame/model metadata parsing.
//!
//! Supports three real 2D-game / anime character pack formats under `local/pets/<name>/`:
//! 1. Coopanion-compatible layered 2D anime puppets (`model.json` + `tex/*.png` + `feat/*.png`,
//!    optionally `figure.json` for localized display names — e.g. 大肥鱼 / Claude 娘 / 社区皮肤).
//! 2. WindowPet / Shimeji grid sprite sheets (`pet.json` / `*.json` + `sheet.png`).
//! 3. Multi-frame animated GIFs or loose / numbered per-state PNGs (`idle.gif`, `idle_0.png`, ...).

use crate::state::AgentStatus;
use crate::theme::{parse_hex_rgb, ThemeId};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const DEFAULT_IDLE_LINES: [&str; 8] = [
    "星铁、绝区零、终末地、鸣潮我都帮你看着呢，安心摸鱼～",
    "今晚又要清体力？交给后台跑，你先去喝口水吧！",
    "点我展开面板，能直接看 CPU、内存、显存和当前任务状态哦～",
    "Zzz… 后台安安静静，先坐着打个小盹…",
    "把我拖去屏幕哪里都行，但别拎太久，会头晕的！",
    "AI 开工时我会在这里实时播报进度，绝不挡你游戏点击～",
    "右键点我可以调磨砂透明度、切换配色或隐藏面板！",
    "护肝第一条：别熬夜，繁琐日常交给后台代理～",
];

pub const DAIGAN_POKE_LINES: [&str; 4] = [
    "哎呀别戳啦，我在认真替你的肝值班呢！",
    "收到！点我展开面板，随时查看硬件占用和任务状态～",
    "状态满格！今天想先清哪款二游的日常？",
    "把鼠标移到我另一边，我也会转过身看着你哦～",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PetActivity {
    Idle,
    Look,
    WalkLeft,
    WalkRight,
    Wave,
    Bow,
    Dance,
    Flap,
    Shiver,
    Headpat,
    Sleep,
    Thinking,
    Running,
    Waiting,
    Done,
    Error,
    Dragging,
    Greet,
}

impl PetActivity {
    pub fn from_status(status: AgentStatus) -> Self {
        match status {
            AgentStatus::Idle => PetActivity::Idle,
            AgentStatus::Thinking => PetActivity::Thinking,
            AgentStatus::Running => PetActivity::Running,
            AgentStatus::Waiting => PetActivity::Waiting,
            AgentStatus::Done => PetActivity::Done,
            AgentStatus::Error => PetActivity::Error,
        }
    }

    /// Whether an autonomous sprite-sheet animation should play cleanly once from frame `0`
    /// to `N-1` and hold on the final pose (instead of wrapping back to frame `0` mid-transition).
    pub fn is_one_shot(self) -> bool {
        matches!(
            self,
            PetActivity::Wave
                | PetActivity::Bow
                | PetActivity::Dance
                | PetActivity::Flap
                | PetActivity::Look
                | PetActivity::Thinking
                | PetActivity::Shiver
                | PetActivity::Sleep
                | PetActivity::Greet
        )
    }

    pub fn candidate_keys(self) -> &'static [&'static str] {
        match self {
            PetActivity::Dragging => &["drag", "fall", "flap", "jump", "stand", "idle"],
            PetActivity::Greet => &["greet", "wave", "flap", "jump", "stand", "idle"],
            PetActivity::Wave => &["wave", "greet", "stand", "idle"],
            PetActivity::Bow => &["bow", "headpat", "greet", "stand", "idle"],
            PetActivity::Dance => &["dance", "flap", "greet", "walkRight", "walk", "stand", "idle"],
            PetActivity::Flap => &["flap", "done", "jump", "greet", "stand", "idle"],
            PetActivity::Shiver => &["shiver", "look", "stand", "idle"],
            PetActivity::Headpat => &["headpat", "bow", "greet", "done", "stand", "idle"],
            PetActivity::WalkLeft => &["walkLeft", "walk", "run", "running", "stand", "idle"],
            PetActivity::WalkRight => &["walkRight", "run", "walk", "running", "stand", "idle"],
            PetActivity::Sleep => &["sleep", "sit", "stand", "idle"],
            PetActivity::Look => &["look", "stand", "idle"],
            PetActivity::Idle => &["stand", "idle", "sit", "greet"],
            PetActivity::Thinking => &["think", "thinking", "look", "sit", "stand", "idle"],
            PetActivity::Running => &["run", "running", "walkRight", "walk", "crawl", "stand", "idle"],
            PetActivity::Waiting => &["waiting", "sit", "sleep", "stand", "idle"],
            PetActivity::Done => &["done", "flap", "greet", "jump", "stand", "idle"],
            PetActivity::Error => &["error", "shiver", "fall", "drag", "stand", "idle"],
        }
    }
}

/// Coopanion-compatible layered 2D puppet coordinate conversion parameters.
#[derive(Debug, Clone, Deserialize)]
pub struct PuppetUnits {
    #[serde(rename = "S", default = "default_unit_s")]
    pub scale: f32,
    #[serde(rename = "X0", default = "default_unit_x0")]
    pub x0: f32,
    #[serde(rename = "FEET", default = "default_unit_feet")]
    pub feet: f32,
}

impl Default for PuppetUnits {
    fn default() -> Self {
        Self {
            scale: default_unit_s(),
            x0: default_unit_x0(),
            feet: default_unit_feet(),
        }
    }
}

fn default_unit_s() -> f32 {
    0.2
}
fn default_unit_x0() -> f32 {
    640.0
}
fn default_unit_feet() -> f32 {
    1280.0
}

#[derive(Debug, Clone, Deserialize)]
pub struct PuppetPart {
    pub id: String,
    pub tex: String,
    #[serde(default)]
    pub src: Option<String>,
    #[serde(default)]
    pub z: f32,
    #[serde(default)]
    pub parent: String,
    #[serde(rename = "box")]
    pub rect: [f32; 4],
    #[serde(default)]
    pub blend: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct PuppetEye {
    #[serde(default)]
    pub ball: Option<[f32; 4]>,
    #[serde(default)]
    pub iris: Option<[f32; 4]>,
    #[serde(default)]
    pub hl: Option<[f32; 4]>,
    #[serde(default)]
    pub lash: Option<[f32; 4]>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct PuppetFeat {
    #[serde(default)]
    pub eyes: BTreeMap<String, PuppetEye>,
    #[serde(default)]
    pub sprites: BTreeMap<String, [f32; 4]>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PuppetModel {
    #[serde(default)]
    pub units: PuppetUnits,
    #[serde(default)]
    pub pivots: BTreeMap<String, [f32; 2]>,
    #[serde(default)]
    pub parts: Vec<PuppetPart>,
    #[serde(default)]
    pub feat: PuppetFeat,
    #[serde(default = "default_puppet_view")]
    pub view: [f32; 4],
    /// Optional vertical slide distance (in 256x256 model units) for an animated
    /// forehead eyemask that slides over the eyes during Sleep / Waiting states.
    #[serde(default)]
    pub mask_slide_max: f32,
    /// Optional 3/4 side-profile walk-cycle frames (relative paths, e.g. `tex/walk_01.png`).
    #[serde(default)]
    pub walk_frames: Vec<String>,
    /// Model-space `[x, y, w, h]` rectangle used when rendering `walk_frames`.
    #[serde(default)]
    pub walk_rect: Option<[f32; 4]>,
}

fn default_puppet_view() -> [f32; 4] {
    [-12.0, -8.0, 268.0, 272.0]
}

/// Resolve a relative asset path strictly contained inside `dir`, rejecting absolute paths,
/// Windows drive prefixes, UNC network shares, and `..` traversal segments.
pub fn resolve_contained_rel_path(dir: &Path, raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.contains(':')
    {
        return None;
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute() {
        return None;
    }
    let mut joined = dir.to_path_buf();
    let mut has_normal = false;
    for comp in rel.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if s.contains('/') || s.contains('\\') || s.contains('\0') {
                    return None;
                }
                joined.push(seg);
                has_normal = true;
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if !has_normal {
        return None;
    }
    if joined.exists() {
        let canon_dir = fs::canonicalize(dir).ok()?;
        let canon_target = fs::canonicalize(&joined).ok()?;
        if !canon_target.starts_with(&canon_dir) {
            return None;
        }
    }
    Some(joined)
}

impl PuppetModel {
    /// Convert a `[x0, y0, x1, y1]` source-art bounding box from `feat` into `[x, y, w, h]`
    /// inside the `256x256` model coordinate system used by `parts[].box` and `pivots`.
    pub fn feat_box(&self, src: [f32; 4]) -> [f32; 4] {
        let s = self.units.scale;
        let x = 128.0 + (src[0] - self.units.x0) * s;
        let y = 256.0 - (self.units.feet - src[1]) * s;
        let w = (src[2] - src[0]).max(0.0) * s;
        let h = (src[3] - src[1]).max(0.0) * s;
        [x, y, w, h]
    }

    pub fn pivot(&self, name: &str, fallback: [f32; 2]) -> [f32; 2] {
        self.pivots.get(name).copied().unwrap_or(fallback)
    }

    pub fn part_image_path(&self, dir: &Path, part: &PuppetPart) -> Option<PathBuf> {
        if let Some(src) = part.src.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(direct) = resolve_contained_rel_path(dir, src) {
                if direct.is_file() {
                    return Some(direct);
                }
            }
        }
        resolve_contained_rel_path(dir, &format!("tex/{}.png", part.tex))
    }

    pub fn feat_image_path(dir: &Path, key: &str) -> Option<PathBuf> {
        resolve_contained_rel_path(dir, &format!("feat/{key}.png"))
    }

    pub fn walk_frame_path(dir: &Path, rel: &str) -> Option<PathBuf> {
        resolve_contained_rel_path(dir, rel)
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
struct FigureAxisOption {
    #[serde(default)]
    accent: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct FigureAxis {
    #[serde(default)]
    id: String,
    #[serde(default)]
    options: Vec<FigureAxisOption>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct FigureMetadata {
    #[serde(default)]
    name: Option<FigureLocalizedName>,
    #[serde(default)]
    accent: Option<String>,
    #[serde(default)]
    theme: Option<String>,
    #[serde(default)]
    idle_lines: Vec<String>,
    #[serde(default)]
    axes: Vec<FigureAxis>,
}

impl FigureMetadata {
    fn first_accent_rgb(&self) -> Option<[u8; 3]> {
        if let Some(rgb) = self.accent.as_deref().and_then(parse_hex_rgb) {
            return Some(rgb);
        }
        for axis in &self.axes {
            if axis.id.eq_ignore_ascii_case("scheme") || axis.id.eq_ignore_ascii_case("color") {
                for opt in &axis.options {
                    if let Some(rgb) = opt.accent.as_deref().and_then(parse_hex_rgb) {
                        return Some(rgb);
                    }
                }
            }
        }
        for axis in &self.axes {
            for opt in &axis.options {
                if let Some(rgb) = opt.accent.as_deref().and_then(parse_hex_rgb) {
                    return Some(rgb);
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum FigureLocalizedName {
    Plain(String),
    Map(BTreeMap<String, String>),
}

impl FigureLocalizedName {
    fn pick_zh(&self) -> Option<&str> {
        match self {
            FigureLocalizedName::Plain(s) => {
                let t = s.trim();
                if t.is_empty() { None } else { Some(t) }
            }
            FigureLocalizedName::Map(map) => map
                .get("zh")
                .or_else(|| map.get("zh-CN"))
                .or_else(|| map.get("zh-Hant"))
                .or_else(|| map.get("en"))
                .or_else(|| map.values().next())
                .map(String::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct SpriteStateSpec {
    /// 1-indexed sprite sheet row (compatible with SeakMengs/WindowPet).
    #[serde(alias = "spriteLine", alias = "sprite_line")]
    pub sprite_line: Option<u32>,
    /// Optional 0-indexed row for custom SaveMyLiver manifests.
    pub row: Option<u32>,
    /// Number of horizontal frames on this row.
    #[serde(alias = "frameMax", alias = "frame_max", alias = "frames")]
    pub frame_max: Option<u32>,
    /// Optional 1-indexed flat cell start (WindowPet compatibility).
    pub start: Option<u32>,
    /// Optional 1-indexed flat cell end (WindowPet compatibility).
    pub end: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct PetManifest {
    pub name: Option<String>,
    #[serde(alias = "imageSrc", alias = "image_src", alias = "sheet")]
    pub image_src: Option<String>,
    #[serde(alias = "frameSize", alias = "frame_size")]
    pub frame_size: Option<u32>,
    #[serde(alias = "frameWidth", alias = "frame_width")]
    pub frame_width: Option<u32>,
    #[serde(alias = "frameHeight", alias = "frame_height")]
    pub frame_height: Option<u32>,
    #[serde(alias = "highestFrameMax", alias = "highest_frame_max")]
    pub highest_frame_max: Option<u32>,
    #[serde(alias = "totalSpriteLine", alias = "total_sprite_line")]
    pub total_sprite_line: Option<u32>,
    #[serde(default)]
    pub pixel_art: bool,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default, alias = "accentColor", alias = "accent_color")]
    pub accent: Option<String>,
    #[serde(default)]
    pub states: BTreeMap<String, SpriteStateSpec>,
    #[serde(default)]
    pub idle_lines: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PetPack {
    pub display_name: String,
    pub dir: PathBuf,
    pub puppet: Option<PuppetModel>,
    pub manifest: Option<PetManifest>,
    pub sheet_path: Option<PathBuf>,
    pub idle_lines: Vec<String>,
    pub accent_rgb: Option<[u8; 3]>,
    pub recommended_theme: Option<ThemeId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteFrame {
    pub image_path: PathBuf,
    /// Optional `(src_x, src_y, src_w, src_h)` in pixels when slicing a sprite sheet.
    pub src_rect: Option<(u32, u32, u32, u32)>,
    pub is_gif: bool,
    pub pixel_art: bool,
    pub frame_count: u32,
}

pub fn dir_has_pet_assets(dir: &Path) -> bool {
    if dir.join("model.json").is_file() && dir.join("tex").is_dir() {
        return true;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.filter_map(Result::ok).any(|e| {
        let p = e.path();
        if !p.is_file() {
            return false;
        }
        matches!(
            p.extension()
                .and_then(|ext| ext.to_str())
                .map(|s| s.to_ascii_lowercase())
                .as_deref(),
            Some("png" | "gif" | "webp" | "bmp")
        )
    })
}

pub fn load_pet_pack(dir: &Path, folder_fallback: &str) -> Option<PetPack> {
    if !dir.is_dir() || !dir_has_pet_assets(dir) {
        return None;
    }

    // 1. Check for Coopanion-style layered 2D anime puppet (model.json + tex/)
    let model_json = dir.join("model.json");
    if model_json.is_file() && dir.join("tex").is_dir() {
        if let Ok(raw) = fs::read_to_string(&model_json) {
            if let Ok(mut puppet) = serde_json::from_str::<PuppetModel>(&raw) {
                if !puppet.parts.is_empty() {
                    puppet.parts.sort_by(|a, b| {
                        a.z.partial_cmp(&b.z).unwrap_or(std::cmp::Ordering::Equal)
                    });
                    let fig = fs::read_to_string(dir.join("figure.json"))
                        .ok()
                        .and_then(|s| serde_json::from_str::<FigureMetadata>(&s).ok());
                    let display_name = fig
                        .as_ref()
                        .and_then(|f| f.name.as_ref().and_then(|n| n.pick_zh().map(str::to_string)))
                        .unwrap_or_else(|| folder_fallback.to_string());
                    let accent_rgb = fig.as_ref().and_then(FigureMetadata::first_accent_rgb);
                    let recommended_theme = fig
                        .as_ref()
                        .and_then(|f| f.theme.as_deref())
                        .and_then(|t| ThemeId::parse(t).ok())
                        .or_else(|| accent_rgb.map(|[r, g, b]| ThemeId::closest_for_rgb(r, g, b)));
                    let idle_lines = fig
                        .as_ref()
                        .map(|f| {
                            f.idle_lines
                                .iter()
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    return Some(PetPack {
                        display_name,
                        dir: dir.to_path_buf(),
                        puppet: Some(puppet),
                        manifest: None,
                        sheet_path: None,
                        idle_lines,
                        accent_rgb,
                        recommended_theme,
                    });
                }
            }
        }
    }

    // 2. WindowPet sprite sheet or loose PNG/GIF folder
    let manifest_path = find_manifest_json(dir);
    let manifest = manifest_path
        .as_deref()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<PetManifest>(&raw).ok());

    let sheet_path = manifest
        .as_ref()
        .and_then(|m| resolve_sheet_path(dir, m, manifest_path.as_deref()));

    let display_name = manifest
        .as_ref()
        .and_then(|m| m.name.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(folder_fallback)
        .to_string();

    let idle_lines = manifest
        .as_ref()
        .map(|m| {
            m.idle_lines
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let accent_rgb = manifest
        .as_ref()
        .and_then(|m| m.accent.as_deref())
        .and_then(parse_hex_rgb);
    let recommended_theme = manifest
        .as_ref()
        .and_then(|m| m.theme.as_deref())
        .and_then(|t| ThemeId::parse(t).ok())
        .or_else(|| accent_rgb.map(|[r, g, b]| ThemeId::closest_for_rgb(r, g, b)));

    Some(PetPack {
        display_name,
        dir: dir.to_path_buf(),
        puppet: None,
        manifest,
        sheet_path,
        idle_lines,
        accent_rgb,
        recommended_theme,
    })
}

impl PetPack {
    pub fn is_puppet(&self) -> bool {
        self.puppet.is_some()
    }

    pub fn idle_line_for(&self, index: usize) -> &str {
        if !self.idle_lines.is_empty() {
            &self.idle_lines[index % self.idle_lines.len()]
        } else {
            DEFAULT_IDLE_LINES[index % DEFAULT_IDLE_LINES.len()]
        }
    }

    /// Return the exact horizontal frame count of `activity` for sprite-sheet / numbered
    /// sequence packs so the scheduler can play one-shot actions cleanly exactly once.
    pub fn frame_count_for(&self, activity: PetActivity) -> u32 {
        if let Some(manifest) = self.manifest.as_ref() {
            if !manifest.states.is_empty() {
                if let Some(sp) = find_state_spec(&manifest.states, activity) {
                    if let (Some(start), Some(end)) = (sp.start, sp.end) {
                        let s0 = start.saturating_sub(1);
                        let e0 = end.saturating_sub(1).max(s0);
                        return e0.saturating_sub(s0).saturating_add(1).max(1);
                    }
                    return sp.frame_max.unwrap_or(1).max(1);
                }
            }
        }
        for key in activity.candidate_keys() {
            let seq = find_numbered_sequence(&self.dir, key);
            if !seq.is_empty() {
                return seq.len() as u32;
            }
        }
        1
    }

    /// Resolve which image file (and optional sprite-sheet slice rect) should be drawn for
    /// `activity` at animation tick `tick`.
    #[cfg(test)]
    pub fn resolve_frame(
        &self,
        activity: PetActivity,
        tick: u64,
        sheet_dims: Option<(u32, u32)>,
    ) -> Option<SpriteFrame> {
        self.resolve_frame_with_clamp(activity, tick, sheet_dims, false)
    }

    pub fn resolve_frame_with_clamp(
        &self,
        activity: PetActivity,
        tick: u64,
        sheet_dims: Option<(u32, u32)>,
        clamp_last: bool,
    ) -> Option<SpriteFrame> {
        if let (Some(manifest), Some(sheet_path)) = (self.manifest.as_ref(), self.sheet_path.as_ref()) {
            if !manifest.states.is_empty() {
                let spec = find_state_spec(&manifest.states, activity);
                let (src_rect, frame_count) = match (spec, sheet_dims) {
                    (Some(sp), Some((img_w, img_h))) if img_w > 0 && img_h > 0 => {
                        let (rect, count) =
                            compute_sheet_rect(manifest, sp, tick, img_w, img_h, clamp_last);
                        (Some(rect), count)
                    }
                    (Some(sp), None) => {
                        if let Some((fw, fh)) = explicit_frame_dims(manifest) {
                            let row = sp
                                .row
                                .unwrap_or_else(|| sp.sprite_line.unwrap_or(1).saturating_sub(1));
                            let count = sp.frame_max.unwrap_or(1).max(1);
                            let col = frame_index(tick, count, clamp_last);
                            if let (Some(sx), Some(sy)) = (col.checked_mul(fw), row.checked_mul(fh))
                            {
                                (Some((sx, sy, fw, fh)), count)
                            } else {
                                (None, 1)
                            }
                        } else {
                            (None, 1)
                        }
                    }
                    _ => (None, 1),
                };
                return Some(SpriteFrame {
                    image_path: sheet_path.clone(),
                    src_rect,
                    is_gif: is_gif_path(sheet_path),
                    pixel_art: manifest.pixel_art,
                    frame_count,
                });
            }
        }

        // Loose per-state PNG / numbered sequence / GIF fallback
        for key in activity.candidate_keys() {
            let seq = find_numbered_sequence(&self.dir, key);
            if !seq.is_empty() {
                let count = seq.len() as u32;
                let idx = frame_index(tick, count, clamp_last) as usize;
                let chosen = seq[idx].clone();
                return Some(SpriteFrame {
                    is_gif: is_gif_path(&chosen),
                    image_path: chosen,
                    src_rect: None,
                    pixel_art: self.manifest.as_ref().map(|m| m.pixel_art).unwrap_or(false),
                    frame_count: count,
                });
            }
            for ext in ["gif", "png"] {
                let candidate = self.dir.join(format!("{key}.{ext}"));
                if candidate.is_file() {
                    return Some(SpriteFrame {
                        is_gif: ext == "gif",
                        image_path: candidate,
                        src_rect: None,
                        pixel_art: self.manifest.as_ref().map(|m| m.pixel_art).unwrap_or(false),
                        frame_count: 1,
                    });
                }
            }
        }

        for fallback in ["default.gif", "default.png", "sheet.png"] {
            let candidate = self.dir.join(fallback);
            if candidate.is_file() {
                return Some(SpriteFrame {
                    is_gif: is_gif_path(&candidate),
                    image_path: candidate,
                    src_rect: None,
                    pixel_art: self.manifest.as_ref().map(|m| m.pixel_art).unwrap_or(false),
                    frame_count: 1,
                });
            }
        }

        let mut assets: Vec<PathBuf> = fs::read_dir(&self.dir)
            .ok()?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && matches!(
                        p.extension()
                            .and_then(|e| e.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .as_deref(),
                        Some("gif" | "png")
                    )
            })
            .collect();
        assets.sort();
        let chosen = assets.into_iter().next()?;
        Some(SpriteFrame {
            is_gif: is_gif_path(&chosen),
            image_path: chosen,
            src_rect: None,
            pixel_art: self.manifest.as_ref().map(|m| m.pixel_art).unwrap_or(false),
            frame_count: 1,
        })
    }
}

fn find_manifest_json(dir: &Path) -> Option<PathBuf> {
    let preferred = dir.join("pet.json");
    if preferred.is_file() {
        return Some(preferred);
    }
    let mut jsons: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("json"))
                    .unwrap_or(false)
        })
        .collect();
    jsons.sort();
    jsons.into_iter().next()
}

fn resolve_sheet_path(
    dir: &Path,
    manifest: &PetManifest,
    manifest_path: Option<&Path>,
) -> Option<PathBuf> {
    let standard_sheet = dir.join("sheet.png");
    if standard_sheet.is_file() {
        return Some(standard_sheet);
    }
    if let Some(src) = manifest.image_src.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(direct) = resolve_contained_rel_path(dir, src) {
            if direct.is_file() {
                return Some(direct);
            }
        }
        if let Some(fname) = Path::new(src).file_name().and_then(|n| n.to_str()) {
            if let Some(by_name) = resolve_contained_rel_path(dir, fname) {
                if by_name.is_file() {
                    return Some(by_name);
                }
            }
        }
    }
    if let Some(stem) = manifest_path.and_then(Path::file_stem) {
        let sibling = dir.join(format!("{}.png", stem.to_string_lossy()));
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    let mut pngs: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("png"))
                    .unwrap_or(false)
        })
        .collect();
    pngs.sort();
    pngs.into_iter().next()
}

fn find_state_spec<'a>(
    states: &'a BTreeMap<String, SpriteStateSpec>,
    activity: PetActivity,
) -> Option<&'a SpriteStateSpec> {
    for key in activity.candidate_keys() {
        if let Some(found) = states.get(*key) {
            return Some(found);
        }
        if let Some((_, found)) = states.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            return Some(found);
        }
    }
    states.values().next()
}

fn explicit_frame_dims(manifest: &PetManifest) -> Option<(u32, u32)> {
    match (manifest.frame_width, manifest.frame_height, manifest.frame_size) {
        (Some(w), Some(h), _) if w > 0 && h > 0 => Some((w, h)),
        (_, _, Some(s)) if s > 0 => Some((s, s)),
        _ => None,
    }
}

#[inline]
fn frame_index(tick: u64, count: u32, clamp_last: bool) -> u32 {
    let n = count.max(1);
    if clamp_last {
        (tick as u32).min(n - 1)
    } else {
        (tick as u32) % n
    }
}

fn compute_sheet_rect(
    manifest: &PetManifest,
    spec: &SpriteStateSpec,
    tick: u64,
    img_w: u32,
    img_h: u32,
    clamp_last: bool,
) -> ((u32, u32, u32, u32), u32) {
    let (fw, fh) = if let Some((w, h)) = explicit_frame_dims(manifest) {
        (w.min(img_w).max(1), h.min(img_h).max(1))
    } else {
        let max_cols = manifest
            .highest_frame_max
            .or_else(|| manifest.states.values().filter_map(|s| s.frame_max).max())
            .unwrap_or(1)
            .max(1);
        let max_rows = manifest
            .total_sprite_line
            .or_else(|| {
                manifest
                    .states
                    .values()
                    .filter_map(|s| s.sprite_line.or_else(|| s.row.map(|r| r.saturating_add(1))))
                    .max()
            })
            .unwrap_or(1)
            .max(1);
        ((img_w / max_cols).max(1), (img_h / max_rows).max(1))
    };

    let cols_in_sheet = (img_w / fw).max(1);
    let rows_in_sheet = (img_h / fh).max(1);

    if let (Some(start), Some(end)) = (spec.start, spec.end) {
        let s0 = start.saturating_sub(1);
        let e0 = end.saturating_sub(1).max(s0);
        let count = e0.saturating_sub(s0).saturating_add(1).max(1);
        let flat = s0.saturating_add(frame_index(tick, count, clamp_last));
        let col = flat % cols_in_sheet;
        let row = (flat / cols_in_sheet).min(rows_in_sheet - 1);
        return ((col.saturating_mul(fw), row.saturating_mul(fh), fw, fh), count);
    }

    let row = spec
        .row
        .unwrap_or_else(|| spec.sprite_line.unwrap_or(1).saturating_sub(1))
        .min(rows_in_sheet - 1);
    let count = spec.frame_max.unwrap_or(1).max(1).min(cols_in_sheet);
    let col = frame_index(tick, count, clamp_last);
    ((col.saturating_mul(fw), row.saturating_mul(fh), fw, fh), count)
}

fn find_numbered_sequence(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let lower_prefix = prefix.to_ascii_lowercase();
    let mut numbered: Vec<(u32, PathBuf)> = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let is_png = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("png"))
            .unwrap_or(false);
        if !is_png {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower_stem = stem.to_ascii_lowercase();
        let suffix = lower_stem
            .strip_prefix(&format!("{lower_prefix}_"))
            .or_else(|| lower_stem.strip_prefix(&format!("{lower_prefix}-")))
            .or_else(|| {
                lower_stem
                    .strip_prefix(&lower_prefix)
                    .filter(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
            });
        if let Some(num_str) = suffix {
            if let Ok(idx) = num_str.parse::<u32>() {
                numbered.push((idx, p));
            }
        }
    }
    numbered.sort_by_key(|(idx, _)| *idx);
    numbered.into_iter().map(|(_, p)| p).collect()
}

fn is_gif_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("gif"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn coopanion_layered_puppet_parses_and_projects_feat_boxes() {
        let dir = env::temp_dir().join(format!("savemyliver_puppet_test_{}", std::process::id()));
        let _ = fs::create_dir_all(dir.join("tex"));
        let _ = fs::create_dir_all(dir.join("feat"));
        fs::write(dir.join("tex").join("face.png"), b"\x89PNG").unwrap();
        fs::write(
            dir.join("figure.json"),
            r#"{"name": {"zh": "大肥鱼", "en": "Whale"}}"#,
        )
        .unwrap();
        fs::write(
            dir.join("model.json"),
            r#"{
                "units": { "S": 0.19, "X0": 650, "FEET": 1363 },
                "pivots": { "body": [128.0, 256.0], "neck": [129.9, 154.73] },
                "parts": [
                    { "id": "bangs", "tex": "bangs", "z": 13, "parent": "bangsSway", "box": [80.0, 51.0, 112.0, 99.0] },
                    { "id": "face", "tex": "face", "z": 8, "parent": "headMid", "box": [100.26, 73.98, 75.62, 82.08] }
                ],
                "feat": {
                    "eyes": {
                        "eyeL": { "ball": [585, 630, 710, 748], "iris": [611, 629, 707, 748], "lash": [549, 609, 714, 715] }
                    },
                    "sprites": {
                        "neutral_mouth": [758, 764, 773, 775]
                    }
                },
                "view": [-12, -8, 268, 272]
            }"#,
        )
        .unwrap();

        let pack = load_pet_pack(&dir, "DaFeiYu").expect("load puppet pack");
        assert_eq!(pack.display_name, "大肥鱼");
        assert!(pack.is_puppet());
        let puppet = pack.puppet.as_ref().unwrap();
        // Parts are sorted by z ascending
        assert_eq!(puppet.parts[0].id, "face");
        assert_eq!(puppet.parts[1].id, "bangs");
        // Verify exact coordinate projection from source pixels to 256x256 model space
        let mouth_box = puppet.feat_box(puppet.feat.sprites["neutral_mouth"]);
        assert!((mouth_box[0] - 148.52).abs() < 0.05);
        assert!((mouth_box[1] - 142.19).abs() < 0.05);
        assert!((mouth_box[2] - 2.85).abs() < 0.05);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn windowpet_manifest_slices_frames_and_maps_states() {
        let dir = env::temp_dir().join(format!("savemyliver_pet_sheet_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        fs::write(dir.join("sheet.png"), b"\x89PNG").expect("write dummy sheet");
        let manifest_json = r#"{
            "name": "Nahida",
            "imageSrc": "media/Nahida.png",
            "frameSize": 128,
            "states": {
                "stand": { "spriteLine": 1, "frameMax": 32 },
                "walk": { "spriteLine": 2, "frameMax": 34 },
                "sit": { "spriteLine": 3, "frameMax": 41 },
                "greet": { "spriteLine": 4, "frameMax": 57 },
                "drag": { "spriteLine": 9, "frameMax": 1 }
            }
        }"#;
        fs::write(dir.join("pet.json"), manifest_json).expect("write manifest");

        let pack = load_pet_pack(&dir, "Nahida").expect("load pack");
        assert_eq!(pack.display_name, "Nahida");
        assert!(!pack.is_puppet());

        let f0 = pack
            .resolve_frame(PetActivity::Running, 0, Some((7296, 1152)))
            .expect("frame 0");
        assert_eq!(f0.src_rect, Some((0, 128, 128, 128)));
        assert_eq!(f0.frame_count, 34);

        let f35 = pack
            .resolve_frame(PetActivity::Running, 35, Some((7296, 1152)))
            .expect("frame 35");
        assert_eq!(f35.src_rect, Some((128, 128, 128, 128)));

        let fd = pack
            .resolve_frame(PetActivity::Dragging, 5, Some((7296, 1152)))
            .expect("drag frame");
        assert_eq!(fd.src_rect, Some((0, 1024, 128, 128)));

        let fdone = pack
            .resolve_frame(PetActivity::Done, 2, Some((7296, 1152)))
            .expect("done frame");
        assert_eq!(fdone.src_rect, Some((256, 384, 128, 128)));

        // Exact frame count query + one-shot clamping stops cleanly on the final frame
        assert_eq!(pack.frame_count_for(PetActivity::Running), 34);
        assert_eq!(pack.frame_count_for(PetActivity::Wave), 57);
        let f_clamped = pack
            .resolve_frame_with_clamp(PetActivity::Running, 99, Some((7296, 1152)), true)
            .expect("clamped last frame");
        assert_eq!(f_clamped.src_rect, Some((33 * 128, 128, 128, 128)));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn numbered_sequence_and_gif_fallback_work() {
        let dir = env::temp_dir().join(format!("savemyliver_pet_seq_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        fs::write(dir.join("idle_0.png"), b"\x89PNG").unwrap();
        fs::write(dir.join("idle_1.png"), b"\x89PNG").unwrap();
        fs::write(dir.join("running.gif"), b"GIF89a").unwrap();

        let pack = load_pet_pack(&dir, "TestPet").expect("load seq pack");
        let f0 = pack.resolve_frame(PetActivity::Idle, 0, None).unwrap();
        let f1 = pack.resolve_frame(PetActivity::Idle, 1, None).unwrap();
        assert!(f0.image_path.ends_with("idle_0.png"));
        assert!(f1.image_path.ends_with("idle_1.png"));
        assert_eq!(f0.frame_count, 2);

        let fr = pack.resolve_frame(PetActivity::Running, 0, None).unwrap();
        assert!(fr.image_path.ends_with("running.gif"));
        assert!(fr.is_gif);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn eyemask_walk_cycle_and_figure_idle_lines_parse() {
        let dir = env::temp_dir().join(format!("savemyliver_pet_hgj_test_{}", std::process::id()));
        let _ = fs::create_dir_all(dir.join("tex"));
        fs::write(dir.join("tex/head_base.png"), b"\x89PNG").unwrap();
        fs::write(dir.join("tex/eyemask_blank.png"), b"\x89PNG").unwrap();
        fs::write(dir.join("tex/walk_01.png"), b"\x89PNG").unwrap();
        fs::write(
            dir.join("figure.json"),
            r##"{
                "name": { "zh": "护肝酱", "en": "HuGanJiang" },
                "accent": "#2EE6D6",
                "idle_lines": ["日常交给 AUTO，你去喝口水吧～"]
            }"##,
        )
        .unwrap();
        fs::write(
            dir.join("model.json"),
            r#"{
                "units": { "S": 0.228354, "X0": 432.0, "FEET": 1115.0 },
                "mask_slide_max": 36.99,
                "walk_frames": ["tex/walk_01.png"],
                "walk_rect": [58.0, 14.0, 140.0, 242.0],
                "pivots": { "body": [128.0, 256.0], "neck": [128.0, 114.4], "head": [128.0, 82.0] },
                "parts": [
                    { "id": "eyemask", "tex": "eyemask_blank", "z": 11.0, "parent": "eyemask", "box": [84.0, 42.0, 86.0, 37.0] },
                    { "id": "head", "tex": "head_base", "z": 8.0, "parent": "headMid", "box": [76.0, 31.0, 104.0, 93.0] }
                ],
                "feat": {
                    "sprites": { "eyemask_cat": [316.0, 203.0, 551.0, 280.0] }
                }
            }"#,
        )
        .unwrap();

        let pack = load_pet_pack(&dir, "HuGanJiang").expect("load huganjian pack");
        assert_eq!(pack.display_name, "护肝酱");
        assert_eq!(pack.accent_rgb, Some([0x2E, 0xE6, 0xD6]));
        assert_eq!(pack.idle_line_for(0), "日常交给 AUTO，你去喝口水吧～");
        let puppet = pack.puppet.as_ref().unwrap();
        assert!((puppet.mask_slide_max - 36.99).abs() < 0.01);
        assert_eq!(puppet.walk_frames, vec!["tex/walk_01.png"]);
        assert_eq!(puppet.walk_rect, Some([58.0, 14.0, 140.0, 242.0]));
        assert_eq!(puppet.parts[0].id, "head");
        assert_eq!(puppet.parts[1].id, "eyemask");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extreme_sprite_sheet_rows_and_ranges_never_overflow() {
        let dir = env::temp_dir().join(format!(
            "savemyliver_pet_overflow_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        fs::write(dir.join("sheet.png"), b"\x89PNG").unwrap();
        fs::write(
            dir.join("pet.json"),
            r#"{
                "name": "OverflowTest",
                "imageSrc": "sheet.png",
                "states": {
                    "stand": { "row": 4294967295, "frameMax": 4 },
                    "run": { "start": 1, "end": 4294967295 }
                }
            }"#,
        )
        .unwrap();

        let pack = load_pet_pack(&dir, "OverflowTest").expect("load overflow pack");
        let f_known = pack
            .resolve_frame(PetActivity::Idle, 2, Some((512, 512)))
            .expect("known dims must not panic");
        assert!(f_known.src_rect.is_some());
        let f_range = pack
            .resolve_frame(PetActivity::Running, 10, Some((512, 512)))
            .expect("extreme start/end range must not panic");
        assert!(f_range.src_rect.is_some());
        assert_eq!(pack.frame_count_for(PetActivity::Running), u32::MAX);

        // When image dimensions are unknown and explicit frameSize * row overflows u32,
        // return src_rect = None cleanly instead of panicking or wrapping.
        fs::write(
            dir.join("pet.json"),
            r#"{
                "name": "OverflowTest",
                "imageSrc": "sheet.png",
                "frameSize": 128,
                "states": {
                    "stand": { "row": 4294967295, "frameMax": 4 }
                }
            }"#,
        )
        .unwrap();
        let pack_explicit = load_pet_pack(&dir, "OverflowTest").expect("reload pack");
        let f_unknown = pack_explicit
            .resolve_frame(PetActivity::Idle, 0, None)
            .expect("unknown dims must not panic");
        assert_eq!(f_unknown.src_rect, None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pet_asset_paths_reject_traversal_absolute_and_unc() {
        let dir = env::temp_dir().join(format!("savemyliver_pet_path_test_{}", std::process::id()));
        let _ = fs::create_dir_all(dir.join("tex"));
        assert!(resolve_contained_rel_path(&dir, "tex/head.png").is_some());
        assert!(resolve_contained_rel_path(&dir, "../outside.png").is_none());
        assert!(resolve_contained_rel_path(&dir, "tex/../../outside.png").is_none());
        assert!(resolve_contained_rel_path(&dir, r"C:\Windows\win.ini").is_none());
        assert!(resolve_contained_rel_path(&dir, r"\\server\share\evil.png").is_none());
        assert!(resolve_contained_rel_path(&dir, "/etc/passwd").is_none());
        assert!(PuppetModel::feat_image_path(&dir, "../escape").is_none());
        assert!(PuppetModel::walk_frame_path(&dir, r"..\escape.png").is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}

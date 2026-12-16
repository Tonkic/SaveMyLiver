use crate::pet::{load_pet_pack, PetPack, DAIGAN_POKE_LINES, DEFAULT_IDLE_LINES};
use crate::telemetry::{
    default_monitor_targets, MonitorTarget, ServiceMetric, SystemMetrics, TelemetrySampler,
};
use crate::theme::{format_hex_rgb, ThemeId, ThemePalette};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const ERROR_ELEVATION_REQUIRED: i32 = 740;
#[cfg(windows)]
const SW_HIDE: i32 = 0;
#[cfg(windows)]
const SW_SHOWNORMAL: i32 = 1;

#[cfg(windows)]
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: *mut core::ffi::c_void,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> isize;
}

pub const DEFAULT_PORT: u16 = 23150;
pub const DEFAULT_OPACITY: u8 = 185; // ~72% airy translucent frosted glass default
pub const MIN_OPACITY: u8 = 76; // ~30% crystal-clear see-through minimum
pub const MAX_CARDS: usize = 16;
pub const MAX_LOGS: usize = 24;

pub type SharedState = Arc<Mutex<HudState>>;
pub type UiNotifier = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HudView {
    #[default]
    Monitor,
    Settings,
    Channels,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogTone {
    Primary,
    Success,
    Error,
    Neutral,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActionLogEntry {
    pub timestamp: String,
    pub tag: String,
    pub message: String,
    pub tone: LogTone,
}

#[derive(Debug, Clone, Serialize)]
pub struct PetOption {
    pub id: String,
    pub label: String,
    pub accent_hex: Option<String>,
    #[serde(skip)]
    pub pack: Option<PetPack>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopRight,
    BottomRight,
    TopLeft,
    BottomLeft,
}

impl Corner {
    pub fn as_str(self) -> &'static str {
        match self {
            Corner::TopRight => "top_right",
            Corner::BottomRight => "bottom_right",
            Corner::TopLeft => "top_left",
            Corner::BottomLeft => "bottom_left",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Corner::TopRight => "右上角",
            Corner::BottomRight => "右下角",
            Corner::TopLeft => "左上角",
            Corner::BottomLeft => "左下角",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "top_right" | "top-right" | "tr" => Ok(Corner::TopRight),
            "bottom_right" | "bottom-right" | "br" => Ok(Corner::BottomRight),
            "top_left" | "top-left" | "tl" => Ok(Corner::TopLeft),
            "bottom_left" | "bottom-left" | "bl" => Ok(Corner::BottomLeft),
            other => Err(format!(
                "invalid corner '{other}'; expected one of: top_right, bottom_right, top_left, bottom_left"
            )),
        }
    }

    pub fn next(self) -> Self {
        match self {
            Corner::TopRight => Corner::BottomRight,
            Corner::BottomRight => Corner::BottomLeft,
            Corner::BottomLeft => Corner::TopLeft,
            Corner::TopLeft => Corner::TopRight,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Idle,
    Thinking,
    Running,
    Waiting,
    Done,
    Error,
}

impl AgentStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentStatus::Idle => "idle",
            AgentStatus::Thinking => "thinking",
            AgentStatus::Running => "running",
            AgentStatus::Waiting => "waiting",
            AgentStatus::Done => "done",
            AgentStatus::Error => "error",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            AgentStatus::Idle => "空闲",
            AgentStatus::Thinking => "思考中",
            AgentStatus::Running => "运行中",
            AgentStatus::Waiting => "等待中",
            AgentStatus::Done => "已完成",
            AgentStatus::Error => "失败",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "idle" => Ok(AgentStatus::Idle),
            "thinking" | "plan" | "planning" => Ok(AgentStatus::Thinking),
            "running" | "working" | "active" => Ok(AgentStatus::Running),
            "waiting" | "paused" | "pending" => Ok(AgentStatus::Waiting),
            "done" | "success" | "completed" => Ok(AgentStatus::Done),
            "error" | "failed" | "blocked" => Ok(AgentStatus::Error),
            other => Err(format!(
                "invalid status '{other}'; expected one of: idle, thinking, running, waiting, done, error"
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentCard {
    pub agent: String,
    pub title: String,
    pub thought: String,
    pub next_action: String,
    pub status: AgentStatus,
    pub progress: Option<u8>,
    pub started_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LaunchPreset {
    #[serde(default)]
    pub description: String,
    pub exe: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub tcp_probe: Option<String>,
    #[serde(default)]
    pub hide_console: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct CompanionConfigFile {
    #[serde(default)]
    pub daily_launch: Vec<String>,
    #[serde(default)]
    pub presets: BTreeMap<String, LaunchPreset>,
    #[serde(default)]
    pub monitor_processes: Vec<MonitorTarget>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HudPrefsFile {
    #[serde(default)]
    pub theme: ThemeId,
    #[serde(default = "default_true")]
    pub auto_theme: bool,
    #[serde(default = "default_opacity")]
    pub opacity: u8,
    #[serde(default = "default_pet")]
    pub pet: String,
    #[serde(default)]
    pub click_through: bool,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default = "default_true")]
    pub speech_enabled: bool,
    #[serde(default = "default_corner")]
    pub corner: Corner,
}

fn default_opacity() -> u8 {
    DEFAULT_OPACITY
}

fn default_pet() -> String {
    String::new()
}

fn default_true() -> bool {
    true
}

fn default_corner() -> Corner {
    Corner::BottomLeft
}

#[derive(Debug, Clone, Serialize)]
pub struct PresetSummary {
    pub name: String,
    pub description: String,
    pub exe_exists: bool,
    pub tcp_probe: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PreparedLaunch {
    pub name: String,
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub tcp_probe: Option<String>,
    pub hide_console: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LaunchOutcome {
    pub preset: String,
    pub launched: bool,
    pub already_running: bool,
    pub pid: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct HudSnapshot {
    pub visible: bool,
    pub dialog_open: bool,
    pub speech_enabled: bool,
    pub click_through: bool,
    pub collapsed: bool,
    pub corner: Corner,
    pub opacity: u8,
    pub theme: ThemeId,
    pub auto_theme: bool,
    pub active_accent_hex: Option<String>,
    #[serde(skip)]
    pub active_accent_rgb: Option<[u8; 3]>,
    pub active_theme_label: String,
    pub pet: String,
    pub pet_display_name: String,
    pub available_pets: Vec<PetOption>,
    pub view: HudView,
    pub capture_excluded: bool,
    pub listen_url: String,
    pub selected_agent: Option<String>,
    pub cards: Vec<AgentCard>,
    #[serde(skip)]
    pub observed: Option<crate::run_feed::Observed>,
    pub logs: Vec<ActionLogEntry>,
    pub bubble_speaker: String,
    pub bubble_text: String,
    pub bubble_status: AgentStatus,
    pub greet_active: bool,
    pub config_path: Option<String>,
    pub config_error: Option<String>,
    pub presets: Vec<PresetSummary>,
    pub daily_launch: Vec<String>,
    pub system_metrics: SystemMetrics,
    pub service_metrics: Vec<ServiceMetric>,
    #[cfg(windows)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub yomori_status: Option<String>,
    pub session_done_count: u32,
    pub session_failed_count: u32,
    pub started_at_ms: u64,
    pub saved_toast_active: bool,
}

impl HudSnapshot {
    pub fn effective_palette(&self) -> ThemePalette {
        if self.auto_theme {
            if let Some([r, g, b]) = self.active_accent_rgb {
                return ThemePalette::from_accent_rgb(r, g, b);
            }
        }
        self.theme.palette()
    }
}

#[derive(Debug)]
pub struct HudState {
    pub visible: bool,
    pub dialog_open: bool,
    pub speech_enabled: bool,
    pub click_through: bool,
    pub collapsed: bool,
    pub corner: Corner,
    pub opacity: u8,
    pub theme: ThemeId,
    pub auto_theme: bool,
    pub pet: String,
    pub available_pets: Vec<PetOption>,
    pub view: HudView,
    pub capture_excluded: bool,
    pub listen_url: String,
    pub selected_agent: Option<String>,
    pub cards: BTreeMap<String, AgentCard>,
    pub observed: Option<crate::run_feed::Observed>,
    pub logs: Vec<ActionLogEntry>,
    pub bubble_speaker: String,
    pub bubble_text: String,
    pub bubble_status: AgentStatus,
    pub bubble_expires_at_ms: u64,
    pub bubble_agent: Option<String>,
    pub greet_until_ms: u64,
    pub idle_line_cursor: usize,
    pub next_idle_chatter_ms: u64,
    pub explicit_config: Option<PathBuf>,
    pub loaded_config_path: Option<PathBuf>,
    pub last_config_error: Option<String>,
    pub presets: BTreeMap<String, LaunchPreset>,
    pub daily_launch: Vec<String>,
    pub monitor_processes: Vec<MonitorTarget>,
    pub telemetry: TelemetrySampler,
    pub session_done_count: u32,
    pub session_failed_count: u32,
    pub started_at_ms: u64,
    pub saved_toast_until_ms: u64,
}

impl HudState {
    pub fn new(
        listen_url: String,
        explicit_config: Option<PathBuf>,
        start_visible: bool,
        start_click_through: bool,
    ) -> Self {
        let now = now_epoch_ms();
        let mut state = Self {
            visible: start_visible,
            dialog_open: false,
            speech_enabled: true,
            click_through: start_click_through,
            collapsed: false,
            corner: Corner::BottomLeft,
            opacity: DEFAULT_OPACITY,
            theme: ThemeId::Amber,
            auto_theme: true,
            pet: String::new(),
            available_pets: Vec::new(),
            view: HudView::Monitor,
            capture_excluded: false,
            listen_url,
            selected_agent: None,
            cards: BTreeMap::new(),
            observed: None,
            logs: Vec::new(),
            bubble_speaker: String::new(),
            bubble_text: String::new(),
            bubble_status: AgentStatus::Idle,
            bubble_expires_at_ms: 0,
            bubble_agent: None,
            greet_until_ms: now.saturating_add(1400),
            idle_line_cursor: 0,
            next_idle_chatter_ms: now.saturating_add(28_000),
            explicit_config,
            loaded_config_path: None,
            last_config_error: None,
            presets: BTreeMap::new(),
            daily_launch: Vec::new(),
            monitor_processes: Vec::new(),
            telemetry: TelemetrySampler::new(),
            session_done_count: 0,
            session_failed_count: 0,
            started_at_ms: now,
            saved_toast_until_ms: 0,
        };
        state.reload_presets();
        state.load_prefs(start_click_through);
        state.reload_pets();
        if state.auto_theme {
            state.sync_theme_to_active_pet();
        }
        if state.pet == "none" {
            state.dialog_open = true;
        }
        let welcome = format!(
            "{}上线值班啦～体力清了吗？点我展开面板一键开工！",
            state.active_pet_display_name()
        );
        state.speak(None, &welcome, AgentStatus::Done, Some(7200));
        state.push_log(
            "就绪",
            "代肝酱已就位 · 左键点小人展开面板与载体性能监控，拖住可跨屏移动",
            LogTone::Neutral,
        );
        state
    }

    pub fn active_pet_pack(&self) -> Option<&PetPack> {
        self.available_pets
            .iter()
            .find(|p| p.id == self.pet)
            .and_then(|p| p.pack.as_ref())
    }

    pub fn active_pet_display_name(&self) -> &str {
        if self.pet == "none" || self.pet.is_empty() {
            "护肝酱 HUD"
        } else {
            self.active_pet_pack()
                .map(|p| p.display_name.as_str())
                .unwrap_or("代肝酱")
        }
    }

    pub fn sync_theme_to_active_pet(&mut self) {
        if let Some(pack) = self.active_pet_pack() {
            if let Some(t) = pack.recommended_theme {
                self.theme = t;
            } else if let Some([r, g, b]) = pack.accent_rgb {
                self.theme = ThemeId::closest_for_rgb(r, g, b);
            }
        }
    }

    pub fn refresh_service_metrics(&mut self, min_interval_ms: u64) {
        let preset_pairs: Vec<(String, String)> = self
            .presets
            .iter()
            .map(|(k, v)| (k.clone(), v.exe.clone()))
            .collect();
        let targets = default_monitor_targets(&preset_pairs, &self.monitor_processes);
        self.telemetry.sample_if_due(&targets, min_interval_ms);
    }

    pub fn speak(
        &mut self,
        speaker: Option<&str>,
        text: &str,
        status: AgentStatus,
        duration_ms: Option<u64>,
    ) {
        let now = now_epoch_ms();
        let who = speaker
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| sanitize_single_line(s, 24))
            .unwrap_or_else(|| sanitize_single_line(self.active_pet_display_name(), 24));
        self.bubble_speaker = who;
        self.bubble_text = sanitize_single_line(text, 110);
        self.bubble_status = status;
        self.bubble_expires_at_ms = match duration_ms {
            Some(ms) if ms > 0 => now.saturating_add(ms),
            _ => 0,
        };
        self.bubble_agent = None;
    }

    pub fn trigger_poke_reaction(&mut self, custom_line: Option<&str>) {
        let now = now_epoch_ms();
        self.greet_until_ms = now.saturating_add(1300);
        let line = match custom_line {
            Some(s) => s.to_string(),
            None => {
                let idx = self.idle_line_cursor;
                self.idle_line_cursor = self.idle_line_cursor.wrapping_add(1);
                if let Some(pack) = self.active_pet_pack() {
                    pack.idle_line_for(idx).to_string()
                } else {
                    DAIGAN_POKE_LINES[idx % DAIGAN_POKE_LINES.len()].to_string()
                }
            }
        };
        if self.speech_enabled {
            self.speak(None, &line, AgentStatus::Done, Some(5500));
        }
        self.next_idle_chatter_ms = now.saturating_add(30_000);
    }

    pub fn tick_autonomous_chatter(&mut self, now_ms: u64) -> bool {
        let mut changed = false;
        if !self.bubble_text.is_empty()
            && self.bubble_expires_at_ms > 0
            && now_ms >= self.bubble_expires_at_ms
        {
            self.bubble_text.clear();
            self.bubble_expires_at_ms = 0;
            self.bubble_agent = None;
            changed = true;
        }

        if self.visible
            && self.pet != "none"
            && self.speech_enabled
            && !self.dialog_open
            && self.cards.is_empty()
            && self.observed.is_none()
            && self.bubble_text.is_empty()
            && now_ms >= self.next_idle_chatter_ms
        {
            let idx = self.idle_line_cursor;
            self.idle_line_cursor = self.idle_line_cursor.wrapping_add(1);
            let line = self
                .active_pet_pack()
                .map(|p| p.idle_line_for(idx).to_string())
                .unwrap_or_else(|| DEFAULT_IDLE_LINES[idx % DEFAULT_IDLE_LINES.len()].to_string());
            self.bubble_speaker = sanitize_single_line(self.active_pet_display_name(), 24);
            self.bubble_text = sanitize_single_line(&line, 110);
            self.bubble_status = AgentStatus::Idle;
            self.bubble_expires_at_ms = now_ms.saturating_add(6500);
            self.greet_until_ms = now_ms.saturating_add(1200);
            self.next_idle_chatter_ms = now_ms.saturating_add(34_000);
            changed = true;
        }

        changed
    }

    pub fn push_log(&mut self, tag: &str, message: &str, tone: LogTone) {
        let entry = ActionLogEntry {
            timestamp: local_hms_string(),
            tag: sanitize_single_line(tag, 12),
            message: sanitize_single_line(message, 140),
            tone,
        };
        self.logs.insert(0, entry);
        if self.logs.len() > MAX_LOGS {
            self.logs.truncate(MAX_LOGS);
        }
    }

    pub fn upsert_card(
        &mut self,
        agent: Option<&str>,
        title: Option<&str>,
        thought: Option<&str>,
        next_action: Option<&str>,
        status: Option<&str>,
        progress: Option<Option<i64>>,
    ) -> Result<AgentCard, String> {
        let key = normalize_agent_key(agent.unwrap_or("default"))
            .unwrap_or_else(|| "default".to_string());

        if key == crate::run_feed::SOURCE {
            return Err("reserved agent name for the local executor".into());
        }

        let parsed_status = match status {
            Some(raw) if !raw.trim().is_empty() => Some(AgentStatus::parse(raw)?),
            _ => None,
        };

        let now = now_epoch_ms();
        let existing = self.cards.get(&key).cloned();
        let prev_status = existing.as_ref().map(|c| c.status);

        if existing.is_none() && self.cards.len() >= MAX_CARDS {
            if let Some(oldest_key) = self
                .cards
                .iter()
                .min_by_key(|(_, card)| card.updated_at_ms)
                .map(|(k, _)| k.clone())
            {
                self.cards.remove(&oldest_key);
            }
        }

        let prev = existing.unwrap_or_else(|| AgentCard {
            agent: key.clone(),
            title: String::new(),
            thought: String::new(),
            next_action: String::new(),
            status: AgentStatus::Running,
            progress: None,
            started_at_ms: now,
            updated_at_ms: now,
        });

        let next_progress = match progress {
            Some(Some(val)) => Some(val.clamp(0, 100) as u8),
            Some(None) => None,
            None => prev.progress,
        };
        let next_status = parsed_status.unwrap_or(prev.status);
        let started_at_ms = match prev_status {
            None => now,
            Some(AgentStatus::Done | AgentStatus::Error | AgentStatus::Idle)
                if matches!(
                    next_status,
                    AgentStatus::Running | AgentStatus::Thinking | AgentStatus::Waiting
                ) =>
            {
                now
            }
            Some(_) => prev.started_at_ms,
        };

        if next_status == AgentStatus::Done && prev_status != Some(AgentStatus::Done) {
            self.session_done_count = self.session_done_count.saturating_add(1);
        } else if next_status == AgentStatus::Error && prev_status != Some(AgentStatus::Error) {
            self.session_failed_count = self.session_failed_count.saturating_add(1);
        }

        let card = AgentCard {
            agent: key.clone(),
            title: match title {
                Some(v) => sanitize_single_line(v, 120),
                None => prev.title,
            },
            thought: match thought {
                Some(v) => sanitize_multiline(v, 400),
                None => prev.thought,
            },
            next_action: match next_action {
                Some(v) => sanitize_multiline(v, 240),
                None => prev.next_action,
            },
            status: next_status,
            progress: next_progress,
            started_at_ms,
            updated_at_ms: now,
        };

        self.cards.insert(key.clone(), card.clone());
        if !self.observed.as_ref().is_some_and(|r| r.live) {
            self.selected_agent = Some(key);
        }

        let (tag, tone) = match card.status {
            AgentStatus::Running => ("执行", LogTone::Success),
            AgentStatus::Thinking => ("思考", LogTone::Primary),
            AgentStatus::Waiting => ("等待", LogTone::Primary),
            AgentStatus::Done => ("完成", LogTone::Success),
            AgentStatus::Error => ("异常", LogTone::Error),
            AgentStatus::Idle => ("待机", LogTone::Neutral),
        };
        let log_msg = if !card.next_action.is_empty() {
            format!("[{}] {}", card.agent, card.next_action)
        } else if !card.thought.is_empty() {
            format!("[{}] {}", card.agent, card.thought)
        } else if !card.title.is_empty() {
            format!("[{}] {}", card.agent, card.title)
        } else {
            format!("[{}] 状态更新为 {}", card.agent, card.status.label_zh())
        };
        self.push_log(tag, &log_msg, tone);

        // Make the desktop mascot speak live agent reasoning right above her head
        let (bubble_body, duration) = format_card_bubble(&card, tag);
        if card.status == AgentStatus::Done {
            self.greet_until_ms = now.saturating_add(2600);
        }
        self.speak(Some(&card.agent), &bubble_body, card.status, duration);
        self.bubble_agent = Some(card.agent.clone());

        Ok(card)
    }

    pub fn clear_cards(&mut self, agent: Option<&str>) -> Result<usize, String> {
        match agent {
            None | Some("") => {
                let count = self.cards.len();
                self.cards.clear();
                self.selected_agent = None;
                if count > 0 {
                    self.push_log("清理", &format!("已清空 {count} 张状态卡片"), LogTone::Neutral);
                }
                if self.bubble_agent.is_some() || self.bubble_expires_at_ms == 0 {
                    self.bubble_text.clear();
                    self.bubble_speaker.clear();
                    self.bubble_expires_at_ms = 0;
                    self.bubble_agent = None;
                }
                Ok(count)
            }
            Some(raw) => {
                let Some(key) = normalize_agent_key(raw) else {
                    return Err(
                        "invalid 'agent' identifier (normalized to empty); omit or pass '' to clear all cards"
                            .to_string(),
                    );
                };
                let removed = self.cards.remove(&key).is_some();
                if self.selected_agent.as_deref() == Some(key.as_str()) {
                    self.selected_agent = None;
                }
                if removed && self.bubble_agent.as_deref() == Some(key.as_str()) {
                    if let Some(next_card) = self
                        .cards
                        .values()
                        .max_by_key(|c| c.updated_at_ms)
                        .cloned()
                    {
                        let tag = match next_card.status {
                            AgentStatus::Running => "执行",
                            AgentStatus::Thinking => "思考",
                            AgentStatus::Waiting => "等待",
                            AgentStatus::Done => "完成",
                            AgentStatus::Error => "异常",
                            AgentStatus::Idle => "待机",
                        };
                        let (body, duration) = format_card_bubble(&next_card, tag);
                        self.speak(Some(&next_card.agent), &body, next_card.status, duration);
                        self.bubble_agent = Some(next_card.agent);
                    } else {
                        self.bubble_text.clear();
                        self.bubble_speaker.clear();
                        self.bubble_expires_at_ms = 0;
                        self.bubble_agent = None;
                    }
                }
                Ok(usize::from(removed))
            }
        }
    }

    pub fn update_visibility(
        &mut self,
        visible: Option<bool>,
        click_through: Option<bool>,
        collapsed: Option<bool>,
        corner: Option<&str>,
        opacity: Option<i64>,
        theme: Option<&str>,
        pet: Option<&str>,
        dialog_open: Option<bool>,
        speech_enabled: Option<bool>,
    ) -> Result<(), String> {
        // Validate every input before mutating any state so rejected requests remain atomic.
        let parsed_corner = match corner.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw_corner) => Some(Corner::parse(raw_corner)?),
            None => None,
        };
        let parsed_theme = match theme.map(str::trim).filter(|s| !s.is_empty()) {
            Some(trimmed) if trimmed.eq_ignore_ascii_case("auto") => Some(None),
            Some(trimmed) => Some(Some(ThemeId::parse(trimmed)?)),
            None => None,
        };
        let parsed_pet = match pet.map(str::trim).filter(|s| !s.is_empty()) {
            Some(trimmed) => {
                let discovered = self.discover_available_pets();
                if discovered.iter().any(|p| p.id == trimmed) {
                    Some((discovered, trimmed.to_string()))
                } else {
                    let ids: Vec<&str> = discovered.iter().map(|p| p.id.as_str()).collect();
                    return Err(format!(
                        "unknown pet '{trimmed}'; available pets: {}",
                        ids.join(", ")
                    ));
                }
            }
            None => None,
        };

        // Commit validated changes atomically.
        if let Some(c) = parsed_corner {
            self.corner = c;
        }
        if let Some(theme_choice) = parsed_theme {
            match theme_choice {
                None => {
                    self.auto_theme = true;
                }
                Some(t) => {
                    self.theme = t;
                    self.auto_theme = false;
                }
            }
        }
        if let Some((discovered, next_pet)) = parsed_pet {
            self.available_pets = discovered;
            self.pet = next_pet;
            if self.pet == "none" {
                self.dialog_open = true;
            }
        }
        if self.auto_theme && self.pet != "none" {
            self.sync_theme_to_active_pet();
        }
        if let Some(v) = visible {
            self.visible = v;
        }
        if let Some(open) = dialog_open {
            self.dialog_open = if self.pet == "none" { true } else { open };
        }
        if let Some(speech) = speech_enabled {
            self.speech_enabled = speech;
        }
        if let Some(ct) = click_through {
            self.click_through = ct;
        }
        if let Some(col) = collapsed {
            self.collapsed = col;
        }
        if let Some(alpha) = opacity {
            self.opacity = alpha.clamp(i64::from(MIN_OPACITY), 255) as u8;
        }
        Ok(())
    }

    pub fn reset_defaults(&mut self) {
        self.theme = ThemeId::Amber;
        self.auto_theme = true;
        self.opacity = DEFAULT_OPACITY;
        self.reload_pets();
        self.pet = self
            .available_pets
            .iter()
            .find(|p| p.id != "none")
            .map(|p| p.id.clone())
            .unwrap_or_else(|| "none".to_string());
        self.sync_theme_to_active_pet();
        self.click_through = false;
        self.collapsed = false;
        self.speech_enabled = true;
        self.corner = Corner::BottomLeft;
    }

    pub fn save_prefs(&mut self) -> Result<PathBuf, String> {
        let path = self.prefs_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let prefs = HudPrefsFile {
            theme: self.theme,
            auto_theme: self.auto_theme,
            opacity: self.opacity,
            pet: self.pet.clone(),
            click_through: self.click_through,
            collapsed: self.collapsed,
            speech_enabled: self.speech_enabled,
            corner: self.corner,
        };
        let body = serde_json::to_string_pretty(&prefs)
            .map_err(|err| format!("failed to serialize prefs: {err}"))?;
        fs::write(&path, body).map_err(|err| format!("failed to write {}: {err}", path.display()))?;
        self.saved_toast_until_ms = now_epoch_ms().saturating_add(2200);
        let theme_desc = if self.auto_theme {
            format!("随角色({})", self.active_pet_display_name())
        } else {
            self.theme.name_zh().to_string()
        };
        self.push_log(
            "设置",
            &format!(
                "已应用「{theme_desc}」· 桌宠 {} · 透明度 {}%",
                self.active_pet_display_name(),
                ((f32::from(self.opacity) / 255.0) * 100.0).round() as u32
            ),
            LogTone::Primary,
        );
        Ok(path)
    }

    fn load_prefs(&mut self, force_click_through: bool) {
        let path = self.prefs_path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return;
        };
        let Ok(prefs) = serde_json::from_str::<HudPrefsFile>(&raw) else {
            return;
        };
        self.theme = prefs.theme;
        self.auto_theme = prefs.auto_theme;
        self.opacity = prefs.opacity.clamp(MIN_OPACITY, 255);
        self.pet = prefs.pet;
        self.click_through = force_click_through || prefs.click_through;
        self.collapsed = prefs.collapsed;
        self.speech_enabled = prefs.speech_enabled;
        self.corner = prefs.corner;
    }

    fn prefs_path(&self) -> PathBuf {
        if let Some(cfg) = self.loaded_config_path.as_deref().or(self.explicit_config.as_deref()) {
            if let Some(dir) = cfg.parent() {
                return dir.join("hud_prefs.json");
            }
        }
        if let Some(root) = data_home() {
            let prefs = root.join("local/hud_prefs.json");
            if env::var_os("SAVEMYLIVER_HOME").is_some() || prefs.is_file() {
                return prefs;
            }
        }
        if let Ok(cwd) = env::current_dir() {
            let local_dir = cwd.join("local");
            if local_dir.is_dir() {
                return local_dir.join("hud_prefs.json");
            }
        }
        if let Ok(exe) = env::current_exe() {
            for anc in exe.ancestors().skip(1).take(6) {
                let local_dir = anc.join("local");
                if local_dir.is_dir() {
                    return local_dir.join("hud_prefs.json");
                }
            }
            if let Some(dir) = exe.parent() {
                let prefs = dir.join("hud_prefs.json");
                if prefs.is_file() {
                    return prefs;
                }
            }
        }
        data_home().map(|root| root.join("local/hud_prefs.json"))
            .unwrap_or_else(|| PathBuf::from("hud_prefs.json"))
    }

    fn discover_available_pets(&self) -> Vec<PetOption> {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(cfg) = self.loaded_config_path.as_deref().or(self.explicit_config.as_deref()) {
            if let Some(dir) = cfg.parent() {
                roots.push(dir.join("pets"));
            }
        }
        if let Some(root) = data_home() {
            roots.push(root.join("local/pets"));
        }
        if let Ok(cwd) = env::current_dir() {
            roots.push(cwd.join("local").join("pets"));
            roots.push(cwd.join("pets"));
        }
        if let Ok(exe) = env::current_exe() {
            if let Some(dir) = exe.parent() {
                roots.push(dir.join("pets"));
            }
            // Walk up ancestors (e.g. adapters/hud-companion/target/release -> repo root/local/pets)
            // so double-clicking the release exe directly from Explorer finds local/pets/ automatically.
            for anc in exe.ancestors().skip(1).take(6) {
                let lp = anc.join("local").join("pets");
                if lp.is_dir() {
                    roots.push(lp);
                }
            }
        }

        let mut seen = std::collections::BTreeSet::new();
        let mut discovered: Vec<PetOption> = Vec::new();
        for root in roots {
            let Ok(entries) = fs::read_dir(&root) else {
                continue;
            };
            let mut dirs: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            dirs.sort();
            for dir in dirs {
                let Some(folder_name) = dir.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if folder_name.starts_with('_') {
                    continue;
                }
                let Some(pack) = load_pet_pack(&dir, folder_name) else {
                    continue;
                };
                let id = format!("custom:{folder_name}");
                if seen.insert(id.clone()) {
                    let label = sanitize_single_line(&pack.display_name, 16);
                    let accent_hex = pack.accent_rgb.map(format_hex_rgb);
                    discovered.push(PetOption {
                        id,
                        label,
                        accent_hex,
                        pack: Some(pack),
                    });
                }
            }
        }

        // Prioritize official HuGanJiang puppet first, then DaFeiYu, then other puppets
        discovered.sort_by(|a, b| {
            let a_hgj = a.id.eq_ignore_ascii_case("custom:huganjiang")
                || a.id.eq_ignore_ascii_case("custom:huganjian");
            let b_hgj = b.id.eq_ignore_ascii_case("custom:huganjiang")
                || b.id.eq_ignore_ascii_case("custom:huganjian");
            let a_whale = a.id.eq_ignore_ascii_case("custom:dafeiyu")
                || a.id.eq_ignore_ascii_case("custom:whale");
            let b_whale = b.id.eq_ignore_ascii_case("custom:dafeiyu")
                || b.id.eq_ignore_ascii_case("custom:whale");
            let a_puppet = a.pack.as_ref().map(|p| p.is_puppet()).unwrap_or(false);
            let b_puppet = b.pack.as_ref().map(|p| p.is_puppet()).unwrap_or(false);
            b_hgj
                .cmp(&a_hgj)
                .then_with(|| b_whale.cmp(&a_whale))
                .then_with(|| b_puppet.cmp(&a_puppet))
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut pets = discovered;
        pets.push(PetOption {
            id: "none".to_string(),
            label: "仅浮窗（无小人）".to_string(),
            accent_hex: None,
            pack: None,
        });
        pets
    }

    pub fn reload_pets(&mut self) {
        let pets = self.discover_available_pets();

        // Auto-select first real anime model if current pet is unset or removed (e.g. old builtin/chibi)
        if !pets.iter().any(|p| p.id == self.pet) {
            self.pet = pets
                .iter()
                .find(|p| p.id != "none")
                .map(|p| p.id.clone())
                .unwrap_or_else(|| "none".to_string());
        }
        self.available_pets = pets;
    }

    pub fn snapshot(&self) -> HudSnapshot {
        let now = now_epoch_ms();
        let mut cards: Vec<AgentCard> = self.cards.values().cloned().collect();
        cards.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then_with(|| a.agent.cmp(&b.agent))
        });

        if let Some(run) = &self.observed {
            cards.insert(0, run.card.clone());
        }

        let presets = self
            .presets
            .iter()
            .map(|(name, preset)| PresetSummary {
                name: sanitize_single_line(name, 64),
                description: sanitize_single_line(&preset.description, 200),
                exe_exists: self
                    .resolve_preset_path(&preset.exe)
                    .and_then(|p| fs::canonicalize(p).map_err(|e| e.to_string()))
                    .map(|p| is_allowed_executable(&p))
                    .unwrap_or(false),
                tcp_probe: preset.tcp_probe.clone(),
            })
            .collect();

        let bubble_active = !self.bubble_text.is_empty()
            && (self.bubble_expires_at_ms == 0 || now < self.bubble_expires_at_ms);

        let active_accent_rgb = self.active_pet_pack().and_then(|p| p.accent_rgb);
        let active_accent_hex = active_accent_rgb.map(format_hex_rgb);
        let active_theme_label = if self.auto_theme && active_accent_rgb.is_some() {
            format!("跟随 · {}", self.active_pet_display_name())
        } else {
            self.theme.name_zh().to_string()
        };

        HudSnapshot {
            visible: self.visible,
            dialog_open: self.dialog_open || self.pet == "none",
            speech_enabled: self.speech_enabled,
            click_through: self.click_through,
            collapsed: self.collapsed,
            corner: self.corner,
            opacity: self.opacity,
            theme: self.theme,
            auto_theme: self.auto_theme,
            active_accent_hex,
            active_accent_rgb,
            active_theme_label,
            pet: self.pet.clone(),
            pet_display_name: self.active_pet_display_name().to_string(),
            available_pets: self.available_pets.clone(),
            view: self.view,
            capture_excluded: self.capture_excluded,
            listen_url: self.listen_url.clone(),
            selected_agent: self.selected_agent.clone(),
            observed: self.observed.clone(),
            cards,
            logs: self.logs.clone(),
            bubble_speaker: if bubble_active {
                self.bubble_speaker.clone()
            } else {
                String::new()
            },
            bubble_text: if bubble_active {
                self.bubble_text.clone()
            } else {
                String::new()
            },
            bubble_status: self.bubble_status,
            greet_active: now < self.greet_until_ms,
            config_path: self
                .loaded_config_path
                .as_ref()
                .map(|p| p.display().to_string()),
            config_error: self.last_config_error.clone(),
            presets,
            daily_launch: self.daily_launch.clone(),
            system_metrics: self.telemetry.cached_system().clone(),
            service_metrics: self.telemetry.cached().to_vec(),
            #[cfg(windows)]
            yomori_status: crate::desktop::status(),
            session_done_count: self.session_done_count,
            session_failed_count: self.session_failed_count,
            started_at_ms: self.started_at_ms,
            saved_toast_active: now < self.saved_toast_until_ms,
        }
    }

    pub fn reload_presets(&mut self) {
        let path = resolve_config_path(self.explicit_config.as_deref());
        let Some(cfg_path) = path else {
            self.loaded_config_path = None;
            self.last_config_error = None;
            self.presets.clear();
            self.daily_launch.clear();
            self.monitor_processes.clear();
            return;
        };

        self.loaded_config_path = Some(cfg_path.clone());
        match fs::read_to_string(&cfg_path) {
            Ok(raw) => match serde_json::from_str::<CompanionConfigFile>(&raw) {
                Ok(parsed) => {
                    self.presets = parsed.presets;
                    self.daily_launch = parsed.daily_launch;
                    self.monitor_processes = parsed.monitor_processes;
                    self.last_config_error = None;
                }
                Err(err) => {
                    self.presets.clear();
                    self.daily_launch.clear();
                    self.monitor_processes.clear();
                    self.last_config_error = Some(format!(
                        "failed to parse {}: {err}",
                        cfg_path.display()
                    ));
                }
            },
            Err(err) => {
                self.presets.clear();
                self.daily_launch.clear();
                self.monitor_processes.clear();
                self.last_config_error = Some(format!(
                    "failed to read {}: {err}",
                    cfg_path.display()
                ));
            }
        }
    }

    fn resolve_preset_path(&self, raw: &str) -> Result<PathBuf, String> {
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            return Ok(p);
        }
        if let Some(dir) = self.loaded_config_path.as_deref().and_then(Path::parent) {
            return Ok(dir.join(p));
        }
        env::current_dir()
            .map(|cwd| cwd.join(p))
            .map_err(|err| format!("failed to resolve working directory: {err}"))
    }

    pub fn daily_launch_targets(&mut self) -> Vec<String> {
        self.reload_presets();
        if !self.daily_launch.is_empty() {
            self.daily_launch.clone()
        } else {
            self.presets.keys().cloned().collect()
        }
    }

    pub fn prepare_launch(&mut self, name: &str) -> Result<PreparedLaunch, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("preset name must not be empty".to_string());
        }

        self.reload_presets();
        let Some(preset) = self.presets.get(trimmed).cloned() else {
            let available: Vec<&str> = self.presets.keys().map(String::as_str).collect();
            let hint = if available.is_empty() {
                "no presets loaded; create companion.json next to savemyliver-hud.exe or at local/companion.json (see companion.example.json)".to_string()
            } else {
                format!("available presets: {}", available.join(", "))
            };
            return Err(format!(
                "preset '{trimmed}' is not in the local allowlist ({hint})"
            ));
        };

        let resolved_exe = self.resolve_preset_path(&preset.exe)?;
        let canonical_exe = fs::canonicalize(&resolved_exe).map_err(|err| {
            format!(
                "preset '{trimmed}' executable not found or inaccessible ({}): {err}",
                resolved_exe.display()
            )
        })?;
        if !is_allowed_executable(&canonical_exe) {
            return Err(format!(
                "preset '{trimmed}' must point to an existing native .exe file on Windows (scripts/batch files are not allowed): {}",
                canonical_exe.display()
            ));
        }

        let canonical_cwd = match preset.cwd.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => {
                let resolved_cwd = self.resolve_preset_path(raw)?;
                let canon = fs::canonicalize(&resolved_cwd).map_err(|err| {
                    format!(
                        "preset '{trimmed}' working directory not found ({}): {err}",
                        resolved_cwd.display()
                    )
                })?;
                if !canon.is_dir() {
                    return Err(format!(
                        "preset '{trimmed}' working directory is not a directory: {}",
                        canon.display()
                    ));
                }
                Some(canon)
            }
            None => None,
        };

        Ok(PreparedLaunch {
            name: trimmed.to_string(),
            exe: canonical_exe,
            args: preset.args,
            cwd: canonical_cwd,
            tcp_probe: preset
                .tcp_probe
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            hide_console: preset.hide_console,
        })
    }

    #[cfg(test)]
    pub fn launch_preset(&mut self, name: &str, force: bool) -> Result<LaunchOutcome, String> {
        let prepared = self.prepare_launch(name)?;
        execute_prepared_launch(prepared, force)
    }
}

fn format_card_bubble(card: &AgentCard, tag: &str) -> (String, Option<u64>) {
    let pct_suffix = card
        .progress
        .map(|p| format!(" ({p}%)"))
        .unwrap_or_default();
    let bubble_body = if !card.thought.is_empty() && !card.next_action.is_empty() {
        format!("{}{pct_suffix} · 下一步：{}", card.thought, card.next_action)
    } else if !card.thought.is_empty() {
        format!("{}{pct_suffix}", card.thought)
    } else if !card.next_action.is_empty() {
        format!("下一步：{}{pct_suffix}", card.next_action)
    } else if !card.title.is_empty() {
        format!("{}{pct_suffix}", card.title)
    } else {
        format!("状态更新：{tag}{pct_suffix}")
    };
    let duration = match card.status {
        AgentStatus::Done | AgentStatus::Idle => Some(9000),
        _ => None, // Keep live agent status visible while working/thinking/error
    };
    (bubble_body, duration)
}

pub fn execute_prepared_launch(
    prepared: PreparedLaunch,
    force: bool,
) -> Result<LaunchOutcome, String> {
    if !force {
        if let Some(probe) = prepared.tcp_probe.as_deref() {
            if probe_loopback_tcp(probe)? {
                return Ok(LaunchOutcome {
                    preset: prepared.name.clone(),
                    launched: false,
                    already_running: true,
                    pid: None,
                    message: format!(
                        "preset '{}' already listening on {probe}; skipped duplicate launch",
                        prepared.name
                    ),
                });
            }
        }
    }

    let mut cmd = Command::new(&prepared.exe);
    cmd.args(&prepared.args);
    if let Some(cwd) = prepared.cwd.as_deref() {
        cmd.current_dir(cwd);
    }

    #[cfg(windows)]
    if prepared.hide_console {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        #[cfg(windows)]
        Err(err) if err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
            return launch_elevated_via_shell(&prepared);
        }
        Err(err) => {
            return Err(format!("failed to launch preset '{}': {err}", prepared.name));
        }
    };
    let pid = child.id();

    #[cfg(unix)]
    {
        let _ = std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    #[cfg(not(unix))]
    {
        let _ = &mut child;
    }

    Ok(LaunchOutcome {
        preset: prepared.name.clone(),
        launched: true,
        already_running: false,
        pid: Some(pid),
        message: format!("launched preset '{}' (pid {pid})", prepared.name),
    })
}

fn strip_win32_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

#[cfg(windows)]
fn to_wide_null(text: &std::ffi::OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn launch_elevated_via_shell(prepared: &PreparedLaunch) -> Result<LaunchOutcome, String> {
    let exe = strip_win32_verbatim_prefix(&prepared.exe);
    let op_w = to_wide_null(std::ffi::OsStr::new("runas"));
    let exe_w = to_wide_null(exe.as_os_str());
    let params_str = prepared
        .args
        .iter()
        .map(|a| quote_windows_arg(a))
        .collect::<Vec<_>>()
        .join(" ");
    let params_w = if params_str.is_empty() {
        None
    } else {
        Some(to_wide_null(std::ffi::OsStr::new(&params_str)))
    };
    let cwd_w = prepared.cwd.as_deref().map(|dir| {
        let clean = strip_win32_verbatim_prefix(dir);
        to_wide_null(clean.as_os_str())
    });
    let show_cmd = if prepared.hide_console {
        SW_HIDE
    } else {
        SW_SHOWNORMAL
    };

    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op_w.as_ptr(),
            exe_w.as_ptr(),
            params_w
                .as_ref()
                .map_or(std::ptr::null(), |v| v.as_ptr()),
            cwd_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            show_cmd,
        )
    };
    if code <= 32 {
        return Err(format!(
            "failed to launch elevated preset '{}' via UAC (ShellExecuteW code {code})",
            prepared.name
        ));
    }

    Ok(LaunchOutcome {
        preset: prepared.name.clone(),
        launched: true,
        already_running: false,
        pid: None,
        message: format!("launched preset '{}' via Windows UAC", prepared.name),
    })
}

pub fn data_home() -> Option<PathBuf> {
    let home = if let Some(root) = env::var_os("SAVEMYLIVER_HOME") {
        PathBuf::from(root)
    } else if cfg!(windows) {
        PathBuf::from(env::var_os("LOCALAPPDATA")?).join("SaveMyLiver")
    } else {
        PathBuf::from(env::var_os("HOME")?).join(".local/share/SaveMyLiver")
    };
    if !home.is_absolute() || home.to_string_lossy().starts_with(r"\\") {
        return None;
    }
    Some(home)
}

pub fn resolve_config_path(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return Some(path.to_path_buf());
    }
    if let Ok(env_path) = env::var("SAVEMYLIVER_COMPANION_CONFIG") {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    if let Some(root) = data_home() {
        let config = root.join("local/companion.json");
        if config.is_file() {
            return Some(config);
        }
        // An explicit data root must not inherit an unrelated launch allowlist from CWD.
        if env::var_os("SAVEMYLIVER_HOME").is_some() {
            return None;
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside_exe = dir.join("companion.json");
            if beside_exe.is_file() {
                return Some(beside_exe);
            }
        }
        for anc in exe.ancestors().skip(1).take(6) {
            let local_cfg = anc.join("local").join("companion.json");
            if local_cfg.is_file() {
                return Some(local_cfg);
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        let local_cfg = cwd.join("local").join("companion.json");
        if local_cfg.is_file() {
            return Some(local_cfg);
        }
        let cwd_cfg = cwd.join("companion.json");
        if cwd_cfg.is_file() {
            return Some(cwd_cfg);
        }
    }
    None
}

fn is_allowed_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        return path
            .extension()
            .and_then(|e| e.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("exe"))
            .unwrap_or(false);
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn probe_loopback_tcp(addr: &str) -> Result<bool, String> {
    let trimmed = addr.trim();
    let targets: Vec<SocketAddr> = if let Ok(sa) = trimmed.parse::<SocketAddr>() {
        if !sa.ip().is_loopback() {
            return Err(format!(
                "tcp_probe '{addr}' must target a loopback address (127.0.0.1 / ::1 / localhost)"
            ));
        }
        vec![sa]
    } else if let Some(port_str) = trimmed
        .strip_prefix("localhost:")
        .or_else(|| trimmed.strip_prefix("LOCALHOST:"))
    {
        let port = port_str
            .parse::<u16>()
            .map_err(|_| format!("invalid tcp_probe port in '{addr}'"))?;
        vec![
            SocketAddr::from(([127, 0, 0, 1], port)),
            SocketAddr::from(([0, 0, 0, 0, 0, 0, 0, 1], port)),
        ]
    } else {
        return Err(format!(
            "tcp_probe '{addr}' must use a loopback IP literal (127.0.0.1:PORT / [::1]:PORT) or localhost:PORT"
        ));
    };

    for sa in targets {
        if TcpStream::connect_timeout(&sa, Duration::from_millis(150)).is_ok() {
            return Ok(true);
        }
    }
    Ok(false)
}

fn normalize_agent_key(raw: &str) -> Option<String> {
    let key = sanitize_single_line(raw, 48);
    if key.is_empty() {
        None
    } else {
        Some(key)
    }
}

pub(crate) fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
    let collapsed = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>();
    let trimmed = collapsed.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&trimmed, max_chars)
}

fn sanitize_multiline(raw: &str, max_chars: usize) -> String {
    let cleaned = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .collect::<String>();
    let trimmed = cleaned.trim();
    truncate_chars(trimmed, max_chars)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(windows)]
fn local_hms_string() -> String {
    #[repr(C)]
    struct SYSTEMTIME {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SYSTEMTIME);
    }
    let mut st = SYSTEMTIME {
        w_year: 0,
        w_month: 0,
        w_day_of_week: 0,
        w_day: 0,
        w_hour: 0,
        w_minute: 0,
        w_second: 0,
        w_milliseconds: 0,
    };
    unsafe {
        GetLocalTime(&mut st);
    }
    format!("{:02}:{:02}:{:02}", st.w_hour, st.w_minute, st.w_second)
}

#[cfg(not(windows))]
fn local_hms_string() -> String {
    let secs = (now_epoch_ms() / 1000) % 86_400;
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn upsert_clear_themes_and_clamp_work() {
        let mut state = HudState::new("http://127.0.0.1:23150/mcp/".into(), None, true, false);
        assert!(!state.click_through);
        assert!(!state.collapsed);
        assert!(state.speech_enabled);
        assert_eq!(state.corner, Corner::BottomLeft);
        assert!(state.auto_theme);
        assert!(!state.pet.is_empty());
        assert!(!state.bubble_text.is_empty());

        let c1 = state
            .upsert_card(
                Some("codex"),
                Some("刷每日任务"),
                Some("正在识别委托按钮"),
                Some("点击领取奖励"),
                Some("thinking"),
                Some(Some(150)),
            )
            .expect("upsert c1");
        assert_eq!(c1.agent, "codex");
        assert_eq!(c1.status, AgentStatus::Thinking);
        assert_eq!(c1.progress, Some(100));
        assert!(state.bubble_text.contains("正在识别委托按钮"));
        assert_eq!(state.bubble_expires_at_ms, 0);

        // Partial update preserves existing title & thought, and None progress clears bar
        let c1_partial = state
            .upsert_card(Some("codex"), None, None, Some("等待结算"), Some("done"), Some(None))
            .expect("partial update");
        assert_eq!(c1_partial.title, "刷每日任务");
        assert_eq!(c1_partial.thought, "正在识别委托按钮");
        assert_eq!(c1_partial.next_action, "等待结算");
        assert_eq!(c1_partial.status, AgentStatus::Done);
        assert_eq!(c1_partial.progress, None);
        assert_eq!(state.session_done_count, 1);

        let c2 = state
            .upsert_card(
                Some("antigravity"),
                Some("Rust HUD"),
                Some("验证 MCP 工具"),
                None,
                Some("running"),
                Some(Some(-5)),
            )
            .expect("upsert c2");
        assert_eq!(c2.progress, Some(0));
        assert!(c2.started_at_ms > 0);
        assert_eq!(state.cards.len(), 2);

        // Status transitions increment done / failed counters exactly once per transition
        state
            .upsert_card(Some("antigravity"), None, Some("超时失败"), None, Some("error"), None)
            .expect("mark error");
        state
            .upsert_card(Some("antigravity"), None, Some("仍处于失败"), None, Some("error"), None)
            .expect("repeat error");
        assert_eq!(state.session_failed_count, 1);
        state
            .upsert_card(Some("antigravity"), None, Some("重试成功"), None, Some("done"), Some(Some(100)))
            .expect("mark done");
        assert_eq!(state.session_done_count, 2);
        assert_eq!(state.session_failed_count, 1);

        state
            .update_visibility(
                Some(false),
                Some(true),
                Some(true),
                Some("bottom_right"),
                Some(10),
                Some("jade"),
                Some("none"),
                Some(false),
                Some(false),
            )
            .expect("visibility");
        assert!(!state.visible);
        assert!(state.click_through);
        assert!(state.collapsed);
        assert!(state.dialog_open); // pet=="none" keeps dialog accessible
        assert!(!state.speech_enabled);
        assert_eq!(state.corner, Corner::BottomRight);
        assert_eq!(state.opacity, MIN_OPACITY);
        assert_eq!(state.theme, ThemeId::Jade);
        assert!(!state.auto_theme);
        assert_eq!(state.pet, "none");

        state
            .update_visibility(None, None, None, None, None, Some("auto"), None, None, None)
            .expect("re-enable auto theme");
        assert!(state.auto_theme);

        assert_eq!(state.clear_cards(Some("codex")).unwrap(), 1);
        assert_eq!(state.cards.len(), 1);

        // Agent names with extra internal spaces normalize identically across upsert and clear
        state
            .upsert_card(Some("my   agent"), Some("spaced"), None, None, None, None)
            .expect("upsert spaced agent");
        assert!(state.cards.contains_key("my agent"));
        assert_eq!(state.clear_cards(Some("my   agent")).unwrap(), 1);
        assert!(!state.cards.contains_key("my agent"));

        // Non-empty strings that normalize to empty are rejected rather than wiping all cards
        assert!(state.clear_cards(Some("\0")).is_err());
        assert!(state.clear_cards(Some("   ")).is_err());
        assert_eq!(state.cards.len(), 1);

        assert_eq!(state.clear_cards(Some("")).unwrap(), 1);
        assert!(state.cards.is_empty());

        // Autonomous idle chatter expiry & respawn
        state.pet = "custom:test".to_string();
        state.visible = true;
        state.dialog_open = false;
        state.speech_enabled = true;
        state.bubble_text = "hi".to_string();
        state.bubble_expires_at_ms = 1000;
        state.next_idle_chatter_ms = 2000;
        assert!(state.tick_autonomous_chatter(1500));
        assert!(state.bubble_text.is_empty());
        assert!(state.tick_autonomous_chatter(2500));
        assert!(!state.bubble_text.is_empty());
    }

    #[test]
    fn preset_allowlist_and_custom_pet_discovery_work() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind probe listener");
        let port = listener.local_addr().unwrap().port();

        let dir = env::temp_dir().join(format!("savemyliver_hud_test_{}", std::process::id()));
        let pet_dir = dir.join("pets").join("kiana");
        let _ = fs::create_dir_all(&pet_dir);
        fs::write(pet_dir.join("idle.png"), b"\x89PNG").expect("write dummy pet png");

        let dummy_exe = dir.join("dummy_yomori.exe");
        let dummy_bat = dir.join("dummy_script.bat");
        fs::write(&dummy_exe, b"placeholder").expect("write dummy exe");
        fs::write(&dummy_bat, b"@echo off\r\n").expect("write dummy bat");
        let cfg_path = dir.join("companion.json");
        let json = format!(
            r#"{{
              "daily_launch": ["yomori"],
              "presets": {{
                "yomori": {{
                  "description": "Yomori controller",
                  "exe": "dummy_yomori.exe",
                  "tcp_probe": "127.0.0.1:{port}"
                }},
                "bad_probe": {{
                  "description": "Non-loopback probe",
                  "exe": "dummy_yomori.exe",
                  "tcp_probe": "8.8.8.8:53"
                }},
                "bad_bat": {{
                  "description": "Batch file should be rejected",
                  "exe": "dummy_script.bat"
                }}
              }}
            }}"#
        );
        fs::write(&cfg_path, json).expect("write temp config");

        let mut state = HudState::new(
            "http://127.0.0.1:23150/mcp/".into(),
            Some(cfg_path.clone()),
            true,
            false,
        );
        assert_eq!(state.presets.len(), 3);
        assert_eq!(state.daily_launch_targets(), vec!["yomori"]);
        assert!(state.available_pets.iter().any(|p| p.id == "custom:kiana"));
        state.pet = "custom:kiana".to_string();
        let pack = state.active_pet_pack().expect("active pack");
        assert!(pack
            .resolve_frame(crate::pet::PetActivity::Running, 0, None)
            .unwrap()
            .image_path
            .ends_with("idle.png"));

        // Relative exe is resolved identically by snapshot() and prepare_launch()
        let snap = state.snapshot();
        let yomori_summary = snap.presets.iter().find(|p| p.name == "yomori").unwrap();
        assert!(yomori_summary.exe_exists);
        let prepared = state.prepare_launch("yomori").expect("prepare relative exe");
        assert!(prepared.exe.is_absolute());
        assert_eq!(prepared.exe, fs::canonicalize(&dummy_exe).unwrap());

        #[cfg(windows)]
        {
            let err = state.prepare_launch("bad_bat").unwrap_err();
            assert!(err.contains(".exe"));
        }

        let err = state.launch_preset("calc.exe", false).unwrap_err();
        assert!(err.contains("not in the local allowlist"));

        let err = state.launch_preset("bad_probe", false).unwrap_err();
        assert!(err.contains("loopback"));

        let outcome = state.launch_preset("yomori", false).expect("probe hit");
        assert!(outcome.already_running);
        assert!(!outcome.launched);

        drop(listener);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_shell_launch_helpers_sanitize_paths_and_args() {
        assert_eq!(
            strip_win32_verbatim_prefix(Path::new(r"\\?\C:\Games\Yomori.exe")),
            PathBuf::from(r"C:\Games\Yomori.exe")
        );
        assert_eq!(
            strip_win32_verbatim_prefix(Path::new(r"\\?\UNC\server\share\app.exe")),
            PathBuf::from(r"\\server\share\app.exe")
        );
        assert_eq!(quote_windows_arg("simple"), "simple");
        assert_eq!(quote_windows_arg("with space"), "\"with space\"");
        assert_eq!(quote_windows_arg(r#"a"b"#), r#""a\"b""#);
    }

    #[test]
    fn update_visibility_is_atomic_on_invalid_theme_or_pet() {
        let mut state = HudState::new("http://127.0.0.1:23150/mcp/".into(), None, true, false);
        state.corner = Corner::BottomLeft;
        state.theme = ThemeId::Amber;
        state.auto_theme = false;
        let orig_pet = state.pet.clone();

        // Valid corner + invalid theme must fail without modifying corner
        let err = state
            .update_visibility(
                Some(false),
                Some(true),
                None,
                Some("top_right"),
                Some(120),
                Some("invalid_theme"),
                None,
                None,
                None,
            )
            .unwrap_err();
        assert!(err.contains("theme") || err.contains("invalid_theme"));
        assert_eq!(state.corner, Corner::BottomLeft);
        assert_eq!(state.theme, ThemeId::Amber);
        assert!(state.visible);
        assert!(!state.click_through);

        // Valid corner + valid theme + unknown pet must fail without mutating any field
        let err = state
            .update_visibility(
                None,
                None,
                None,
                Some("top_left"),
                None,
                Some("jade"),
                Some("custom:nonexistent_pet_xyz"),
                None,
                None,
            )
            .unwrap_err();
        assert!(err.contains("unknown pet"));
        assert_eq!(state.corner, Corner::BottomLeft);
        assert_eq!(state.theme, ThemeId::Amber);
        assert_eq!(state.pet, orig_pet);
    }

    #[test]
    fn clear_single_card_clears_or_switches_sticky_bubble() {
        let mut state = HudState::new("http://127.0.0.1:23150/mcp/".into(), None, true, false);
        state
            .upsert_card(
                Some("yomori"),
                Some("Yomori"),
                Some("执行崩铁日常"),
                None,
                Some("running"),
                Some(Some(40)),
            )
            .unwrap();
        state
            .upsert_card(
                Some("ww"),
                Some("鸣潮"),
                Some("连接失败"),
                None,
                Some("error"),
                None,
            )
            .unwrap();
        assert_eq!(state.bubble_agent.as_deref(), Some("ww"));
        assert!(state.bubble_text.contains("连接失败"));
        assert_eq!(state.bubble_expires_at_ms, 0);

        // Removing the active bubble owner switches the bubble to the remaining card.
        assert_eq!(state.clear_cards(Some("ww")).unwrap(), 1);
        assert_eq!(state.bubble_agent.as_deref(), Some("yomori"));
        assert!(state.bubble_text.contains("执行崩铁日常"));

        // Removing the last card clears the sticky bubble so idle chatter can resume.
        assert_eq!(state.clear_cards(Some("yomori")).unwrap(), 1);
        assert!(state.cards.is_empty());
        assert!(state.bubble_text.is_empty());
        assert_eq!(state.bubble_agent, None);
    }
}

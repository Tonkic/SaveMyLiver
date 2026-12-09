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
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const DEFAULT_PORT: u16 = 23150;
pub const DEFAULT_OPACITY: u8 = 228;
pub const MIN_OPACITY: u8 = 80;
pub const MAX_CARDS: usize = 16;

pub type SharedState = Arc<Mutex<HudState>>;
pub type UiNotifier = Arc<dyn Fn() + Send + Sync>;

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
            AgentStatus::Idle => "待机",
            AgentStatus::Thinking => "思考中",
            AgentStatus::Running => "执行中",
            AgentStatus::Waiting => "等待中",
            AgentStatus::Done => "已完成",
            AgentStatus::Error => "异常",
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
    pub presets: BTreeMap<String, LaunchPreset>,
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
    pub click_through: bool,
    pub collapsed: bool,
    pub corner: Corner,
    pub opacity: u8,
    pub capture_excluded: bool,
    pub listen_url: String,
    pub cards: Vec<AgentCard>,
    pub config_path: Option<String>,
    pub config_error: Option<String>,
    pub presets: Vec<PresetSummary>,
}

#[derive(Debug)]
pub struct HudState {
    pub visible: bool,
    pub click_through: bool,
    pub collapsed: bool,
    pub corner: Corner,
    pub opacity: u8,
    pub capture_excluded: bool,
    pub listen_url: String,
    pub cards: BTreeMap<String, AgentCard>,
    pub explicit_config: Option<PathBuf>,
    pub loaded_config_path: Option<PathBuf>,
    pub last_config_error: Option<String>,
    pub presets: BTreeMap<String, LaunchPreset>,
}

impl HudState {
    pub fn new(
        listen_url: String,
        explicit_config: Option<PathBuf>,
        start_visible: bool,
        start_click_through: bool,
    ) -> Self {
        let mut state = Self {
            visible: start_visible,
            click_through: start_click_through,
            collapsed: false,
            corner: Corner::TopRight,
            opacity: DEFAULT_OPACITY,
            capture_excluded: false,
            listen_url,
            cards: BTreeMap::new(),
            explicit_config,
            loaded_config_path: None,
            last_config_error: None,
            presets: BTreeMap::new(),
        };
        state.reload_presets();
        state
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
        let key = normalize_agent_key(agent.unwrap_or("default")).unwrap_or_else(|| "default".to_string());

        let parsed_status = match status {
            Some(raw) if !raw.trim().is_empty() => Some(AgentStatus::parse(raw)?),
            _ => None,
        };

        let now = now_epoch_ms();
        let existing = self.cards.get(&key).cloned();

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
            updated_at_ms: now,
        });

        let next_progress = match progress {
            Some(Some(val)) => Some(val.clamp(0, 100) as u8),
            Some(None) => None,
            None => prev.progress,
        };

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
            status: parsed_status.unwrap_or(prev.status),
            progress: next_progress,
            updated_at_ms: now,
        };

        self.cards.insert(key, card.clone());
        Ok(card)
    }

    pub fn clear_cards(&mut self, agent: Option<&str>) -> Result<usize, String> {
        match agent {
            None | Some("") => {
                let count = self.cards.len();
                self.cards.clear();
                Ok(count)
            }
            Some(raw) => {
                let Some(key) = normalize_agent_key(raw) else {
                    return Err(
                        "invalid 'agent' identifier (normalized to empty); omit or pass '' to clear all cards"
                            .to_string(),
                    );
                };
                Ok(usize::from(self.cards.remove(&key).is_some()))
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
    ) -> Result<(), String> {
        if let Some(raw_corner) = corner {
            if !raw_corner.trim().is_empty() {
                self.corner = Corner::parse(raw_corner)?;
            }
        }
        if let Some(v) = visible {
            self.visible = v;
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

    pub fn snapshot(&self) -> HudSnapshot {
        let mut cards: Vec<AgentCard> = self.cards.values().cloned().collect();
        cards.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then_with(|| a.agent.cmp(&b.agent))
        });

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

        HudSnapshot {
            visible: self.visible,
            click_through: self.click_through,
            collapsed: self.collapsed,
            corner: self.corner,
            opacity: self.opacity,
            capture_excluded: self.capture_excluded,
            listen_url: self.listen_url.clone(),
            cards,
            config_path: self
                .loaded_config_path
                .as_ref()
                .map(|p| p.display().to_string()),
            config_error: self.last_config_error.clone(),
            presets,
        }
    }

    pub fn reload_presets(&mut self) {
        let path = resolve_config_path(self.explicit_config.as_deref());
        let Some(cfg_path) = path else {
            self.loaded_config_path = None;
            self.last_config_error = None;
            self.presets.clear();
            return;
        };

        self.loaded_config_path = Some(cfg_path.clone());
        match fs::read_to_string(&cfg_path) {
            Ok(raw) => match serde_json::from_str::<CompanionConfigFile>(&raw) {
                Ok(parsed) => {
                    self.presets = parsed.presets;
                    self.last_config_error = None;
                }
                Err(err) => {
                    self.presets.clear();
                    self.last_config_error = Some(format!(
                        "failed to parse {}: {err}",
                        cfg_path.display()
                    ));
                }
            },
            Err(err) => {
                self.presets.clear();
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

    let mut child = cmd
        .spawn()
        .map_err(|err| format!("failed to launch preset '{}': {err}", prepared.name))?;
    let pid = child.id();

    // Reap detached children on Unix so headless mode never accumulates zombies.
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
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside_exe = dir.join("companion.json");
            if beside_exe.is_file() {
                return Some(beside_exe);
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

fn sanitize_single_line(raw: &str, max_chars: usize) -> String {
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

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn upsert_clear_and_clamp_work() {
        let mut state = HudState::new("http://127.0.0.1:23150/mcp/".into(), None, true, false);
        assert!(!state.click_through);
        assert!(!state.collapsed);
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

        // Partial update preserves existing title & thought, and None progress clears bar
        let c1_partial = state
            .upsert_card(Some("codex"), None, None, Some("等待结算"), Some("done"), Some(None))
            .expect("partial update");
        assert_eq!(c1_partial.title, "刷每日任务");
        assert_eq!(c1_partial.thought, "正在识别委托按钮");
        assert_eq!(c1_partial.next_action, "等待结算");
        assert_eq!(c1_partial.status, AgentStatus::Done);
        assert_eq!(c1_partial.progress, None);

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
        assert_eq!(state.cards.len(), 2);

        state
            .update_visibility(Some(false), Some(true), Some(true), Some("bottom_right"), Some(10))
            .expect("visibility");
        assert!(!state.visible);
        assert!(state.click_through);
        assert!(state.collapsed);
        assert_eq!(state.corner, Corner::BottomRight);
        assert_eq!(state.opacity, MIN_OPACITY);

        assert_eq!(state.clear_cards(Some("codex")).unwrap(), 1);
        assert_eq!(state.cards.len(), 1);

        // Agent names with extra internal spaces normalize identically across upsert and clear
        state
            .upsert_card(Some("my   agent"), Some("spaced"), None, None, None, None)
            .expect("upsert spaced agent");
        assert!(state.cards.contains_key("my agent"));
        assert_eq!(state.clear_cards(Some("my   agent")).unwrap(), 1);
        assert!(!state.cards.contains_key("my agent"));

        // Non-empty strings that normalize to empty (e.g. NUL or spaces) are rejected rather than wiping all cards
        assert!(state.clear_cards(Some("\0")).is_err());
        assert!(state.clear_cards(Some("   ")).is_err());
        assert_eq!(state.cards.len(), 1);

        assert_eq!(state.clear_cards(Some("")).unwrap(), 1);
        assert!(state.cards.is_empty());
    }

    #[test]
    fn preset_allowlist_blocks_unknown_and_probes_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind probe listener");
        let port = listener.local_addr().unwrap().port();

        let dir = env::temp_dir().join(format!("savemyliver_hud_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let dummy_exe = dir.join("dummy_yomori.exe");
        let dummy_bat = dir.join("dummy_script.bat");
        fs::write(&dummy_exe, b"placeholder").expect("write dummy exe");
        fs::write(&dummy_bat, b"@echo off\r\n").expect("write dummy bat");
        let cfg_path = dir.join("companion.json");
        let json = format!(
            r#"{{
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

        // Relative exe is resolved identically by snapshot() and prepare_launch()
        let snap = state.snapshot();
        let yomori_summary = snap.presets.iter().find(|p| p.name == "yomori").unwrap();
        assert!(yomori_summary.exe_exists);
        let prepared = state.prepare_launch("yomori").expect("prepare relative exe");
        assert!(prepared.exe.is_absolute());
        assert_eq!(prepared.exe, fs::canonicalize(&dummy_exe).unwrap());

        // Batch files are rejected on Windows so cmd.exe is never invoked implicitly
        #[cfg(windows)]
        {
            let err = state.prepare_launch("bad_bat").unwrap_err();
            assert!(err.contains(".exe"));
        }

        // Unknown preset must be rejected
        let err = state.launch_preset("calc.exe", false).unwrap_err();
        assert!(err.contains("not in the local allowlist"));

        // Non-loopback tcp_probe must be rejected without DNS
        let err = state.launch_preset("bad_probe", false).unwrap_err();
        assert!(err.contains("loopback"));

        // Open loopback listener should report already_running without spawning
        let outcome = state.launch_preset("yomori", false).expect("probe hit");
        assert!(outcome.already_running);
        assert!(!outcome.launched);

        drop(listener);
        let _ = fs::remove_file(&dummy_exe);
        let _ = fs::remove_file(&dummy_bat);
        let _ = fs::remove_file(&cfg_path);
        let _ = fs::remove_dir(&dir);
    }
}

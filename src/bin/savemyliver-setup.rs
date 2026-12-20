//! Standalone Windows setup wizard and CLI launcher for SaveMyLiver.
//! Carries the installer ZIP, its SHA-256 and a footer (`SMLZIP01`).

#[cfg(any(windows, test))]
use std::ffi::OsString;

#[cfg(any(windows, test))]
const YOMORI_VERSION: &str = "2.6.5";
#[cfg(any(windows, test))]
const YOMORI_SHA256: &str = "9ddff66f2d38a7d544a40f6b5955eef31fcb406a41265ec235aa8e5842875d4d";
#[cfg(any(windows, test))]
const YOMORI_GITEE_URL: &str =
    "https://gitee.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip";
#[cfg(any(windows, test))]
const YOMORI_GITHUB_URL: &str =
    "https://github.com/AITNR/Yomori/releases/download/v2.6.5/Yomori-winui3-2.6.5-x64.zip";
#[cfg(any(windows, test))]
const YOMORI_EXPECTED_BYTES: u64 = 83_190_952;

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MirrorId {
    Gitee,
    Github,
}

#[cfg(any(windows, test))]
impl MirrorId {
    #[cfg(windows)]
    fn label(self) -> &'static str {
        match self {
            Self::Gitee => "Gitee 国内镜像",
            Self::Github => "GitHub 官方源",
        }
    }

    #[cfg(windows)]
    fn short_name(self) -> &'static str {
        match self {
            Self::Gitee => "Gitee",
            Self::Github => "GitHub",
        }
    }

    fn url(self) -> &'static str {
        match self {
            Self::Gitee => YOMORI_GITEE_URL,
            Self::Github => YOMORI_GITHUB_URL,
        }
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MirrorChoice {
    Auto,
    Gitee,
    Github,
    Local,
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum ProbeState {
    Pending,
    Ready(u64),
    Failed(String),
}

#[cfg(any(windows, test))]
impl ProbeState {
    fn failure_reason(&self) -> Option<&str> {
        match self {
            Self::Failed(reason) => Some(reason.as_str()),
            _ => None,
        }
    }
}

#[cfg(any(windows, test))]
fn is_zip_header(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[..4] == b"PK\x03\x04"
}

#[cfg(any(windows, test))]
fn ordered_mirrors(choice: MirrorChoice, gitee: &ProbeState, github: &ProbeState) -> Vec<MirrorId> {
    match choice {
        MirrorChoice::Local => Vec::new(),
        MirrorChoice::Gitee => vec![MirrorId::Gitee, MirrorId::Github],
        MirrorChoice::Github => vec![MirrorId::Github, MirrorId::Gitee],
        MirrorChoice::Auto => match (gitee, github) {
            (ProbeState::Ready(g), ProbeState::Ready(h)) => {
                if g <= h {
                    vec![MirrorId::Gitee, MirrorId::Github]
                } else {
                    vec![MirrorId::Github, MirrorId::Gitee]
                }
            }
            (ProbeState::Ready(_), _) => vec![MirrorId::Gitee, MirrorId::Github],
            (_, ProbeState::Ready(_)) => vec![MirrorId::Github, MirrorId::Gitee],
            _ => vec![MirrorId::Gitee, MirrorId::Github],
        },
    }
}

#[cfg(any(windows, test))]
fn should_use_gui(args: &[OsString]) -> bool {
    args.is_empty() || (args.len() == 1 && args[0] == "--gui")
}

#[cfg(any(windows, test))]
fn normalize_win_path(raw: &str) -> String {
    let replaced = raw.trim().replace('/', "\\");
    let trimmed = replaced.trim_end_matches('\\');
    if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        format!("{trimmed}\\")
    } else {
        trimmed.to_string()
    }
}

#[cfg(any(windows, test))]
fn validate_install_dir(raw: &str, blocked_roots: &[String]) -> Result<String, String> {
    let normalized = normalize_win_path(raw);
    let bytes = normalized.as_bytes();
    if bytes.len() < 4 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return Err("请输入本机磁盘上的专用安装文件夹，例如 C:\\Users\\...\\SaveMyLiver".into());
    }
    if normalized
        .split('\\')
        .any(|segment| segment == ".." || segment.contains('*') || segment.contains('?'))
    {
        return Err("安装路径不能包含上级目录跳转（..）或通配符".into());
    }
    let lowered = normalized.to_ascii_lowercase();
    for root in blocked_roots {
        let root_norm = normalize_win_path(root).to_ascii_lowercase();
        if !root_norm.is_empty() && lowered == root_norm {
            return Err("请使用独立的子目录安装，不要直接安装到系统或用户根目录".into());
        }
    }
    Ok(normalized)
}

#[cfg(any(windows, test))]
fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else if bytes as f64 >= KIB {
        format!("{:.0} KB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(any(windows, test))]
fn format_speed(bps: f64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const KIB: f64 = 1024.0;
    if bps >= MIB {
        format!("{:.1} MB/s", bps / MIB)
    } else if bps >= KIB {
        format!("{:.0} KB/s", bps / KIB)
    } else {
        format!("{bps:.0} B/s")
    }
}

#[cfg(windows)]
mod win_setup {
    use super::*;
    use anyhow::{Context, Result, anyhow, bail, ensure};
    use eframe::egui::{self, Color32, RichText, Stroke, Ui, vec2};
    use egui_phosphor::regular as icon;
    use reqwest::blocking::Client;
    use sha2::{Digest, Sha256};
    use std::{
        env,
        fs::{self, File},
        io::{Cursor, Read, Seek, SeekFrom, Write},
        os::windows::process::CommandExt,
        path::{Path, PathBuf},
        process::{Command, ExitCode},
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Receiver, Sender},
        },
        thread,
        time::{Duration, Instant},
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const INK: Color32 = Color32::from_gray(19);
    const MUTED: Color32 = Color32::from_gray(101);
    const CANVAS: Color32 = Color32::from_rgb(245, 247, 250);
    const BORDER: Color32 = Color32::from_rgb(228, 232, 240);
    const SURFACE: Color32 = Color32::from_rgb(241, 243, 246);
    const BLUE: Color32 = Color32::from_rgb(37, 94, 193);
    const BLUE_BG: Color32 = Color32::from_rgb(234, 242, 255);
    const GREEN: Color32 = Color32::from_rgb(21, 128, 68);
    const GREEN_BG: Color32 = Color32::from_rgb(233, 249, 240);
    const AMBER: Color32 = Color32::from_rgb(168, 74, 14);
    const AMBER_BG: Color32 = Color32::from_rgb(255, 243, 230);
    const DANGER: Color32 = Color32::from_rgb(180, 35, 24);
    const DANGER_BG: Color32 = Color32::from_rgb(254, 238, 236);

    struct Payload {
        _temp: Option<tempfile::TempDir>,
        root: PathBuf,
        version: String,
    }

    impl Payload {
        fn load() -> Result<Self> {
            let exe = env::current_exe()?;
            let mut file = File::open(&exe)?;
            let file_len = file.metadata()?.len();
            let mut footer = [0; 48];
            let has_footer = if file_len >= 48 {
                file.seek(SeekFrom::End(-48))?;
                file.read_exact(&mut footer)?;
                &footer[40..] == b"SMLZIP01"
            } else {
                false
            };

            let (temp, root) = if has_footer {
                let len = u64::from_le_bytes(footer[..8].try_into()?);
                ensure!(
                    (1..=256 * 1024 * 1024).contains(&len) && len + 48 <= file_len,
                    "安装包载荷大小异常"
                );
                file.seek(SeekFrom::End(-48 - len as i64))?;
                let mut bytes = vec![0; len as usize];
                file.read_exact(&mut bytes)?;
                ensure!(
                    Sha256::digest(&bytes)[..] == footer[8..40],
                    "安装包内置校验和失败，请重新核对下载文件"
                );
                let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
                let dir = tempfile::tempdir()?;
                let root = dir.path().to_path_buf();
                fs::create_dir(root.join("tools"))?;
                for name in [
                    "installer-manifest.json",
                    "tools/install-windows.ps1",
                    "Uninstall-SaveMyLiver.cmd",
                    "SaveMyLiver-windows-x64-portable.zip",
                ] {
                    let expected = format!("SaveMyLiver-windows-x64-installer/{name}");
                    let index = zip
                        .file_names()
                        .position(|path| path.replace('\\', "/") == expected)
                        .context("安装包缺少必要组件")?;
                    let mut entry = zip.by_index(index)?;
                    let mut output = File::create_new(root.join(name))?;
                    std::io::copy(&mut entry, &mut output)?;
                }
                (Some(dir), root)
            } else {
                let parent = exe
                    .parent()
                    .context("无法定位安装程序所在目录")?
                    .to_path_buf();
                (None, parent)
            };

            let script = root.join("tools/install-windows.ps1");
            ensure!(
                script.is_file(),
                "缺少安装脚本载荷（tools/install-windows.ps1）"
            );

            let version = fs::read_to_string(root.join("installer-manifest.json"))
                .ok()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .and_then(|val| val["version"].as_str().map(ToOwned::to_owned))
                .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());

            Ok(Self {
                _temp: temp,
                root,
                version,
            })
        }

        fn script_path(&self) -> PathBuf {
            self.root.join("tools/install-windows.ps1")
        }
    }

    fn powershell_path() -> Result<PathBuf> {
        Ok(
            PathBuf::from(env::var_os("SystemRoot").context("缺少 SystemRoot 环境变量")?)
                .join("System32/WindowsPowerShell/v1.0/powershell.exe"),
        )
    }

    pub fn run_cli(args: &[OsString]) -> Result<ExitCode> {
        let payload = Payload::load()?;
        let shell = powershell_path()?;
        let status = Command::new(shell)
            .env_remove("PSModulePath")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(payload.script_path())
            .args(args)
            .status()?;
        Ok(ExitCode::from(if status.success() { 0 } else { 1 }))
    }

    fn detach_own_console() {
        unsafe {
            use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
            if GetConsoleProcessList(&mut [0; 2]) == 1 {
                let _ = FreeConsole();
            }
        }
    }

    fn blocked_install_roots() -> Vec<String> {
        ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "SystemRoot"]
            .iter()
            .filter_map(|k| env::var(k).ok())
            .collect()
    }

    fn default_install_dir() -> String {
        env::var("LOCALAPPDATA")
            .map(|local| {
                PathBuf::from(local)
                    .join("SaveMyLiver")
                    .display()
                    .to_string()
            })
            .unwrap_or_else(|_| "C:\\SaveMyLiver".to_string())
    }

    fn yomori_install_dir() -> PathBuf {
        env::var("LOCALAPPDATA")
            .map(|local| PathBuf::from(local).join("Yomori"))
            .unwrap_or_else(|_| PathBuf::from("C:\\Yomori"))
    }

    fn probe_mirror(mirror: MirrorId) -> ProbeState {
        let client = match Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(8))
            .user_agent("SaveMyLiver-Setup/0.1")
            .build()
        {
            Ok(c) => c,
            Err(e) => return ProbeState::Failed(format!("网络初始化失败: {e}")),
        };
        let started = Instant::now();
        let mut resp = match client
            .get(mirror.url())
            .header(reqwest::header::RANGE, "bytes=0-65535")
            .send()
        {
            Ok(r) => r,
            Err(_) => return ProbeState::Failed("连接超时或不可达".into()),
        };
        if !resp.status().is_success() {
            return ProbeState::Failed(format!("HTTP {}", resp.status().as_u16()));
        }
        let mut buf = vec![0u8; 65_536];
        let mut read = 0usize;
        while read < buf.len() {
            match resp.read(&mut buf[read..]) {
                Ok(0) => break,
                Ok(n) => read += n,
                Err(_) => return ProbeState::Failed("读取测速响应失败".into()),
            }
        }
        if !is_zip_header(&buf[..read]) {
            return ProbeState::Failed("返回的不是有效 ZIP 文件".into());
        }
        ProbeState::Ready(started.elapsed().as_millis() as u64)
    }

    fn verify_file_sha256(
        path: &Path,
        cancel: &AtomicBool,
        on_progress: impl Fn(u64, u64),
    ) -> Result<String> {
        let mut file = File::open(path).with_context(|| format!("无法打开 {}", path.display()))?;
        let total = file.metadata()?.len();
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65_536];
        let mut read_total = 0u64;
        let mut first = true;
        let mut last_emit = Instant::now();
        loop {
            if cancel.load(Ordering::Relaxed) {
                bail!("已取消安装");
            }
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if first {
                ensure!(is_zip_header(&buf[..n]), "本地文件不是有效的 ZIP 压缩包");
                first = false;
            }
            hasher.update(&buf[..n]);
            read_total += n as u64;
            if last_emit.elapsed() >= Duration::from_millis(80) {
                on_progress(read_total, total);
                last_emit = Instant::now();
            }
        }
        on_progress(read_total, total);
        let hex = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        Ok(hex)
    }

    fn download_yomori_from_mirror(
        mirror: MirrorId,
        dest: &Path,
        cancel: &AtomicBool,
        tx: &Sender<InstallEvent>,
        ctx: &egui::Context,
    ) -> Result<()> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .timeout(Duration::from_secs(600))
            .user_agent("SaveMyLiver-Setup/0.1")
            .build()?;
        let mut resp = client
            .get(mirror.url())
            .send()
            .with_context(|| format!("{} 连接失败", mirror.short_name()))?;
        ensure!(
            resp.status().is_success(),
            "{} 返回异常状态码 HTTP {}",
            mirror.short_name(),
            resp.status().as_u16()
        );
        let total = resp.content_length().unwrap_or(YOMORI_EXPECTED_BYTES);
        if dest.exists() {
            let _ = fs::remove_file(dest);
        }
        let mut out = File::create(dest)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65_536];
        let mut downloaded = 0u64;
        let mut first = true;
        let started = Instant::now();
        let mut last_emit = Instant::now();

        loop {
            if cancel.load(Ordering::Relaxed) {
                drop(out);
                let _ = fs::remove_file(dest);
                bail!("已取消安装");
            }
            let n = resp.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if first {
                if !is_zip_header(&buf[..n]) {
                    drop(out);
                    let _ = fs::remove_file(dest);
                    bail!("{} 返回的不是有效 ZIP 压缩包", mirror.short_name());
                }
                first = false;
            }
            out.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            downloaded += n as u64;
            if last_emit.elapsed() >= Duration::from_millis(80) {
                let secs = started.elapsed().as_secs_f64().max(0.05);
                let _ = tx.send(InstallEvent::DownloadProgress {
                    mirror,
                    downloaded,
                    total: total.max(downloaded),
                    speed_bps: downloaded as f64 / secs,
                });
                ctx.request_repaint();
                last_emit = Instant::now();
            }
        }
        out.flush()?;
        drop(out);

        let secs = started.elapsed().as_secs_f64().max(0.05);
        let _ = tx.send(InstallEvent::DownloadProgress {
            mirror,
            downloaded,
            total: total.max(downloaded),
            speed_bps: downloaded as f64 / secs,
        });
        ctx.request_repaint();

        let digest = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if digest != YOMORI_SHA256 {
            let _ = fs::remove_file(dest);
            bail!(
                "{} 下载文件 SHA-256 校验不匹配，已自动丢弃",
                mirror.short_name()
            );
        }
        Ok(())
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum WizardStep {
        Location,
        Yomori,
        Installing,
        Done,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum InstallPhase {
        Preparing,
        DownloadingYomori,
        CommittingFiles,
        Finished,
    }

    struct InstallRequest {
        script_path: PathBuf,
        temp_dir: PathBuf,
        install_dir: String,
        create_desktop_shortcut: bool,
        create_start_menu_shortcut: bool,
        install_yomori: bool,
        yomori_already_exists: bool,
        mirror_choice: MirrorChoice,
        local_yomori_zip: String,
        gitee_probe: ProbeState,
        github_probe: ProbeState,
    }

    struct InstallOutcome {
        yomori_status: String,
    }

    enum InstallEvent {
        Phase {
            phase: InstallPhase,
            headline: String,
            detail: String,
            progress: f32,
        },
        DownloadProgress {
            mirror: MirrorId,
            downloaded: u64,
            total: u64,
            speed_bps: f64,
        },
        Notice(String),
        Done {
            result: std::result::Result<InstallOutcome, (String, bool)>,
            cancelled: bool,
        },
    }

    fn run_install_worker(
        req: InstallRequest,
        cancel: Arc<AtomicBool>,
        tx: Sender<InstallEvent>,
        ctx: egui::Context,
    ) {
        let send = |ev: InstallEvent| {
            let _ = tx.send(ev);
            ctx.request_repaint();
        };

        send(InstallEvent::Phase {
            phase: InstallPhase::Preparing,
            headline: "正在准备安装文件…".into(),
            detail: format!("目标目录：{}", req.install_dir),
            progress: 0.08,
        });

        let mut verified_yomori_zip: Option<PathBuf> = None;
        let mut yomori_status = if req.yomori_already_exists {
            format!(
                "已保留本机现有 Yomori（{}）",
                yomori_install_dir().display()
            )
        } else {
            "未安装（可随时重新运行安装程序补充安装）".into()
        };

        if req.install_yomori && !req.yomori_already_exists {
            if req.mirror_choice == MirrorChoice::Local {
                send(InstallEvent::Phase {
                    phase: InstallPhase::DownloadingYomori,
                    headline: "正在校验本地 Yomori 2.6.5 压缩包…".into(),
                    detail: req.local_yomori_zip.clone(),
                    progress: 0.15,
                });
                let local_path = PathBuf::from(req.local_yomori_zip.trim());
                match verify_file_sha256(&local_path, &cancel, |done, total| {
                    let frac = if total > 0 {
                        (done as f32 / total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let _ = tx.send(InstallEvent::Phase {
                        phase: InstallPhase::DownloadingYomori,
                        headline: "正在校验本地 Yomori 2.6.5 压缩包…".into(),
                        detail: format!(
                            "SHA-256 核验进度：{} / {}",
                            format_bytes(done),
                            format_bytes(total)
                        ),
                        progress: 0.15 + frac * 0.50,
                    });
                    ctx.request_repaint();
                }) {
                    Ok(hash) if hash == YOMORI_SHA256 => {
                        verified_yomori_zip = Some(local_path);
                        yomori_status = format!(
                            "已从本地 ZIP 安装 Yomori {YOMORI_VERSION} 到 {}",
                            yomori_install_dir().display()
                        );
                    }
                    Ok(_) => {
                        send(InstallEvent::Done {
                            result: Err((
                                "本地 Yomori ZIP 的 SHA-256 校验不匹配，请确认选择了官方 v2.6.5 WinUI3 绿色版。".into(),
                                true,
                            )),
                            cancelled: false,
                        });
                        return;
                    }
                    Err(e) => {
                        let cancelled = cancel.load(Ordering::Relaxed);
                        send(InstallEvent::Done {
                            result: Err((format!("{e:#}"), true)),
                            cancelled,
                        });
                        return;
                    }
                }
            } else {
                let (gitee_state, github_state) = if req.mirror_choice == MirrorChoice::Auto
                    && req.gitee_probe == ProbeState::Pending
                    && req.github_probe == ProbeState::Pending
                {
                    send(InstallEvent::Phase {
                        phase: InstallPhase::DownloadingYomori,
                        headline: "正在自动测速选择 Gitee / GitHub 更快线路…".into(),
                        detail: "并发测试两条线路的响应速度与文件头".into(),
                        progress: 0.12,
                    });
                    let h1 = thread::spawn(|| probe_mirror(MirrorId::Gitee));
                    let h2 = thread::spawn(|| probe_mirror(MirrorId::Github));
                    (
                        h1.join().unwrap_or(ProbeState::Pending),
                        h2.join().unwrap_or(ProbeState::Pending),
                    )
                } else {
                    (req.gitee_probe.clone(), req.github_probe.clone())
                };

                let mirrors = ordered_mirrors(req.mirror_choice, &gitee_state, &github_state);
                let target_zip = req.temp_dir.join("Yomori-2.6.5-verified.zip");
                let mut errors = Vec::new();
                let mut succeeded_mirror = None;

                for (idx, mirror) in mirrors.iter().copied().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        send(InstallEvent::Done {
                            result: Err(("已取消安装".into(), false)),
                            cancelled: true,
                        });
                        return;
                    }
                    if idx > 0 {
                        send(InstallEvent::Notice(format!(
                            "主线路下载失败，已自动切换到 {} 重试…",
                            mirror.label()
                        )));
                    }
                    send(InstallEvent::Phase {
                        phase: InstallPhase::DownloadingYomori,
                        headline: format!(
                            "正在从 {} 下载 Yomori {YOMORI_VERSION}…",
                            mirror.label()
                        ),
                        detail: "正在建立连接并校验文件头…".into(),
                        progress: 0.16,
                    });
                    match download_yomori_from_mirror(mirror, &target_zip, &cancel, &tx, &ctx) {
                        Ok(()) => {
                            succeeded_mirror = Some(mirror);
                            break;
                        }
                        Err(e) => {
                            if cancel.load(Ordering::Relaxed) {
                                send(InstallEvent::Done {
                                    result: Err(("已取消安装".into(), false)),
                                    cancelled: true,
                                });
                                return;
                            }
                            errors.push(format!("{}: {e:#}", mirror.short_name()));
                        }
                    }
                }

                if let Some(mirror) = succeeded_mirror {
                    verified_yomori_zip = Some(target_zip);
                    yomori_status = format!(
                        "已通过 {} 安装 Yomori {YOMORI_VERSION} 到 {}",
                        mirror.short_name(),
                        yomori_install_dir().display()
                    );
                } else {
                    send(InstallEvent::Done {
                        result: Err((
                            format!(
                                "下载 Yomori {YOMORI_VERSION} 失败（已尝试 Gitee 与 GitHub）：\n{}",
                                errors.join("\n")
                            ),
                            true,
                        )),
                        cancelled: false,
                    });
                    return;
                }
            }
        }

        if cancel.load(Ordering::Relaxed) {
            send(InstallEvent::Done {
                result: Err(("已取消安装".into(), false)),
                cancelled: true,
            });
            return;
        }

        send(InstallEvent::Phase {
            phase: InstallPhase::CommittingFiles,
            headline: "正在写入程序文件、创建快捷方式并注册本机服务…".into(),
            detail: "文件写入过程支持原子替换与异常回滚，请稍候".into(),
            progress: 0.80,
        });

        let shell = match powershell_path() {
            Ok(s) => s,
            Err(e) => {
                send(InstallEvent::Done {
                    result: Err((format!("{e:#}"), false)),
                    cancelled: false,
                });
                return;
            }
        };

        let mut cmd = Command::new(shell);
        cmd.creation_flags(CREATE_NO_WINDOW)
            .env_remove("PSModulePath")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&req.script_path)
            .args(["-NonInteractive", "-InstallDir"])
            .arg(&req.install_dir);
        if !req.create_desktop_shortcut {
            cmd.arg("-NoDesktopShortcut");
        }
        if !req.create_start_menu_shortcut {
            cmd.arg("-NoStartMenuShortcut");
        }
        if let Some(zip_path) = &verified_yomori_zip {
            cmd.arg("-InstallYomori")
                .arg("-YomoriPackage")
                .arg(zip_path);
        }

        let output = match cmd.output() {
            Ok(out) => out,
            Err(e) => {
                send(InstallEvent::Done {
                    result: Err((format!("无法启动安装脚本：{e}"), false)),
                    cancelled: false,
                });
                return;
            }
        };

        if let Some(zip_path) = &verified_yomori_zip
            && zip_path.starts_with(&req.temp_dir)
        {
            let _ = fs::remove_file(zip_path);
        }

        if output.status.success() {
            send(InstallEvent::Phase {
                phase: InstallPhase::Finished,
                headline: "安装已完成".into(),
                detail: format!("已安装到 {}", req.install_dir),
                progress: 1.0,
            });
            send(InstallEvent::Done {
                result: Ok(InstallOutcome { yomori_status }),
                cancelled: false,
            });
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let msg = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                format!(
                    "安装脚本退出异常（代码 {}）",
                    output.status.code().unwrap_or(1)
                )
            };
            send(InstallEvent::Done {
                result: Err((msg, false)),
                cancelled: false,
            });
        }
    }

    fn app_icon() -> Arc<egui::IconData> {
        eframe::icon_data::from_png_bytes(include_bytes!("../../docs/assets/savemyliver-icon.png"))
            .expect("embedded SaveMyLiver icon")
            .into()
    }

    fn load_avatar_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let img = image::load_from_memory(include_bytes!("../../docs/assets/savemyliver-icon.png"))
            .ok()?
            .to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        Some(ctx.load_texture("sml-setup-icon", color_image, egui::TextureOptions::LINEAR))
    }

    fn configure_theme(ctx: &egui::Context) {
        let mut fonts = egui::FontDefinitions::default();
        if let Some(data) = ["msyh.ttc", "simhei.ttf", "simsun.ttc"]
            .iter()
            .find_map(|n| {
                fs::read(PathBuf::from(env::var_os("WINDIR")?).join("Fonts").join(n)).ok()
            })
        {
            fonts
                .font_data
                .insert("zh".into(), egui::FontData::from_owned(data).into());
            for family in fonts.families.values_mut() {
                family.push("zh".into());
            }
        }
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        ctx.set_fonts(fonts);

        let mut style = (*ctx.style()).clone();
        let v = &mut style.visuals;
        *v = egui::Visuals::light();
        v.panel_fill = CANVAS;
        v.window_fill = Color32::WHITE;
        v.extreme_bg_color = SURFACE;
        v.selection.bg_fill = BLUE_BG;
        v.selection.stroke = Stroke::new(1.0, BLUE);
        v.hyperlink_color = BLUE;

        let w = &mut v.widgets;
        for (state, shade) in [
            (&mut w.noninteractive, 255),
            (&mut w.inactive, 241),
            (&mut w.hovered, 231),
            (&mut w.active, 220),
            (&mut w.open, 232),
        ] {
            state.weak_bg_fill = Color32::from_gray(shade);
            state.bg_fill = state.weak_bg_fill;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.4, INK);
            state.corner_radius = 10.into();
            state.expansion = 0.0;
        }
        w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        style.spacing.item_spacing = vec2(8.0, 10.0);
        style.spacing.button_padding = vec2(14.0, 7.0);
        style.spacing.interact_size.y = 34.0;
        for f in style.text_styles.values_mut() {
            f.size += 2.5;
        }
        ctx.set_theme(egui::Theme::Light);
        ctx.set_style_of(egui::Theme::Light, style);
    }

    fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
        egui::Frame::new()
            .fill(Color32::WHITE)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(14)
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                body(ui);
            });
    }

    fn badge(ui: &mut Ui, text: &str, fill: Color32, ink: Color32) {
        egui::Frame::new()
            .fill(fill)
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(8, 3))
            .show(ui, |ui| {
                ui.label(RichText::new(text).size(13.0).color(ink));
            });
    }

    fn primary_btn(text: impl Into<String>) -> egui::Button<'static> {
        egui::Button::new(RichText::new(text.into()).color(Color32::WHITE))
            .fill(INK)
            .min_size(vec2(96.0, 36.0))
            .corner_radius(10)
    }

    fn secondary_btn(text: impl Into<String>) -> egui::Button<'static> {
        egui::Button::new(RichText::new(text.into()).color(INK))
            .fill(SURFACE)
            .stroke(Stroke::new(1.0, BORDER))
            .min_size(vec2(88.0, 36.0))
            .corner_radius(10)
    }

    struct SetupWizard {
        payload: Payload,
        avatar: Option<egui::TextureHandle>,
        step: WizardStep,
        install_dir: String,
        blocked_roots: Vec<String>,
        create_desktop_shortcut: bool,
        create_start_menu_shortcut: bool,
        yomori_already_exists: bool,
        install_yomori: bool,
        mirror_choice: MirrorChoice,
        local_yomori_zip: String,
        gitee_probe: ProbeState,
        github_probe: ProbeState,
        probe_rx: Option<Receiver<(MirrorId, ProbeState)>>,
        phase: InstallPhase,
        progress: f32,
        headline: String,
        detail: String,
        notice: Option<String>,
        install_rx: Option<Receiver<InstallEvent>>,
        cancel_flag: Arc<AtomicBool>,
        outcome: Option<std::result::Result<InstallOutcome, (String, bool)>>,
        launch_after_finish: bool,
    }

    impl SetupWizard {
        fn new(ctx: &egui::Context, payload: Payload) -> Self {
            let yomori_dir = yomori_install_dir();
            let yomori_already_exists =
                yomori_dir.join("Yomori.exe").is_file() || yomori_dir.exists();
            let mut app = Self {
                payload,
                avatar: load_avatar_texture(ctx),
                step: WizardStep::Location,
                install_dir: default_install_dir(),
                blocked_roots: blocked_install_roots(),
                create_desktop_shortcut: true,
                create_start_menu_shortcut: true,
                yomori_already_exists,
                install_yomori: !yomori_already_exists,
                mirror_choice: MirrorChoice::Auto,
                local_yomori_zip: String::new(),
                gitee_probe: ProbeState::Pending,
                github_probe: ProbeState::Pending,
                probe_rx: None,
                phase: InstallPhase::Preparing,
                progress: 0.0,
                headline: String::new(),
                detail: String::new(),
                notice: None,
                install_rx: None,
                cancel_flag: Arc::new(AtomicBool::new(false)),
                outcome: None,
                launch_after_finish: true,
            };
            if !yomori_already_exists {
                app.start_mirror_probe(ctx);
            }
            app
        }

        fn start_mirror_probe(&mut self, ctx: &egui::Context) {
            self.gitee_probe = ProbeState::Pending;
            self.github_probe = ProbeState::Pending;
            let (tx, rx) = mpsc::channel();
            self.probe_rx = Some(rx);
            for mirror in [MirrorId::Gitee, MirrorId::Github] {
                let tx_i = tx.clone();
                let ctx_i = ctx.clone();
                thread::spawn(move || {
                    let result = probe_mirror(mirror);
                    let _ = tx_i.send((mirror, result));
                    ctx_i.request_repaint();
                });
            }
        }

        fn start_install(&mut self, ctx: &egui::Context, normalized_dir: String) {
            self.install_dir = normalized_dir.clone();
            self.step = WizardStep::Installing;
            self.phase = InstallPhase::Preparing;
            self.progress = 0.05;
            self.headline = "正在准备安装…".into();
            self.detail = format!("目标目录：{normalized_dir}");
            self.notice = None;
            self.outcome = None;
            self.cancel_flag = Arc::new(AtomicBool::new(false));

            let (tx, rx) = mpsc::channel();
            self.install_rx = Some(rx);

            let req = InstallRequest {
                script_path: self.payload.script_path(),
                temp_dir: self.payload.root.clone(),
                install_dir: normalized_dir,
                create_desktop_shortcut: self.create_desktop_shortcut,
                create_start_menu_shortcut: self.create_start_menu_shortcut,
                install_yomori: self.install_yomori && !self.yomori_already_exists,
                yomori_already_exists: self.yomori_already_exists,
                mirror_choice: self.mirror_choice,
                local_yomori_zip: self.local_yomori_zip.clone(),
                gitee_probe: self.gitee_probe.clone(),
                github_probe: self.github_probe.clone(),
            };
            let cancel = self.cancel_flag.clone();
            let ctx_i = ctx.clone();
            thread::spawn(move || run_install_worker(req, cancel, tx, ctx_i));
        }

        fn poll_channels(&mut self) {
            if let Some(rx) = &self.probe_rx {
                while let Ok((mirror, state)) = rx.try_recv() {
                    match mirror {
                        MirrorId::Gitee => self.gitee_probe = state,
                        MirrorId::Github => self.github_probe = state,
                    }
                }
            }
            let mut finished = false;
            if let Some(rx) = &self.install_rx {
                while let Ok(ev) = rx.try_recv() {
                    match ev {
                        InstallEvent::Phase {
                            phase,
                            headline,
                            detail,
                            progress,
                        } => {
                            self.phase = phase;
                            self.headline = headline;
                            self.detail = detail;
                            self.progress = progress;
                        }
                        InstallEvent::DownloadProgress {
                            mirror,
                            downloaded,
                            total,
                            speed_bps,
                        } => {
                            let frac = if total > 0 {
                                (downloaded as f32 / total as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            self.phase = InstallPhase::DownloadingYomori;
                            self.progress = 0.16 + frac * 0.60;
                            self.headline =
                                format!("正在从 {} 下载 Yomori {YOMORI_VERSION}…", mirror.label());
                            self.detail = format!(
                                "{} / {}（{:.0}%） · {}",
                                format_bytes(downloaded),
                                format_bytes(total),
                                frac * 100.0,
                                format_speed(speed_bps)
                            );
                        }
                        InstallEvent::Notice(msg) => self.notice = Some(msg),
                        InstallEvent::Done { result, cancelled } => {
                            finished = true;
                            if cancelled {
                                self.step = WizardStep::Yomori;
                                self.notice =
                                    Some("已取消本次下载与安装，尚未修改目标目录。".into());
                            } else {
                                self.outcome = Some(result);
                                self.step = WizardStep::Done;
                            }
                        }
                    }
                }
            }
            if finished {
                self.install_rx = None;
            }
        }

        fn render_header(&self, ui: &mut Ui) {
            ui.horizontal(|ui| {
                if let Some(tex) = &self.avatar {
                    ui.add(
                        egui::Image::from_texture(tex)
                            .fit_to_exact_size(vec2(38.0, 38.0))
                            .corner_radius(10),
                    );
                }
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("护肝酱 · SaveMyLiver 安装向导")
                                .size(19.0)
                                .strong()
                                .color(INK),
                        );
                        badge(ui, &format!("v{}", self.payload.version), BLUE_BG, BLUE);
                    });
                    ui.label(
                        RichText::new("通用游戏 Agent 框架 · 当前用户级安装（无需管理员权限）")
                            .size(13.5)
                            .color(MUTED),
                    );
                });
            });

            ui.add_space(10.0);
            let steps = [
                (WizardStep::Location, "1. 安装位置"),
                (WizardStep::Yomori, "2. Yomori 主控"),
                (WizardStep::Installing, "3. 正在安装"),
                (WizardStep::Done, "4. 完成"),
            ];
            ui.horizontal(|ui| {
                for (idx, (step, label)) in steps.iter().enumerate() {
                    let current = self.step == *step;
                    let completed = (*step as usize) < (self.step as usize);
                    let (fill, ink) = if current {
                        (INK, Color32::WHITE)
                    } else if completed {
                        (GREEN_BG, GREEN)
                    } else {
                        (SURFACE, MUTED)
                    };
                    let text = if completed {
                        format!("{} {label}", icon::CHECK)
                    } else {
                        (*label).to_string()
                    };
                    badge(ui, &text, fill, ink);
                    if idx + 1 < steps.len() {
                        ui.label(RichText::new(icon::CARET_RIGHT).size(13.0).color(MUTED));
                    }
                }
            });
        }

        fn render_location_step(&mut self, ui: &mut Ui) {
            let validation = validate_install_dir(&self.install_dir, &self.blocked_roots);
            let existing_upgrade = validation
                .as_ref()
                .ok()
                .is_some_and(|dir| Path::new(dir).join("savemyliver.exe").is_file());

            card(ui, |ui| {
                ui.label(RichText::new("安装位置").size(16.0).strong().color(INK));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let edit_width = (ui.available_width() - 96.0).max(200.0);
                    ui.add_sized(
                        vec2(edit_width, 34.0),
                        egui::TextEdit::singleline(&mut self.install_dir),
                    );
                    if ui.add(secondary_btn("浏览…")).clicked()
                        && let Some(picked) = rfd::FileDialog::new()
                            .set_title("选择护肝酱安装目录")
                            .pick_folder()
                    {
                        let target = if picked.join("savemyliver.exe").is_file()
                            || picked
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.eq_ignore_ascii_case("SaveMyLiver"))
                        {
                            picked
                        } else {
                            picked.join("SaveMyLiver")
                        };
                        self.install_dir = target.display().to_string();
                    }
                });
                ui.add_space(4.0);
                match &validation {
                    Ok(_) if existing_upgrade => {
                        badge(
                            ui,
                            &format!(
                                "{} 检测到已有版本，将自动升级并保留活动包与用户数据",
                                icon::INFO
                            ),
                            BLUE_BG,
                            BLUE,
                        );
                    }
                    Ok(_) => {
                        ui.label(
                            RichText::new(
                                "默认安装到当前用户目录，卸载或升级不会删除你的活动包与用户记录。",
                            )
                            .size(13.5)
                            .color(MUTED),
                        );
                    }
                    Err(msg) => {
                        badge(
                            ui,
                            &format!("{} {msg}", icon::WARNING_CIRCLE),
                            DANGER_BG,
                            DANGER,
                        );
                    }
                }
            });

            ui.add_space(10.0);

            card(ui, |ui| {
                ui.label(
                    RichText::new("快捷方式与系统集成")
                        .size(16.0)
                        .strong()
                        .color(INK),
                );
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.create_desktop_shortcut,
                    "创建桌面快捷方式（护肝酱）",
                );
                ui.checkbox(
                    &mut self.create_start_menu_shortcut,
                    "创建开始菜单入口（可在 Windows 搜索栏直接搜「护肝酱」或「SaveMyLiver」）",
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "同时会注册到「已安装的应用」，并自动为已检测到的 AI 客户端注册本地 stdio MCP（保留其他配置）。",
                    )
                    .size(13.5)
                    .color(MUTED),
                );
            });
        }

        fn render_mirror_pill(
            &self,
            ui: &mut Ui,
            mirror: MirrorId,
            state: &ProbeState,
            fastest: Option<MirrorId>,
        ) {
            let (text, fill, ink) = match state {
                ProbeState::Pending => {
                    (format!("{}：测速中…", mirror.short_name()), SURFACE, MUTED)
                }
                ProbeState::Ready(ms) => {
                    if fastest == Some(mirror) {
                        (
                            format!("{}：{} ms（较快）", mirror.short_name(), ms),
                            GREEN_BG,
                            GREEN,
                        )
                    } else {
                        (format!("{}：{} ms", mirror.short_name(), ms), BLUE_BG, BLUE)
                    }
                }
                ProbeState::Failed(_) => {
                    (format!("{}：不可用", mirror.short_name()), AMBER_BG, AMBER)
                }
            };
            let resp = egui::Frame::new()
                .fill(fill)
                .corner_radius(8)
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(13.0).color(ink));
                })
                .response;
            if let Some(reason) = state.failure_reason() {
                resp.on_hover_text(reason);
            }
        }

        fn render_yomori_step(&mut self, ui: &mut Ui, ctx: &egui::Context) {
            if let Some(notice) = &self.notice {
                badge(ui, &format!("{} {notice}", icon::INFO), AMBER_BG, AMBER);
                ui.add_space(6.0);
            }

            card(ui, |ui| {
                ui.label(
                    RichText::new(format!("可选组件 · Yomori {YOMORI_VERSION} 绿色版"))
                        .size(16.0)
                        .strong()
                        .color(INK),
                );
                ui.label(
                    RichText::new(
                        "Yomori 负责独立副会话、显存截图与窗口输入隔离，用于实机操作游戏；仅离线演练可跳过。",
                    )
                    .size(13.5)
                    .color(MUTED),
                );
                ui.add_space(6.0);

                if self.yomori_already_exists {
                    badge(
                        ui,
                        &format!(
                            "{} 已检测到本机 Yomori（{}），将保留现有目录与配置不变",
                            icon::CHECK_CIRCLE,
                            yomori_install_dir().display()
                        ),
                        GREEN_BG,
                        GREEN,
                    );
                    return;
                }

                ui.checkbox(
                    &mut self.install_yomori,
                    format!(
                        "同时下载并安装 Yomori {YOMORI_VERSION} 绿色版（约 {}，强制核验 SHA-256）",
                        format_bytes(YOMORI_EXPECTED_BYTES)
                    ),
                );

                if self.install_yomori {
                    ui.add_space(6.0);
                    let fastest = match (&self.gitee_probe, &self.github_probe) {
                        (ProbeState::Ready(g), ProbeState::Ready(h)) => Some(if g <= h {
                            MirrorId::Gitee
                        } else {
                            MirrorId::Github
                        }),
                        (ProbeState::Ready(_), _) => Some(MirrorId::Gitee),
                        (_, ProbeState::Ready(_)) => Some(MirrorId::Github),
                        _ => None,
                    };
                    ui.horizontal_wrapped(|ui| {
                        self.render_mirror_pill(ui, MirrorId::Gitee, &self.gitee_probe, fastest);
                        self.render_mirror_pill(ui, MirrorId::Github, &self.github_probe, fastest);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("{} 重新测速", icon::ARROWS_CLOCKWISE))
                                        .size(13.0)
                                        .color(INK),
                                )
                                .fill(SURFACE)
                                .corner_radius(8),
                            )
                            .clicked()
                        {
                            self.start_mirror_probe(ctx);
                        }
                    });

                    ui.add_space(6.0);
                    ui.radio_value(
                        &mut self.mirror_choice,
                        MirrorChoice::Auto,
                        "自动选择最快线路（默认：国内自动优先 Gitee，海外优先 GitHub，失败自动切换）",
                    );
                    ui.radio_value(
                        &mut self.mirror_choice,
                        MirrorChoice::Gitee,
                        "优先使用 Gitee 国内镜像（失败时自动切换 GitHub）",
                    );
                    ui.radio_value(
                        &mut self.mirror_choice,
                        MirrorChoice::Github,
                        "优先使用 GitHub 官方发布（失败时自动切换 Gitee）",
                    );
                    ui.radio_value(
                        &mut self.mirror_choice,
                        MirrorChoice::Local,
                        "使用本地已下载的 Yomori 2.6.5 ZIP 压缩包",
                    );

                    if self.mirror_choice == MirrorChoice::Local {
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 104.0).max(180.0);
                            ui.add_sized(
                                vec2(w, 34.0),
                                egui::TextEdit::singleline(&mut self.local_yomori_zip)
                                    .hint_text("请选择 Yomori-winui3-2.6.5-x64.zip"),
                            );
                            if ui.add(secondary_btn("选择文件…")).clicked()
                                && let Some(file) = rfd::FileDialog::new()
                                    .set_title("选择 Yomori 2.6.5 绿色版 ZIP")
                                    .add_filter("ZIP 压缩包", &["zip"])
                                    .pick_file()
                            {
                                self.local_yomori_zip = file.display().to_string();
                            }
                        });
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "解压到 {}，保留上游 GPLv3 许可；不会自动启动或修改主控配置。",
                            yomori_install_dir().display()
                        ))
                        .size(13.0)
                        .color(MUTED),
                    );
                }
            });
        }

        fn render_installing_step(&self, ui: &mut Ui) {
            card(ui, |ui| {
                ui.label(RichText::new(&self.headline).size(16.0).strong().color(INK));
                ui.add_space(6.0);
                ui.add(
                    egui::ProgressBar::new(self.progress.clamp(0.0, 1.0))
                        .desired_height(18.0)
                        .show_percentage(),
                );
                ui.add_space(4.0);
                ui.label(RichText::new(&self.detail).size(14.0).color(MUTED));

                if let Some(notice) = &self.notice {
                    ui.add_space(6.0);
                    badge(ui, &format!("{} {notice}", icon::INFO), AMBER_BG, AMBER);
                }

                ui.add_space(12.0);
                let items: Vec<(InstallPhase, &str)> =
                    if self.install_yomori && !self.yomori_already_exists {
                        vec![
                            (InstallPhase::Preparing, "核验安装包载荷与目标目录"),
                            (
                                InstallPhase::DownloadingYomori,
                                "下载并校验 Yomori 2.6.5（SHA-256）",
                            ),
                            (
                                InstallPhase::CommittingFiles,
                                "写入程序文件、创建快捷方式与注册 MCP",
                            ),
                        ]
                    } else {
                        vec![
                            (InstallPhase::Preparing, "核验安装包载荷与目标目录"),
                            (
                                InstallPhase::CommittingFiles,
                                "写入程序文件、创建快捷方式与注册 MCP",
                            ),
                        ]
                    };

                for (stage, label) in items {
                    let cur = self.phase as usize;
                    let idx = stage as usize;
                    let (sym, color) = if cur > idx {
                        (icon::CHECK_CIRCLE, GREEN)
                    } else if cur == idx {
                        (icon::ARROW_CIRCLE_RIGHT, BLUE)
                    } else {
                        (icon::CIRCLE, MUTED)
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(sym).size(16.0).color(color));
                        ui.label(RichText::new(label).size(14.5).color(if cur >= idx {
                            INK
                        } else {
                            MUTED
                        }));
                    });
                }
            });
        }

        fn render_done_step(&mut self, ui: &mut Ui) {
            match &self.outcome {
                Some(Ok(ok)) => {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(icon::CHECK_CIRCLE).size(24.0).color(GREEN));
                            ui.label(
                                RichText::new("护肝酱 (SaveMyLiver) 安装完成")
                                    .size(18.0)
                                    .strong()
                                    .color(INK),
                            );
                        });
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("安装位置：{}", self.install_dir))
                                .size(14.0)
                                .color(INK),
                        );
                        let mut hints = Vec::new();
                        if self.create_desktop_shortcut {
                            hints.push("双击桌面「护肝酱」图标");
                        }
                        if self.create_start_menu_shortcut {
                            hints
                                .push("在开始菜单或 Windows 搜索栏输入「护肝酱」或「SaveMyLiver」");
                        }
                        if hints.is_empty() {
                            hints.push("在安装目录运行 savemyliver.exe");
                        }
                        ui.label(
                            RichText::new(format!("打开方式：{}", hints.join("，或")))
                                .size(14.0)
                                .color(INK),
                        );
                        ui.label(
                            RichText::new(format!("Yomori 状态：{}", ok.yomori_status))
                                .size(14.0)
                                .color(MUTED),
                        );
                        ui.add_space(10.0);
                        ui.checkbox(
                            &mut self.launch_after_finish,
                            "完成后立即启动护肝酱主管理器",
                        );
                        ui.label(
                            RichText::new(
                                "提示：启动主管理器或桌宠时会弹出管理员权限确认（UAC），用于拉起 Yomori。",
                            )
                            .size(13.0)
                            .color(MUTED),
                        );
                    });
                }
                Some(Err((err, _))) => {
                    card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(icon::WARNING_CIRCLE).size(24.0).color(DANGER));
                            ui.label(
                                RichText::new("安装未完成")
                                    .size(18.0)
                                    .strong()
                                    .color(DANGER),
                            );
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("如已写入部分文件，安装程序已尝试自动回滚。")
                                .size(13.5)
                                .color(MUTED),
                        );
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .max_height(150.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(err).size(13.5).color(INK))
                                        .wrap(),
                                );
                            });
                    });
                }
                None => {}
            }
        }

        fn render_footer(&mut self, ui: &mut Ui, ctx: &egui::Context) {
            ui.horizontal(|ui| match self.step {
                WizardStep::Location => {
                    if ui.add(secondary_btn("取消")).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let valid = validate_install_dir(&self.install_dir, &self.blocked_roots);
                        if ui
                            .add_enabled(valid.is_ok(), primary_btn("下一步 >"))
                            .clicked()
                            && let Ok(dir) = valid
                        {
                            self.install_dir = dir;
                            self.notice = None;
                            self.step = WizardStep::Yomori;
                        }
                    });
                }
                WizardStep::Yomori => {
                    if ui.add(secondary_btn("取消")).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let local_ok = !self.install_yomori
                            || self.yomori_already_exists
                            || self.mirror_choice != MirrorChoice::Local
                            || Path::new(self.local_yomori_zip.trim()).is_file();
                        let dir_valid =
                            validate_install_dir(&self.install_dir, &self.blocked_roots);
                        if ui
                            .add_enabled(local_ok && dir_valid.is_ok(), primary_btn("开始安装"))
                            .clicked()
                            && let Ok(dir) = dir_valid
                        {
                            self.start_install(ctx, dir);
                        }
                        if ui.add(secondary_btn("< 上一步")).clicked() {
                            self.step = WizardStep::Location;
                        }
                    });
                }
                WizardStep::Installing => {
                    let can_cancel = self.phase != InstallPhase::CommittingFiles;
                    if ui.add_enabled(can_cancel, secondary_btn("取消")).clicked() {
                        self.cancel_flag.store(true, Ordering::Relaxed);
                        self.headline = "正在取消安装…".into();
                    }
                    if !can_cancel {
                        ui.label(
                            RichText::new("正在提交文件变更，完成后即可关闭")
                                .size(13.0)
                                .color(MUTED),
                        );
                    }
                }
                WizardStep::Done => match &self.outcome {
                    Some(Ok(_)) => {
                        if ui.add(secondary_btn("打开安装目录")).clicked() {
                            let _ = Command::new("explorer.exe").arg(&self.install_dir).spawn();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(primary_btn("完成")).clicked() {
                                if self.launch_after_finish {
                                    let exe = Path::new(&self.install_dir).join("savemyliver.exe");
                                    let _ = Command::new(exe)
                                        .arg("gui")
                                        .current_dir(&self.install_dir)
                                        .spawn();
                                }
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    }
                    Some(Err((_, can_skip_yomori))) => {
                        let skip_yomori = *can_skip_yomori;
                        if ui.add(secondary_btn("关闭")).clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if skip_yomori && ui.add(primary_btn("跳过 Yomori 重试")).clicked()
                            {
                                self.install_yomori = false;
                                if let Ok(dir) =
                                    validate_install_dir(&self.install_dir, &self.blocked_roots)
                                {
                                    self.start_install(ctx, dir);
                                }
                            }
                            if ui.add(secondary_btn("< 返回上一步")).clicked() {
                                self.step = WizardStep::Yomori;
                            }
                        });
                    }
                    None => {}
                },
            });
        }
    }

    impl eframe::App for SetupWizard {
        fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            self.poll_channels();
            if ctx.input(|i| i.viewport().close_requested()) && self.step == WizardStep::Installing
            {
                if self.phase == InstallPhase::CommittingFiles {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    self.notice = Some("正在写入程序文件，请等待当前步骤完成后再关闭。".into());
                } else {
                    self.cancel_flag.store(true, Ordering::Relaxed);
                }
            }
            if self.step == WizardStep::Installing {
                ctx.request_repaint_after(Duration::from_millis(120));
            }

            egui::TopBottomPanel::top("setup_header")
                .frame(
                    egui::Frame::new()
                        .fill(Color32::WHITE)
                        .inner_margin(egui::Margin::symmetric(20, 14)),
                )
                .show(ctx, |ui| {
                    self.render_header(ui);
                });

            egui::TopBottomPanel::bottom("setup_footer")
                .frame(
                    egui::Frame::new()
                        .fill(Color32::WHITE)
                        .stroke(Stroke::new(1.0, BORDER))
                        .inner_margin(egui::Margin::symmetric(20, 12)),
                )
                .show(ctx, |ui| {
                    self.render_footer(ui, ctx);
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(CANVAS)
                        .inner_margin(egui::Margin::symmetric(20, 16)),
                )
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| match self.step {
                        WizardStep::Location => self.render_location_step(ui),
                        WizardStep::Yomori => self.render_yomori_step(ui, ctx),
                        WizardStep::Installing => self.render_installing_step(ui),
                        WizardStep::Done => self.render_done_step(ui),
                    });
                });
        }
    }

    pub fn run_gui() -> Result<ExitCode> {
        detach_own_console();
        let payload = match Payload::load() {
            Ok(p) => p,
            Err(e) => {
                rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("护肝酱 · 安装程序错误")
                    .set_description(format!("{e:#}"))
                    .show();
                return Err(e);
            }
        };

        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("护肝酱 · SaveMyLiver 安装程序")
                .with_icon(app_icon())
                .with_inner_size([620.0, 500.0])
                .with_min_inner_size([560.0, 440.0])
                .with_taskbar(true),
            persist_window: false,
            ..Default::default()
        };

        eframe::run_native(
            "护肝酱 · SaveMyLiver 安装程序",
            options,
            Box::new(move |cc| {
                configure_theme(&cc.egui_ctx);
                Ok(Box::new(SetupWizard::new(&cc.egui_ctx, payload)))
            }),
        )
        .map_err(|e| anyhow!("无法启动图形安装向导：{e}"))?;

        Ok(ExitCode::SUCCESS)
    }
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let result = if should_use_gui(&args) {
        win_setup::run_gui()
    } else {
        win_setup::run_cli(&args)
    };
    result.unwrap_or_else(|e| {
        eprintln!("SaveMyLiver Setup: {e:#}");
        std::process::ExitCode::FAILURE
    })
}

#[cfg(not(windows))]
fn main() {
    eprintln!("SaveMyLiver Setup requires Windows");
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_ordering_prefers_faster_healthy_source() {
        assert_eq!(
            ordered_mirrors(
                MirrorChoice::Auto,
                &ProbeState::Ready(120),
                &ProbeState::Ready(680)
            ),
            vec![MirrorId::Gitee, MirrorId::Github]
        );
        assert_eq!(
            ordered_mirrors(
                MirrorChoice::Auto,
                &ProbeState::Ready(950),
                &ProbeState::Ready(180)
            ),
            vec![MirrorId::Github, MirrorId::Gitee]
        );
        let failed = ProbeState::Failed("timeout".into());
        assert_eq!(failed.failure_reason(), Some("timeout"));
        assert_eq!(ProbeState::Pending.failure_reason(), None);
        assert_eq!(
            ordered_mirrors(MirrorChoice::Auto, &failed, &ProbeState::Ready(400)),
            vec![MirrorId::Github, MirrorId::Gitee]
        );
        assert_eq!(
            ordered_mirrors(
                MirrorChoice::Github,
                &ProbeState::Ready(50),
                &ProbeState::Ready(900)
            ),
            vec![MirrorId::Github, MirrorId::Gitee]
        );
        assert_eq!(
            ordered_mirrors(
                MirrorChoice::Local,
                &ProbeState::Pending,
                &ProbeState::Pending
            ),
            Vec::<MirrorId>::new()
        );
    }

    #[test]
    fn zip_header_validation_rejects_html_responses() {
        assert!(is_zip_header(b"PK\x03\x04rest"));
        assert!(!is_zip_header(b"<!DOCTYPE html>"));
        assert!(!is_zip_header(b"PK"));
    }

    #[test]
    fn install_dir_validation_blocks_system_roots_and_accepts_cjk_paths() {
        let roots = vec![
            "C:\\Users\\demo".into(),
            "C:\\Users\\demo\\AppData\\Local".into(),
            "C:\\Windows".into(),
        ];
        assert!(validate_install_dir("C:\\Users\\demo\\AppData\\Local", &roots).is_err());
        assert!(validate_install_dir("C:\\Windows\\", &roots).is_err());
        assert!(validate_install_dir("C:\\", &roots).is_err());
        assert!(validate_install_dir("C:\\Apps\\..\\Evil", &roots).is_err());
        assert_eq!(
            validate_install_dir("D:/游戏工具/护肝酱/", &roots).unwrap(),
            "D:\\游戏工具\\护肝酱"
        );
    }

    #[test]
    fn gui_dispatch_only_triggers_without_cli_flags() {
        assert!(should_use_gui(&[]));
        assert!(should_use_gui(&[OsString::from("--gui")]));
        assert!(!should_use_gui(&[OsString::from("-NonInteractive")]));
        assert!(!should_use_gui(&[
            OsString::from("-InstallDir"),
            OsString::from("D:\\SML")
        ]));
    }

    #[test]
    fn pinned_yomori_urls_and_formatters_match_expected() {
        assert!(MirrorId::Gitee.url().contains("gitee.com/AITNR/Yomori"));
        assert!(MirrorId::Github.url().contains("github.com/AITNR/Yomori"));
        assert_eq!(YOMORI_VERSION, "2.6.5");
        assert_eq!(YOMORI_SHA256.len(), 64);
        assert_eq!(format_bytes(YOMORI_EXPECTED_BYTES), "79.3 MB");
        assert_eq!(format_speed(2.5 * 1024.0 * 1024.0), "2.5 MB/s");
    }
}

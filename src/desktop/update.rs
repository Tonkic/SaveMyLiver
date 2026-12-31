//! Only GitHub selects the build and its digest. Pages is an untrusted byte mirror.
use super::{Local, Ui, caption, controls, egui, packs, plugins};
use crate::update_gate::{self as gate, install_dir};
use anyhow::{Context, Result, ensure};
use reqwest::blocking::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

mod switch;
use std::sync::Arc;
use switch::Restart;
pub(crate) use switch::{is_trial, worker};

const REPO: &str = "Tonkic/SaveMyLiver";
const SETUP: &str = "SaveMyLiver-Setup.exe";
const MAX: u64 = 128 * 1024 * 1024;
const INTERVAL: Duration = Duration::from_secs(6 * 3600);
const VERSION: &str = env!("CARGO_PKG_VERSION");
const BUILD: Option<&str> = option_env!("SML_BUILD_SHA");
const KIND: Option<&str> = option_env!("SML_BUILD_CHANNEL");

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Channel {
    #[default]
    Stable,
    Beta,
}

fn settings() -> Result<PathBuf> {
    Ok(packs::home()?.join("local/update-channel.json"))
}

fn load() -> Result<Channel> {
    let path = settings()?;
    if !path.try_exists()? {
        return Ok(Channel::Stable);
    }
    let m = packs::plain(&path)?;
    ensure!(m.is_file() && m.len() < 128, "更新设置无效");
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn save(channel: Channel) -> Result<()> {
    let path = settings()?;
    let dir = path.parent().context("缺少设置目录")?;
    fs::create_dir_all(dir)?;
    ensure!(packs::plain(dir)?.is_dir(), "更新设置目录无效");
    plugins::atomic(&path, &serde_json::to_vec(&channel)?)
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent("SaveMyLiver-Updater")
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(150))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() <= 4
                && attempt.url().scheme() == "https"
                && matches!(
                    attempt.url().host_str(),
                    Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
                )
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()?)
}

fn http_error(label: Option<&str>, beta: bool, status: u16) -> String {
    match (label, status) {
        (Some(version), 404) if beta => {
            format!("{version} 更新包尚未同步（HTTP 404），请稍后检查更新")
        }
        (None, 429) => "GitHub API 请求过多（HTTP 429），请稍后重试".into(),
        (None, _) => format!("GitHub API 返回 HTTP {status}，请稍后重试"),
        (Some(version), _) => format!("{version} 下载失败（HTTP {status}），请稍后重试"),
    }
}

fn metadata(client: &Client, endpoint: &str) -> Result<Value> {
    let res = client
        .get(format!("https://api.github.com/repos/{REPO}/{endpoint}"))
        .timeout(Duration::from_secs(20))
        .send()?;
    ensure!(
        res.status().is_success(),
        http_error(None, false, res.status().as_u16())
    );
    let mut data = Vec::new();
    res.take(1_048_577).read_to_end(&mut data)?;
    ensure!(data.len() <= 1_048_576, "更新信息过大");
    Ok(serde_json::from_slice(&data)?)
}

struct Asset {
    target: String,
    label: String,
    url: String,
    hash: String,
    size: u64,
    zipped: bool,
}

fn asset(rows: &Value, name: &str, size_key: &str) -> Result<(String, u64, u64)> {
    let mut matches = rows
        .as_array()
        .context("缺少更新列表")?
        .iter()
        .filter(|a| a["name"] == name);
    let item = matches.next().context("还没有可用的更新包")?;
    ensure!(matches.next().is_none(), "发现多个同名更新包");
    if size_key == "size_in_bytes" {
        ensure!(item["expired"] == false, "构建已过期");
    } else {
        ensure!(item["state"] == "uploaded", "安装包未就绪");
    }
    let hash = item["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("缺少 GitHub 校验值")?;
    let size = item[size_key]
        .as_u64()
        .filter(|n| (1..=MAX).contains(n))
        .context("更新包大小异常")?;
    Ok((
        hash.to_ascii_lowercase(),
        size,
        item["id"].as_u64().context("无效的附件编号")?,
    ))
}

fn stable(release: &Value, current: &Version, from_beta: bool) -> Result<Option<Asset>> {
    ensure!(
        release["draft"] == false && release["prerelease"] == false,
        "不是正式版"
    );
    let tag = release["tag_name"].as_str().context("缺少版本号")?;
    let version = Version::parse(tag.strip_prefix('v').context("无效的正式版本号")?)?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        "无效的正式版本号"
    );
    if !from_beta && version <= *current {
        return Ok(None);
    }
    // Older installers forcibly stop MCP even with /NOCLOSEAPPLICATIONS.
    ensure!(
        version > Version::new(0, 1, 2),
        "正式版 {tag} 需手动安装，请先退出所有护肝酱进程"
    );
    let (hash, size, _) = asset(&release["assets"], SETUP, "size")?;
    Ok(Some(Asset {
        target: version.to_string(),
        label: tag.into(),
        hash,
        size,
        zipped: false,
        url: format!("https://github.com/{REPO}/releases/download/{tag}/{SETUP}"),
    }))
}

fn main_run(run: &Value, head: &str) -> Result<u64> {
    ensure!(
        head.len() == 40
            && head.bytes().all(|b| b.is_ascii_hexdigit())
            && run["head_sha"] == head
            && run["head_repository"]["full_name"] == REPO
            && run["head_branch"] == "main"
            && matches!(run["event"].as_str(), Some("push" | "repository_dispatch"))
            && run["path"] == ".github/workflows/windows-product.yml"
            && run["status"] == "completed"
            && run["conclusion"] == "success",
        "主线新代码还没有通过 Windows 构建，暂不更新"
    );
    run["id"].as_u64().context("无效的构建编号")
}

// The optional companion artifact is display-only. The original ZIP name and
// SHA checks remain compatible with clients built before dev numbering.
fn beta_label(rows: &Value, short_sha: &str) -> String {
    let mut labels = rows.as_array().into_iter().flatten().filter_map(|row| {
        if row["expired"] != false {
            return None;
        }
        let label = row["name"].as_str()?.strip_prefix("sml-beta-version-")?;
        let (base, serial) = label.split_once(".dev")?;
        let v = Version::parse(base).ok()?;
        (label.len() <= 40
            && v.pre.is_empty()
            && v.build.is_empty()
            && !serial.starts_with('0')
            && serial.bytes().all(|b| b.is_ascii_digit())
            && serial.parse::<u64>().is_ok())
        .then_some(label)
    });
    match (labels.next(), labels.next()) {
        (Some(label), None) => format!("测试版 {label} · {short_sha}"),
        _ => format!("测试版 {short_sha}"),
    }
}

fn latest(client: &Client, channel: Channel) -> Result<Option<Asset>> {
    if channel == Channel::Stable {
        return stable(
            &metadata(client, "releases/latest")?,
            &Version::parse(VERSION)?,
            KIND == Some("beta"),
        );
    }
    let commit = metadata(client, "git/ref/heads/main")?;
    let head = commit["object"]["sha"]
        .as_str()
        .context("无法确定主线版本")?;
    if BUILD == Some(head) && KIND == Some("beta") {
        return Ok(None);
    }
    let list = metadata(
        client,
        "actions/workflows/windows-product.yml/runs?branch=main&status=success&per_page=20",
    )?;
    let run = list["workflow_runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|r| r["event"] != "workflow_dispatch"))
        .context("暂时没有可用的测试版")?;
    let id = main_run(run, head)?;
    let data = metadata(client, &format!("actions/runs/{id}/artifacts"))?;
    let (hash, size, artifact) =
        asset(&data["artifacts"], "sml-beta-windows-x64", "size_in_bytes")?;
    Ok(Some(Asset {
        target: head.to_owned(),
        label: beta_label(&data["artifacts"], &head[..8]),
        hash,
        size,
        zipped: true,
        url: format!("https://tonkic.github.io/SaveMyLiver/updates/{artifact}.zip"),
    }))
}

struct Ready {
    package: tempfile::TempPath,
    digest: String,
    label: String,
    checked: Instant,
    paused: bool,
}

fn sha(file: &mut fs::File) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut file.take(MAX + 1), &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn stage(client: &Client, item: Asset, root: &Path) -> Result<Ready> {
    let dir = root.join("updates");
    fs::create_dir_all(&dir)?;
    ensure!(packs::plain(&dir)?.is_dir(), "更新目录无效");
    let mut bytes = Vec::with_capacity(item.size as usize);
    let response = client.get(&item.url).send()?;
    ensure!(
        response.status().is_success(),
        http_error(Some(&item.label), item.zipped, response.status().as_u16())
    );
    response.take(item.size + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == item.size && plugins::hash(&bytes) == item.hash,
        "更新包校验失败"
    );
    let mut package = tempfile::Builder::new().suffix(".pkg").tempfile_in(&dir)?;
    package.write_all(&bytes)?;
    package.as_file().sync_all()?;
    let paused = switch::failed(root, &item.hash)?;
    Ok(Ready {
        package: package.into_temp_path(),
        digest: item.hash,
        label: item.label,
        checked: Instant::now(),
        paused,
    })
}

fn unpack(bytes: &[u8], item: &Asset, dir: &Path) -> Result<(tempfile::TempPath, String)> {
    ensure!(
        bytes.len() as u64 == item.size && plugins::hash(bytes) == item.hash,
        "更新包已改变"
    );
    let mut setup = tempfile::Builder::new().suffix(".exe").tempfile_in(dir)?;
    let digest = if item.zipped {
        let mut zip = zip::ZipArchive::new(io::Cursor::new(bytes))?;
        ensure!(zip.len() == 1, "更新包内容异常");
        let entry = zip.by_index(0)?;
        let size = entry.size();
        ensure!(
            entry.name() == SETUP && entry.is_file() && (1..=MAX).contains(&size),
            "安装包无效"
        );
        let mut entry = entry.take(size + 1);
        let mut hash = Sha256::new();
        let mut buffer = [0u8; 32768];
        let mut count = 0;
        loop {
            let n = entry.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            count += n as u64;
            hash.update(&buffer[..n]);
            setup.write_all(&buffer[..n])?;
        }
        ensure!(count == size, "安装包不完整");
        format!("{:x}", hash.finalize())
    } else {
        setup.write_all(bytes)?;
        item.hash.clone()
    };
    setup.as_file().sync_all()?;
    ensure!(sha(&mut setup.reopen()?)? == digest, "安装包校验失败");
    Ok((setup.into_temp_path(), digest))
}

fn queue_idle(reply: &Value) -> bool {
    let s = &reply["structured"];
    reply["is_error"] == false
        && s["queue"]["isRunning"] == false
        && s["queue"]["hasAbnormal"] == false
        && s["channels"].as_array().is_some_and(|rows| {
            rows.iter().all(|r| {
                r["queue"].is_null()
                    || (r["queue"]["isRunning"] == false && r["queue"]["hasAbnormal"] == false)
            })
        })
}

enum Check {
    Current,
    Available(String),
    Staged(Ready),
}

fn check(channel: Channel, standalone_pet: bool) -> Result<Check> {
    let client = client()?;
    let Some(item) = latest(&client, channel).context("无法检查更新")? else {
        return Ok(Check::Current);
    };
    if standalone_pet {
        return Ok(Check::Available(item.label));
    }
    let root = install_dir().context("便携版或自定义目录请手动更新")?;
    stage(&client, item, &root).map(Check::Staged)
}

pub(super) struct Updates {
    channel: Channel,
    next: Option<Instant>,
    pending: Option<Receiver<Result<Check>>>,
    ready: Option<Arc<Ready>>,
    restart: Restart,
    notice: Option<&'static str>,
    status: String,
}

impl Updates {
    pub(super) fn new() -> Self {
        Self::initial(load(), install_dir().ok().as_deref(), is_trial())
    }

    fn initial(choice: Result<Channel>, root: Option<&Path>, trial: bool) -> Self {
        // The marker also exists during a healthy trial, before the supervisor accepts it.
        let notice = root
            .filter(|_| !trial)
            .and_then(|root| match switch::failed_digest(root) {
                Ok(Some(_)) => Some("上次更新未确认完成。请核对当前版本。"),
                Ok(None) => None,
                Err(_) => Some("无法读取上次更新状态，请核对当前版本。"),
            });
        let valid = choice.is_ok();
        Self {
            restart: Restart::new(),
            channel: choice.unwrap_or_default(),
            next: valid.then(Instant::now),
            pending: None,
            ready: None,
            notice,
            status: if valid {
                String::new()
            } else {
                "设置无法读取，请重新选择版本".into()
            },
        }
    }

    fn start(&mut self, standalone_pet: bool) {
        self.restart.cancel();
        let channel = self.channel;
        let (tx, rx) = mpsc::channel();
        self.ready = None;
        self.pending = Some(rx);
        self.status = if standalone_pet {
            "正在检查更新…"
        } else {
            "正在检查并下载可用更新…"
        }
        .into();
        std::thread::spawn(move || {
            let _ = tx.send(check(channel, standalone_pet));
        });
    }

    pub(super) fn can_stop_activity(&self) -> bool {
        self.ready
            .as_ref()
            .is_some_and(|r| r.checked.elapsed() < INTERVAL)
            && !self.restart.preparing()
    }

    pub(super) fn after_activity(&mut self, target: &str, id: &str) {
        self.restart.wait_activity(target, id);
        self.status = "正在等待本次活动结束，完成后复核更新。".into();
    }

    pub(super) fn tick(&mut self, ctx: &egui::Context, blocked: bool) -> bool {
        if self.restart.tick(
            ctx,
            self.channel,
            self.ready.as_ref(),
            blocked,
            &mut self.status,
        ) {
            return true;
        }
        self.receive(ctx);
        if self.pending.is_none()
            && let Some(next) = self.next
        {
            if next <= Instant::now() && !self.restart.preparing() {
                self.start(false);
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(next.saturating_duration_since(Instant::now()));
            }
        }
        false
    }

    pub(super) fn receive(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("更新检查中断")),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(500));
                    return;
                }
            };
            self.pending = None;
            self.next = Some(Instant::now() + INTERVAL);
            self.status = match result {
                Ok(Check::Available(label)) => format!("发现 {label}，请在普通管理器中更新。"),
                Ok(Check::Staged(ready)) => {
                    let text = if ready.paused {
                        format!("{} 上次未成功，已暂停自动重试。", ready.label)
                    } else {
                        format!("{} 已就绪，等待空闲。", ready.label)
                    };
                    self.ready = Some(Arc::new(ready));
                    self.restart.cancel();
                    ctx.request_repaint_after(Duration::from_secs(1));
                    text
                }
                Ok(Check::Current) => "已是所选通道的最新版本".into(),
                Err(e) => e
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<reqwest::Error>())
                    .map_or_else(
                        || format!("{e:#}"),
                        |err| {
                            let host = err
                                .url()
                                .and_then(|url| url.host_str())
                                .unwrap_or("更新服务");
                            if err.is_timeout() {
                                format!("访问 {host} 超时，请稍后重试")
                            } else {
                                format!("无法访问 {host}，请检查网络或稍后重试")
                            }
                        },
                    ),
            };
        }
    }

    #[cfg(test)]
    pub(super) fn preview() -> Self {
        let mut updates = Self::initial(Ok(Channel::Stable), None, false);
        updates.status = "已是所选通道的最新版本".into();
        updates
    }

    pub(super) fn show(&mut self, ui: &mut Ui, standalone_pet: bool) {
        let sha = BUILD.and_then(|s| s.get(..8)).unwrap_or("未知提交");
        let kind = match KIND {
            Some("beta") => "测试版",
            Some("stable") => "正式版",
            _ => "源码版",
        };
        let display = env!("SML_DISPLAY_VERSION");
        let version = format!("当前 {kind} {display} · {sha}");
        controls::settings_heading(ui, "软件更新", Some(&version));
        controls::list_panel(ui, |ui| {
            ui.spacing_mut().item_spacing.y = super::surface::HALF_GAP;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = super::surface::INLINE;
                for (channel, name) in [(Channel::Stable, "正式版"), (Channel::Beta, "测试版")]
                {
                    if ui
                        .selectable_label(self.channel == channel && self.next.is_some(), name)
                        .clicked()
                        && (channel != self.channel || self.next.is_none())
                    {
                        match save(channel) {
                            Ok(()) => {
                                self.channel = channel;
                                self.next = Some(Instant::now() + INTERVAL);
                                self.start(standalone_pet);
                            }
                            Err(_) => self.status = "无法保存版本选择".into(),
                        }
                    }
                }
                if ui
                    .add_enabled(
                        self.pending.is_none() && !self.restart.preparing(),
                        super::surface::Button::secondary(ui, "检查更新"),
                    )
                    .clicked()
                {
                    self.start(standalone_pet);
                }
            });
            if self.ready.is_some()
                && !self.restart.confirmation(ui, &mut self.status)
                && ui
                    .add_enabled(
                        !self.restart.preparing(),
                        super::primary(ui, "立即更新并重启"),
                    )
                    .on_hover_text("保留停止和未决记录，不恢复游戏操作。运行中的任务需另行确认。")
                    .clicked()
            {
                self.restart.request();
                ui.ctx().request_repaint();
            }
            caption(
                ui,
                if standalone_pet {
                    "独立桌宠只手动检查，不会下载或重启。测试版可能不稳定。"
                } else if self.channel == Channel::Beta {
                    "跟随主线，可能不稳定。空闲时自动更新并重启护肝酱。"
                } else {
                    "跟随正式发布。空闲时自动更新并重启护肝酱。"
                },
            );
            if !standalone_pet
                && self.ready.is_none()
                && let Some(notice) = self.notice
            {
                ui.label(notice);
            }
            if !self.status.is_empty() {
                ui.label(&self.status);
            }
            if self.channel == Channel::Stable && KIND == Some("beta") {
                ui.hyperlink_to(
                    "查看正式版",
                    format!("https://github.com/{REPO}/releases/latest"),
                );
            }
        });
    }

    pub(super) fn interrupted(&mut self) {
        if self.restart.preparing() {
            self.status = "收到托盘或桌宠操作，已推迟更新。".into();
        }
        self.restart.cancel();
    }

    pub(super) fn startup(&mut self, ctx: &egui::Context) -> bool {
        self.restart.startup(ctx)
    }

    pub(super) fn commit_exit(&mut self) {
        self.restart.commit_exit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_check_preserves_local_notice_without_authorizing_a_retry() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let initial = |trial| Updates::initial(Ok(Channel::Stable), Some(root), trial);
        assert!(initial(false).notice.is_none());
        fs::create_dir(root.join("updates"))?;
        let marker = root.join("updates/failed.sha256");
        fs::write(&marker, "a".repeat(64))?;
        assert!(initial(true).notice.is_none());
        let mut updates = initial(false);
        let notice = updates.notice.unwrap();
        assert!(notice.contains("未确认完成"));
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        updates.pending = Some(rx);
        assert!(tx.send(Err(anyhow::anyhow!("网络不可用"))).is_ok());
        updates.receive(&ctx);
        assert!(updates.ready.is_none() && !updates.restart.preparing());
        let visible = |updates: &mut Updates, pet: bool, label: &str| {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| updates.show(ui, pet));
            });
            output.shapes.iter().any(|s| {
                matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == label)
            })
        };
        assert!(visible(&mut updates, false, notice));
        assert!(visible(&mut updates, false, "网络不可用"));
        assert!(!visible(&mut updates, true, notice));
        let (tx, rx) = mpsc::channel();
        updates.pending = Some(rx);
        let ready = Ready {
            package: tempfile::NamedTempFile::new_in(root)?.into_temp_path(),
            digest: "a".repeat(64),
            label: "测试包".into(),
            checked: Instant::now(),
            paused: switch::failed(root, &"a".repeat(64))?,
        };
        assert!(tx.send(Ok(Check::Staged(ready))).is_ok());
        updates.receive(&ctx);
        assert!(!visible(&mut updates, false, notice));
        assert!(visible(
            &mut updates,
            false,
            "测试包 上次未成功，已暂停自动重试。"
        ));
        assert!(switch::failed(root, &"a".repeat(64))?);
        assert!(!switch::failed(root, &"b".repeat(64))?);
        fs::write(&marker, "z".repeat(64))?;
        assert!(switch::failed(root, &"a".repeat(64)).is_err());
        let mut invalid = initial(false);
        assert!(visible(
            &mut invalid,
            false,
            "无法读取上次更新状态，请核对当前版本。"
        ));
        assert!(!visible(&mut invalid, false, notice));
        Ok(())
    }

    #[test]
    fn pet_receives_manual_checks_without_scheduling_or_restarting() {
        let ctx = egui::Context::default();
        let mut updates = Updates {
            channel: Channel::Stable,
            next: Some(Instant::now()),
            pending: None,
            ready: None,
            restart: Restart::new(),
            notice: None,
            status: String::new(),
        };
        updates.receive(&ctx);
        assert!(updates.pending.is_none());
        for (reply, expected) in [
            (Some(Ok(Check::Current)), "最新版本"),
            (Some(Err(anyhow::anyhow!("检查失败"))), "检查失败"),
            (None, "检查中断"),
            (Some(Ok(Check::Available("测试版".into()))), "普通管理器"),
        ] {
            let (tx, rx) = mpsc::channel();
            updates.pending = Some(rx);
            updates.receive(&ctx);
            assert!(updates.pending.is_some());
            if let Some(result) = reply {
                assert!(tx.send(result).is_ok());
            }
            drop(tx);
            updates.receive(&ctx);
            assert!(updates.pending.is_none() && !updates.restart.preparing());
            assert!(updates.status.contains(expected));
            assert!(updates.ready.is_none());
        }
    }

    #[test]
    fn only_beta_download_not_found_means_missing_mirror() {
        let label = "测试版 0.1.2.dev8 · 9b68d3fd";
        let missing = http_error(Some(label), true, 404);
        assert!(missing.contains(label) && missing.contains("尚未同步"));
        assert!(http_error(None, false, 404).contains("GitHub API"));
        assert!(!http_error(Some("v0.1.3"), false, 404).contains("尚未同步"));
        assert!(http_error(Some(label), true, 503).contains("503"));
        assert!(http_error(None, false, 429).contains("请求过多"));
    }

    #[test]
    fn only_a_single_valid_beta_label_is_displayed() {
        let row = json!({"name":"sml-beta-version-0.1.2.dev12","expired":false});
        assert_eq!(
            beta_label(&json!([row]), "abcdef12"),
            "测试版 0.1.2.dev12 · abcdef12"
        );
        for rows in [
            json!([]),
            json!([row, row]),
            json!([{"name":row["name"],"expired":true}]),
        ] {
            assert_eq!(beta_label(&rows, "abcdef12"), "测试版 abcdef12");
        }
        for bad in [
            "0.1.2.dev0",
            "0.1.2.dev01",
            "0.1.2.dev",
            "0.1.2-rc.dev3",
            "0.1.2.dev2\n",
        ] {
            let rows = json!([{"name":format!("sml-beta-version-{bad}"),"expired":false}]);
            assert_eq!(beta_label(&rows, "abcdef12"), "测试版 abcdef12");
        }
    }

    #[test]
    fn busy_or_unknown_queues_block_updates() {
        let mut reply = json!({"is_error":false,"structured":{"queue":{"isRunning":false,"hasAbnormal":false},"channels":[{}]}});
        assert!(queue_idle(&reply));
        assert!(!queue_idle(&Value::Null));
        reply["structured"]["channels"][0]["queue"] = json!({"isRunning":true});
        assert!(!queue_idle(&reply));
        reply["structured"]["channels"][0]["queue"] = json!({"isRunning":false});
        assert!(!queue_idle(&reply));
        reply["structured"]["channels"] = json!([]);
        reply["is_error"] = json!(true);
        assert!(!queue_idle(&reply));
    }

    #[test]
    fn beta_asset_requires_unique_unexpired_digest() {
        let mut item = json!({"id":1,"name":"beta","expired":false,"size_in_bytes":12,"digest":format!("sha256:{}","b".repeat(64))});
        let validate = |rows: Value| asset(&rows, "beta", "size_in_bytes");
        assert!(validate(json!([item])).is_ok());
        assert!(validate(json!([item, item])).is_err());
        item["expired"] = json!(true);
        assert!(validate(json!([item])).is_err());
    }

    #[test]
    fn only_current_successful_main_push_is_eligible() {
        let sha = "a".repeat(40);
        let run = json!({"id":1,"head_sha":sha,"head_repository":{"full_name":REPO},"head_branch":"main","event":"push","path":".github/workflows/windows-product.yml","status":"completed","conclusion":"success"});
        assert_eq!(main_run(&run, &sha).unwrap(), 1);
        assert!(main_run(&run, &"b".repeat(40)).is_err());
        for (key, value) in [
            ("head_branch", "test"),
            ("event", "pull_request"),
            ("path", "other.yml"),
            ("status", "in_progress"),
            ("conclusion", "failure"),
        ] {
            let mut bad = run.clone();
            bad[key] = json!(value);
            assert!(main_run(&bad, &sha).is_err());
        }
        let mut bad = run;
        bad["head_repository"]["full_name"] = json!("other/SaveMyLiver");
        assert!(main_run(&bad, &sha).is_err());
    }

    #[test]
    fn channel_switch_and_legacy_installers() {
        let current = Version::new(0, 1, 3);
        let mut r = json!({"tag_name":"v0.1.3","draft":false,"prerelease":false,"assets":[{"name":SETUP,"state":"uploaded","size":42,"id":1,"digest":format!("sha256:{}","a".repeat(64))}]});
        assert!(stable(&r, &current, false).unwrap().is_none());
        assert!(stable(&r, &current, true).unwrap().is_some());
        r["tag_name"] = json!("v0.1.2");
        assert!(stable(&r, &current, true).is_err());
        r["tag_name"] = json!("v0.1.4");
        assert!(stable(&r, &current, false).unwrap().is_some());
        r["assets"][0]["digest"] = Value::Null;
        assert!(stable(&r, &current, false).is_err());
    }

    #[test]
    fn update_controls_fit_portrait_windows() {
        for (w, h) in [(340., 460.), (420., 680.)] {
            let ctx = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            let mut updates = Updates {
                channel: Channel::Beta,
                next: Some(Instant::now()),
                pending: None,
                ready: Some(Arc::new(Ready {
                    package: tempfile::NamedTempFile::new().unwrap().into_temp_path(),
                    digest: "a".repeat(64),
                    label: "测试版 01234567".into(),
                    checked: Instant::now(),
                    paused: false,
                })),
                restart: Restart::new(),
                notice: None,
                status: "正在检查并下载可用更新…".into(),
            };
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        updates.show(ui, false);
                        assert!(screen.contains_rect(ui.min_rect()));
                    });
                },
            );
        }
    }
}

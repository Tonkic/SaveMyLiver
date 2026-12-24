//! Only GitHub selects the build and its digest. Pages is an untrusted byte mirror.
use super::{Local, Ui, caption, controls, egui, packs, plugins};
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

fn install_dir() -> Result<PathBuf> {
    let root =
        PathBuf::from(env::var_os("LOCALAPPDATA").context("缺少本地目录")?).join("SaveMyLiver");
    let exe = root.join("savemyliver.exe");
    ensure!(
        root == packs::home()?
            && packs::plain(&root)?.is_dir()
            && packs::plain(&exe)?.is_file()
            && env::current_exe()?.canonicalize()? == exe.canonicalize()?
            && packs::plain(&root.join("unins000.exe"))?.is_file(),
        "仅默认目录的安装版支持自动安装"
    );
    Ok(root)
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

fn metadata(client: &Client, endpoint: &str) -> Result<Value> {
    let res = client
        .get(format!("https://api.github.com/repos/{REPO}/{endpoint}"))
        .timeout(Duration::from_secs(20))
        .send()?
        .error_for_status()?;
    let mut data = Vec::new();
    res.take(1_048_577).read_to_end(&mut data)?;
    ensure!(data.len() <= 1_048_576, "更新信息过大");
    Ok(serde_json::from_slice(&data)?)
}

struct Asset {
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
        label: format!("测试版 {}", &head[..8]),
        hash,
        size,
        zipped: true,
        url: format!("https://tonkic.github.io/SaveMyLiver/updates/{artifact}.zip"),
    }))
}

struct Ready {
    setup: tempfile::TempPath,
    digest: String,
    label: String,
    checked: Instant,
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
    let response = client.get(&item.url).send()?.error_for_status()?;
    response.take(item.size + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == item.size && plugins::hash(&bytes) == item.hash,
        "更新包校验失败"
    );
    let mut setup = tempfile::Builder::new().suffix(".exe").tempfile_in(&dir)?;
    let digest = if item.zipped {
        let mut zip = zip::ZipArchive::new(io::Cursor::new(&bytes))?;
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
        setup.write_all(&bytes)?;
        item.hash
    };
    setup.as_file().sync_all()?;
    ensure!(sha(&mut setup.reopen()?)? == digest, "安装包校验失败");
    Ok(Ready {
        setup: setup.into_temp_path(),
        digest,
        label: item.label,
        checked: Instant::now(),
    })
}

fn queue_idle(reply: &Value) -> bool {
    let s = &reply["structured"];
    reply["is_error"] == false
        && s["queue"]["isRunning"] == false
        && s["queue"]["hasAbnormal"] == false
        && s["channels"].as_array().is_some_and(|rows| {
            rows.iter().all(|r| {
                r["queue"].is_null()
                    || (r["queue"]["isRunning"] == false && r["queue"]["hasAbnormal"] != true)
            })
        })
}

fn check(channel: Channel) -> Result<Option<Ready>> {
    let client = client()?;
    let Some(item) = latest(&client, channel).context("无法检查更新")? else {
        return Ok(None);
    };
    let root = install_dir().context("便携版或自定义目录请手动更新")?;
    stage(&client, item, &root)
        .context("下载或校验未通过，请稍后重试")
        .map(Some)
}

impl Ready {
    fn install(self, channel: Channel) -> Result<()> {
        let root = install_dir()?;
        ensure!(
            self.checked.elapsed() < INTERVAL && load()? == channel,
            "更新已过期"
        );
        let state = crate::admin::state(&json!({}))?;
        ensure!(
            state["markers"]
                .as_object()
                .is_some_and(|m| m.values().all(|v| *v == false))
                && crate::scripts::patrol::summaries(&root)?.is_empty(),
            "仍有任务待处理"
        );
        // If Yomori isn't installed/running, the installer confirms its absence separately.
        let snapshot = Local::new()
            .and_then(|api| api.raw_call("yomori_status", json!({"log_lines":0}), Some(3)));
        let idle = snapshot.as_ref().is_ok_and(queue_idle);
        ensure!(snapshot.is_err() || idle, "队列正在运行或状态不明");
        ensure!(
            packs::plain(&root.join("updates"))?.is_dir(),
            "更新目录无效"
        );
        let mut locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&self.setup)?;
        ensure!(
            locked.metadata()?.len() <= MAX && sha(&mut locked)? == self.digest,
            "安装包已改变"
        );
        let path = root.join("updates/SaveMyLiver-Setup.exe");
        drop(locked);
        self.setup.persist(&path)?;
        let mut locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)?;
        ensure!(
            locked.metadata()?.len() <= MAX && sha(&mut locked)? == self.digest,
            "安装包已改变"
        );
        let child = Command::new(&path)
            .current_dir(&root)
            .args([
                "/VERYSILENT",
                "/NORESTART",
                "/SUPPRESSMSGBOXES",
                "/SP-",
                "/NOCLOSEAPPLICATIONS",
                "/SMLUPDATE=1",
            ])
            .arg(format!("/DIR={}", root.display()))
            .env("SML_QUEUE_IDLE", if idle { "1" } else { "0" })
            .creation_flags(0x08000000)
            .spawn()?;
        drop(child); // Inno checks for an unlocked executable after the manager exits.
        Ok(())
    }
}

pub(super) struct Updates {
    channel: Channel,
    next: Option<Instant>,
    pending: Option<Receiver<Result<Option<Ready>>>>,
    ready: Option<Ready>,
    status: String,
}

impl Updates {
    pub(super) fn new() -> Self {
        let choice = load();
        let valid = choice.is_ok();
        Self {
            channel: choice.unwrap_or_default(),
            next: valid.then(Instant::now),
            pending: None,
            ready: None,
            status: if valid {
                String::new()
            } else {
                "设置无法读取，请重新选择版本".into()
            },
        }
    }

    fn start(&mut self) {
        let channel = self.channel;
        let (tx, rx) = mpsc::channel();
        self.ready = None;
        self.pending = Some(rx);
        self.status = "正在检查并下载可用更新…".into();
        std::thread::spawn(move || {
            let _ = tx.send(check(channel));
        });
    }

    pub(super) fn tick(&mut self, ctx: &egui::Context) {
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
                Ok(Some(ready)) => {
                    let text = format!(
                        "{} 已就绪。退出时若有任务或 MCP 占用，将推迟安装。",
                        ready.label
                    );
                    self.ready = Some(ready);
                    text
                }
                Ok(None) => "已是所选通道的最新版本".into(),
                Err(e) => e
                    .chain()
                    .find(|cause| cause.is::<reqwest::Error>())
                    .map_or_else(
                        || format!("{e:#}"),
                        |_| "无法获取更新，请检查网络或稍后重试".into(),
                    ),
            };
        }
        if let Some(next) = self.next {
            if next <= Instant::now() {
                self.start();
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(next.saturating_duration_since(Instant::now()));
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        controls::group_heading(ui, "软件更新");
        controls::card(ui, |ui| {
            let sha = BUILD.and_then(|s| s.get(..8)).unwrap_or("未知提交");
            let kind = match KIND {
                Some("beta") => "测试版",
                Some("stable") => "正式版",
                _ => "源码版",
            };
            caption(ui, format!("当前 {kind} {VERSION} · {sha}"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = 32.;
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
                                self.start();
                            }
                            Err(_) => self.status = "无法保存版本选择".into(),
                        }
                    }
                }
                if ui
                    .add_enabled(self.pending.is_none(), egui::Button::new("检查更新"))
                    .clicked()
                {
                    self.start();
                }
            });
            caption(
                ui,
                if self.channel == Channel::Beta {
                    "跟随 GitHub 主线，可能不稳定。空闲退出时自动安装。"
                } else {
                    "跟随正式发布，空闲退出时自动安装。"
                },
            );
            ui.label(&self.status);
            if self.channel == Channel::Stable && KIND == Some("beta") {
                ui.hyperlink_to(
                    "查看正式版",
                    format!("https://github.com/{REPO}/releases/latest"),
                );
            }
        });
    }

    pub(super) fn on_exit(&mut self) {
        if let Some(ready) = self.ready.take()
            && let Err(err) = ready.install(self.channel)
        {
            eprintln!("已推迟更新：{err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_or_unknown_queues_block_updates() {
        let mut reply = json!({"is_error":false,"structured":{"queue":{"isRunning":false,"hasAbnormal":false},"channels":[{}]}});
        assert!(queue_idle(&reply));
        assert!(!queue_idle(&Value::Null));
        reply["structured"]["channels"][0]["queue"] = json!({"isRunning":true});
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
                ready: None,
                status: "正在检查并下载可用更新…".into(),
            };
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        updates.show(ui);
                        assert!(screen.contains_rect(ui.min_rect()));
                    });
                },
            );
        }
    }
}

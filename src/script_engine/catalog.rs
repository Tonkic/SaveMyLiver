use super::files;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    path::{Path, PathBuf},
};

mod program;
use program::Program;
#[cfg(windows)]
pub(crate) use program::ProgramReview;
#[cfg(test)]
pub(super) use program::arguments;

pub(super) struct Launch {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub linked: bool,
    pub pins: Vec<File>,
}

const MEMBERS: [(&str, u64); 3] = [
    ("task.json", 4096),
    ("config.json", 256 * 1024),
    ("runner.exe", 64 * 1024 * 1024),
];
const MAX_TASKS: usize = 128;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    task_id: String,
    name: String,
    version: u64,
}

/// Local review card only. Send just task_id and digest over the agent protocol.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Task {
    pub task_id: String,
    pub name: String,
    pub version: u64,
    pub config_sha256: String,
    pub program_sha256: String,
    pub digest: String,
}

fn valid_id(id: &str) -> bool {
    crate::queue::token(id)
        && id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && !id.bytes().any(|c| c.is_ascii_uppercase())
}
fn valid_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn check_members(dir: &Path) -> Result<()> {
    let mut seen = BTreeSet::new();
    for entry in fs::read_dir(dir)? {
        let name = entry?.file_name();
        ensure!(
            MEMBERS
                .iter()
                .any(|(expected, _)| name.to_str() == Some(*expected))
                && seen.insert(name),
            "任务目录含未审阅文件"
        );
    }
    ensure!(seen.len() == MEMBERS.len(), "任务文件不完整");
    Ok(())
}

struct Package {
    task: Task,
    bytes: Vec<Vec<u8>>,
    pins: Vec<File>,
}

fn load(dir: &Path) -> Result<Package> {
    let mut pins = files::directories(dir, false)?;
    check_members(dir)?;
    let mut bytes = Vec::new();
    for (name, max) in MEMBERS {
        let (pin, data) = files::read(&dir.join(name), max)?;
        pins.push(pin);
        bytes.push(data);
    }
    parse_package(bytes, pins)
}

fn parse_package(bytes: Vec<Vec<u8>>, pins: Vec<File>) -> Result<Package> {
    let manifest: Manifest =
        serde_json::from_slice(&bytes[0]).map_err(|_| anyhow::anyhow!("无效任务清单"))?;
    ensure!(
        valid_id(&manifest.task_id)
            && manifest.version > 0
            && !manifest.name.trim().is_empty()
            && manifest.name.len() <= 96
            && !manifest.name.chars().any(char::is_control),
        "任务标识、名称或版本无效"
    );
    ensure!(
        serde_json::from_slice::<serde_json::Value>(&bytes[1]).is_ok_and(|v| v.is_object()),
        "配置必须是 JSON 对象"
    );
    // Format screen only. Trust comes from an independently reviewed digest,
    // never from a PE header, a filename, or a self-declared publisher.
    check_image(&bytes[2])?;
    let mut sum = Sha256::new();
    sum.update(b"sml-builtin-v1\0");
    let hashes: Vec<_> = bytes.iter().map(Sha256::digest).collect();
    for hash in &hashes {
        sum.update(hash);
    }
    let task = Task {
        task_id: manifest.task_id,
        name: manifest.name,
        version: manifest.version,
        config_sha256: format!("{:x}", hashes[1]),
        program_sha256: format!("{:x}", hashes[2]),
        digest: format!("{:x}", sum.finalize()),
    };
    Ok(Package { task, bytes, pins })
}

/// Local GUI only. Never expose paths or install/review through MCP.
pub(crate) fn inspect(dir: &Path) -> Result<Task> {
    Ok(load(dir)?.task)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    task_id: String,
    digest: String,
    version: u64,
    enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    program: Option<Program>,
}
impl Entry {
    fn matches(&self, task: &Task) -> bool {
        self.enabled
            && self.task_id == task.task_id
            && self.digest == task.digest
            && self.version == task.version
    }
}

pub(crate) struct Store {
    pub(super) root: PathBuf,
    stop: PathBuf,
    _parents: Vec<File>,
}

impl Store {
    #[cfg(windows)]
    pub(crate) fn open() -> Result<Self> {
        Self::at(&crate::local_paths::home()?)
    }

    pub(super) fn at(home: &Path) -> Result<Self> {
        let root = home.join("local").join("builtin-v1");
        let pins = files::directories(&root.join("objects"), true)?;
        Ok(Self {
            root,
            stop: home.join("STOP"),
            _parents: pins,
        })
    }

    pub(super) fn ready(&self) -> Result<()> {
        ensure!(files::absent(&self.stop)?, "已暂停");
        Ok(())
    }

    pub(super) fn object(&self, digest: &str) -> PathBuf {
        self.root.join("objects").join(digest)
    }

    pub(super) fn lock(&self) -> Result<File> {
        let lock = files::open(
            &self.root.join("catalog.lock"),
            File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false),
        )?;
        lock.try_lock()?;
        Ok(lock)
    }

    fn index(&self) -> Result<Vec<Entry>> {
        let path = self.root.join("catalog.json");
        if files::absent(&path)? {
            return Ok(Vec::new());
        }
        let (_, bytes) = files::read(&path, 256 * 1024)?;
        let entries: Vec<Entry> =
            serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("本地任务索引损坏"))?;
        let mut seen = BTreeSet::new();
        ensure!(
            entries.len() <= MAX_TASKS
                && entries.iter().all(|e| valid_id(&e.task_id)
                    && valid_digest(&e.digest)
                    && e.version > 0
                    && seen.insert(&e.task_id)),
            "本地任务索引冲突"
        );
        Ok(entries)
    }

    fn publish(&self, entries: &[Entry]) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(&self.root)?;
        serde_json::to_writer(&mut file, entries)?;
        ensure!(
            file.as_file().metadata()?.len() <= 256 * 1024,
            "本机任务清单过大"
        );
        file.as_file().sync_all()?;
        file.persist(self.root.join("catalog.json"))
            .map_err(|e| e.error)?;
        Ok(())
    }
    /// Build a detached, disabled-by-construction proposal. The active catalog and
    /// approved task list are never changed. Only the GUI can install a revision.
    pub(crate) fn config_variant(
        &self,
        id: &str,
        base: &str,
        changes: &serde_json::Value,
        reviewed: Option<&str>,
    ) -> Result<Task> {
        ensure!(valid_id(id) && valid_digest(base), "无效任务或摘要");
        let _lock = self.lock()?;
        self.ready()?;
        self.enabled(id, base)?;
        let original = load(&self.object(base))?;
        ensure!(
            original.task.task_id == id && original.task.digest == base,
            "任务内容已变化"
        );
        let changes = changes.as_object().context("需要配置变更对象")?;
        ensure!(
            (1..=32).contains(&changes.len()),
            "仅允许修改 1 至 32 个配置项"
        );
        let mut config: serde_json::Value = serde_json::from_slice(&original.bytes[1])?;
        for (key, value) in changes {
            ensure!(crate::queue::token(key), "需要顶层配置项名称");
            let item = config.get_mut(key).context("配置项不存在")?;
            ensure!(
                (item.is_boolean() && value.is_boolean())
                    || (item.is_u64() && value.as_u64().is_some_and(|v| u32::try_from(v).is_ok())),
                "仅允许同类型开关或非负整数"
            );
            *item = value.clone();
        }
        let mut bytes = original.bytes;
        ensure!(
            config != serde_json::from_slice::<serde_json::Value>(&bytes[1])?,
            "配置没有变化"
        );
        let version = original
            .task
            .version
            .checked_add(1)
            .context("任务版本溢出")?;
        bytes[0] = serde_json::to_vec(
            &serde_json::json!({"task_id":id,"name":original.task.name,"version":version}),
        )?;
        bytes[1] = serde_json::to_vec(&config)?;
        ensure!(
            bytes[0].len() <= 4096 && bytes[1].len() <= 256 * 1024,
            "任务配置超限"
        );
        let proposal = parse_package(bytes, original.pins)?;
        if let Some(expected) = reviewed {
            ensure!(proposal.task.digest == expected, "配置预览已变化");
            let folder = self.root.join("config-drafts");
            let _pins = files::directories(&folder, true)?;
            let dest = folder.join(expected);
            if files::absent(&dest)? {
                let stage = tempfile::tempdir_in(&folder)?;
                {
                    let _stage = files::directories(stage.path(), false)?;
                    for ((name, _), data) in MEMBERS.into_iter().zip(&proposal.bytes) {
                        files::write_new(&stage.path().join(name), data)?;
                    }
                }
                self.ready()?;
                fs::rename(stage.path(), &dest)?;
                let _ = stage.keep();
            }
            ensure!(inspect(&dest)? == proposal.task, "配置草稿校验失败");
        }
        Ok(proposal.task)
    }

    /// expected is a trusted, independently pinned package digest. previous is
    /// the exact installed digest for upgrades, never a wildcard.
    pub(crate) fn install(
        &self,
        dir: &Path,
        expected: &str,
        previous: Option<&str>,
    ) -> Result<Task> {
        let package = load(dir)?;
        let task = package.task;
        ensure!(task.digest == expected, "任务包与信任摘要不符");
        let _lock = self.lock()?;
        let mut entries = self.index()?;
        let existing = entries.iter().find(|e| e.task_id == task.task_id);
        ensure!(
            existing.is_none_or(|e| e.program.is_none()),
            "该标识已用于本机程序"
        );
        ensure!(
            existing.map(|e| e.digest.as_str()) == previous
                && existing.is_none_or(|e| task.version > e.version
                    || (task.digest == e.digest && task.version == e.version)),
            "当前版本变化或禁止降级"
        );
        entries.retain(|e| e.task_id != task.task_id);
        ensure!(entries.len() < MAX_TASKS, "本地任务过多");
        let dest = self.object(expected);
        if files::absent(&dest)? {
            let stage = tempfile::tempdir_in(self.root.join("objects"))?;
            {
                let _pins = files::directories(stage.path(), false)?;
                for ((name, _), data) in MEMBERS.into_iter().zip(&package.bytes) {
                    files::write_new(&stage.path().join(name), data)?;
                }
            }
            fs::rename(stage.path(), &dest)?;
            let _ = stage.keep();
        }
        let installed = load(&dest)?;
        ensure!(installed.task == task, "安装内容已变化");
        entries.push(Entry {
            task_id: task.task_id.clone(),
            digest: task.digest.clone(),
            version: task.version,
            enabled: true,
            program: None,
        });
        self.publish(&entries)?;
        Ok(task)
    }

    // The enabled list deliberately omits disabled tasks. Pin the installed
    // digest at preview time so re-enabling still checks for concurrent edits.
    pub(crate) fn installed_digest(&self, id: &str) -> Result<Option<String>> {
        let _lock = self.lock()?;
        Ok(self
            .index()?
            .into_iter()
            .find(|row| row.task_id == id)
            .map(|row| row.digest))
    }

    pub(crate) fn disable(&self, id: &str, digest: &str) -> Result<()> {
        let _lock = self.lock()?;
        let mut entries = self.index()?;
        let entry = entries
            .iter_mut()
            .find(|e| e.task_id == id && e.digest == digest)
            .context("任务已变化")?;
        entry.enabled = false;
        self.publish(&entries)
    }

    pub(crate) fn list(&self) -> Result<Vec<Task>> {
        let _lock = self.lock()?;
        self.index()?
            .into_iter()
            .filter(|e| e.enabled)
            .map(|e| {
                let task = match &e.program {
                    Some(p) => p.card(e.version)?,
                    None => inspect(&self.object(&e.digest))?,
                };
                ensure!(e.matches(&task), "已安装任务内容变化");
                Ok(task)
            })
            .collect()
    }

    pub(super) fn enabled(&self, id: &str, digest: &str) -> Result<()> {
        ensure!(
            self.index()?
                .iter()
                .any(|e| e.enabled && e.task_id == id && e.digest == digest),
            "任务未启用或摘要变化"
        );
        Ok(())
    }

    // Production callers hold catalog.lock until the suspended child resumes.
    pub(super) fn reviewed(&self, id: &str, digest: &str, approved: &[Task]) -> Result<Launch> {
        let entry = self
            .index()?
            .into_iter()
            .find(|e| e.task_id == id && e.digest == digest && e.enabled)
            .context("任务未启用或版本已变")?;
        let task = approved
            .iter()
            .find(|t| t.task_id == id && t.digest == digest)
            .context("分身未核准该任务")?;
        if let Some(p) = entry.program {
            ensure!(p.card(entry.version)? == *task, "本机程序登记已变化");
            return p.bind();
        }
        let package = load(&self.object(digest))?;
        ensure!(&package.task == task, "审阅内容已变化");
        Ok(Launch {
            exe: self.object(digest).join("runner.exe"),
            args: Vec::new(),
            linked: false,
            pins: package.pins,
        })
    }
}

fn check_image(exe: &[u8]) -> Result<()> {
    ensure!(
        exe.len() >= 64 && exe.starts_with(b"MZ"),
        "仅接受独立的 x64 程序"
    );
    let offset = u32::from_le_bytes(exe[60..64].try_into()?) as usize;
    let pe = exe.get(offset..).context("无效程序头")?;
    ensure!(
        offset >= 64
            && pe.len() >= 24
            && pe.starts_with(b"PE\0\0\x64\x86")
            && u16::from_le_bytes([pe[22], pe[23]]) & 0x2002 == 2,
        "不支持的程序类型"
    );
    Ok(())
}

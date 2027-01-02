//! Local references are configured offline, never sent to the session agent.
mod proposal;
use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Program {
    exe: PathBuf,
    args: Vec<String>,
    sha256: String,
}

#[derive(Clone)]
pub(crate) struct ProgramReview {
    pub task: Task,
    program: Program,
    previous: Option<(String, bool)>,
}

pub(in crate::script_engine) fn arguments(raw: &str) -> Result<Vec<String>> {
    ensure!(
        raw.len() <= 1024 && !raw.chars().any(char::is_control),
        "参数包含控制字符或过长"
    );
    let args: Vec<_> = raw
        .split(' ')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    ensure!(
        args.len() <= 32
            && args.iter().all(|arg| arg.len() <= 128
                && arg
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.=".contains(&c))),
        "仅支持用空格分隔的简单参数"
    );
    Ok(args)
}

fn location(exe: &Path) -> Result<(&Path, &str)> {
    let name = exe
        .file_name()
        .and_then(|s| s.to_str())
        .context("需要程序文件名")?;
    let raw = exe.to_str().context("无效的程序路径")?;
    ensure!(
        exe.is_absolute()
            && exe
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            && raw.encode_utf16().count() < 260
            && !raw
                .chars()
                .any(|c| c.is_control()
                    || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            && !name.contains([':', '"'])
            && name.len() <= 96,
        "需要本地 EXE"
    );
    let stem = exe
        .file_stem()
        .and_then(|s| s.to_str())
        .context("无效程序名")?
        .to_ascii_lowercase();
    ensure!(
        !matches!(
            stem.as_str(),
            "cmd"
                | "powershell"
                | "pwsh"
                | "wscript"
                | "cscript"
                | "mshta"
                | "rundll32"
                | "regsvr32"
                | "explorer"
                | "savemyliver"
                | "python"
                | "pythonw"
                | "node"
                | "bash"
                | "wsl"
        ),
        "请选择助手本身，不支持命令解释器或系统启动器"
    );
    Ok((exe.parent().context("工作目录不存在")?, name))
}

fn image(exe: &Path) -> Result<(String, Vec<File>)> {
    let (dir, _) = location(exe)?;
    let mut pins = files::directories(dir, false)?;
    let (file, bytes) = files::read(exe, 64 * 1024 * 1024)?;
    check_image(&bytes)?;
    pins.push(file);
    Ok((format!("{:x}", Sha256::digest(&bytes)), pins))
}

impl Program {
    pub(super) fn card(&self, version: u64) -> Result<Task> {
        let (_, name) = location(&self.exe)?;
        ensure!(
            arguments(&self.args.join(" "))? == self.args
                && valid_digest(&self.sha256)
                && version > 0,
            "已登记程序的参数或校验码无效"
        );
        let path = self.exe.to_str().context("无效程序路径")?;
        let path_hash = format!("{:x}", Sha256::digest(path.to_lowercase().as_bytes()));
        let task_id = format!("exe-{}", &path_hash[..32]);
        let binding = serde_json::to_vec(&("sml-program-v1", path, &self.args, version))?;
        let config_sha256 = format!("{:x}", Sha256::digest(&binding));
        let digest = format!(
            "{:x}",
            Sha256::new()
                .chain_update(&binding)
                .chain_update(self.sha256.as_bytes())
                .finalize()
        );
        Ok(Task {
            task_id,
            name: name.into(),
            version,
            program_sha256: self.sha256.clone(),
            config_sha256,
            digest,
        })
    }
    pub(super) fn bind(&self) -> Result<Launch> {
        let (hash, pins) = image(&self.exe)?;
        ensure!(hash == self.sha256, "程序已更新，需重新登记并授权");
        Ok(Launch {
            exe: self.exe.clone(),
            args: self.args.clone(),
            linked: true,
            pins,
        })
    }
}

#[cfg(windows)]
impl ProgramReview {
    pub(crate) fn details(&self) -> String {
        self.program.details()
    }
}
#[cfg(windows)]
impl Program {
    fn details(&self) -> String {
        format!(
            "本机程序：{}\n固定参数：{}\n工作目录为程序所在目录。程序依赖和内部设置可能变化，请核对来源及消耗。",
            self.exe.display(),
            self.args.join(" ")
        )
    }
}

impl Store {
    pub(crate) fn preview_program(&self, exe: &Path, raw: &str) -> Result<ProgramReview> {
        let args = arguments(raw)?;
        let (sha256, _pins) = image(exe)?;
        let program = Program {
            exe: exe.to_owned(),
            args,
            sha256,
        };
        let mut task = program.card(1)?;
        let _lock = self.lock()?;
        let mut previous = None;
        if let Some(old) = self
            .index()?
            .into_iter()
            .find(|e| e.task_id == task.task_id)
        {
            ensure!(old.program.is_some(), "与已安装的脚本包冲突");
            task = program.card(old.version)?;
            if !old.enabled || old.digest != task.digest {
                task = program.card(old.version.checked_add(1).context("本机程序版本溢出")?)?;
            }
            previous = Some((old.digest, old.enabled));
        }
        Ok(ProgramReview {
            task,
            program,
            previous,
        })
    }

    pub(crate) fn register_program(&self, review: &ProgramReview) -> Result<()> {
        self.commit_program(review, || Ok(()))
    }

    fn commit_program(
        &self,
        review: &ProgramReview,
        authorize: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let _lock = self.lock()?;
        self.ready()?;
        for row in fs::read_dir(&self.root)? {
            ensure!(
                !row?.file_name().to_string_lossy().ends_with(".pending"),
                "本机任务仍在运行或等待释放"
            );
        }
        let task = &review.task;
        let mut entries = self.index()?;
        let old = entries.iter().find(|e| e.task_id == task.task_id);
        ensure!(
            old.map(|e| (&e.digest, e.enabled))
                == review
                    .previous
                    .as_ref()
                    .map(|(digest, enabled)| (digest, *enabled))
                && old.is_none_or(
                    |e| e.program.is_some() && (e.matches(task) || e.version < task.version)
                )
                && review.program.card(task.version)? == *task,
            "登记内容已变化"
        );
        let _launch = review.program.bind()?;
        entries.retain(|e| e.task_id != task.task_id);
        ensure!(entries.len() < MAX_TASKS, "任务过多");
        entries.push(Entry {
            task_id: task.task_id.clone(),
            digest: task.digest.clone(),
            version: task.version,
            enabled: true,
            program: Some(review.program.clone()),
        });
        authorize()?;
        self.ready()?;
        self.publish(&entries)
    }

    #[cfg(windows)]
    pub(crate) fn approval_details(&self, task: &Task) -> Result<String> {
        let _lock = self.lock()?;
        let row = self
            .index()?
            .into_iter()
            .find(|e| e.matches(task))
            .context("任务已变化")?;
        if let Some(program) = row.program {
            ensure!(program.card(task.version)? == *task, "登记摘要不匹配");
            return Ok(program.details());
        }
        Ok("已安装脚本包".into())
    }
}

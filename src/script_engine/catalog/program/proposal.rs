//! Configuration only. A registration is not a session approval or a run request.
use super::{Program, Store, arguments, files, valid_digest};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

impl Store {
    fn proposed_program(&self, request: &Value) -> Result<Program> {
        let invalid = |_| anyhow::anyhow!("程序提案格式无效");
        match (request.get("program"), request.get("draft_id")) {
            (Some(value), None) => serde_json::from_value(value.clone()).map_err(invalid),
            (None, Some(value)) => {
                let id = value
                    .as_str()
                    .filter(|s| valid_digest(s))
                    .context("无效提案摘要")?;
                let dir = self
                    .root
                    .parent()
                    .context("缺少本机目录")?
                    .join("program-proposals");
                let _pins = files::directories(&dir, false)?;
                let (_, bytes) = files::read(&dir.join(format!("{id}.json")), 8192)?;
                ensure!(
                    format!("{:x}", Sha256::digest(&bytes)) == id,
                    "提案内容已变化"
                );
                serde_json::from_slice(&bytes).map_err(invalid)
            }
            _ => anyhow::bail!("需要唯一的程序提案"),
        }
    }

    pub(crate) fn configure_program(
        &self,
        request: &Value,
        reviewed: Option<(&str, &str)>,
        authorize: impl Fn() -> Result<()>,
    ) -> Result<Value> {
        authorize()?;
        self.ready()?;
        let program = self.proposed_program(request)?;
        let raw = program.args.join(" ");
        ensure!(
            valid_digest(&program.sha256) && arguments(&raw)? == program.args,
            "请核对程序哈希和固定参数"
        );
        let review = self.preview_program(&program.exe, &raw)?;
        let task = &review.task;
        ensure!(program.sha256 == task.program_sha256, "程序文件与提案不符");
        let (base, change) = match &review.previous {
            None => ("absent", "add"),
            Some((_, false)) => anyhow::bail!("程序已停用，不能自动恢复"),
            Some((old, true)) if old == &task.digest => (old.as_str(), "none"),
            Some((old, true)) => (old.as_str(), "update"),
        };
        let mut saved = false;
        if let Some((expected, digest)) = reviewed {
            ensure!(
                expected == base && digest == task.digest,
                "清单或程序已变化，请重新预览"
            );
            if change != "none" {
                self.commit_program(&review, authorize)?;
                saved = true;
            }
        }
        let registered = saved || change == "none";
        if registered {
            ensure!(
                self.list()?.contains(task),
                "登记回读不一致，请核对清单，勿重复提交"
            );
        }
        Ok(
            json!({"provider":"builtin", "kind":"program", "task_id":task.task_id,
            "name":task.name,"version":task.version,"program_sha256":task.program_sha256,
            "digest":task.digest,"expected_base":base,"change":change,"saved":saved,
            "registered":registered,"input_authorized":false,"started":false}),
        )
    }
}

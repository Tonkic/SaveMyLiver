//! Observe only the outstanding operation. Time spent waiting is not transfer progress.
use super::*;

pub(super) fn same_operation(previous: &Value, next: &Value) -> bool {
    previous["pending"] == true
        && next["pending"] == true
        && crate::queue::digest(&previous["digest"])
        && [
            "digest",
            "channel_id",
            "operation_id",
            "change",
            "recipe",
            "task_id",
        ]
        .iter()
        .all(|&k| previous[k] == next[k])
}

fn percent(v: &Value) -> Option<u64> {
    v["download_percent"].as_u64().filter(|&n| n <= 100)
}

fn heading(v: &Value) -> &'static str {
    match v["state"].as_str() {
        Some("running") if v["operation_status"] == "cancelling" => "正在取消下载",
        Some("running") if v["operation_status"] == "queued" => "正在排队",
        Some("running") if v["operation_status"] == "installing" => "正在安装脚本",
        Some("running") if percent(v) == Some(100) => "等待安装确认",
        Some("running") => "正在下载脚本",
        Some("completed") => "下载已结束，请核对安装",
        Some("failed") if v["operation_status"] == "manual_required" => "需要手动完成安装",
        Some("failed")
            if matches!(
                v["operation_status"].as_str(),
                Some("cancelled" | "canceled")
            ) =>
        {
            "下载已取消"
        }
        Some("failed") => "下载或安装未成功",
        _ => "上次操作的结果待确认",
    }
}

#[derive(Default)]
pub(super) struct Transfer {
    changed: Option<Instant>,
    checked: Option<Instant>,
    reading: Option<Receiver<Result<Value>>>,
    failures: usize,
    replaced: bool,
}

impl Transfer {
    fn request(&mut self) {
        if self.reading.is_some() || self.replaced {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.reading = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(service::dispatch(
                "daily_update",
                json!({"action":"status"}),
            ));
        });
    }
    fn tick(&mut self, v: &mut Value) {
        let now = Instant::now();
        self.changed.get_or_insert(now);
        self.checked.get_or_insert(now);
        if let Some(rx) = &self.reading {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Ok(next)) if same_operation(v, &next) => {
                    if percent(v) != percent(&next)
                        || v["state"] != next["state"]
                        || v["operation_status"] != next["operation_status"]
                    {
                        self.changed = Some(now);
                    }
                    *v = next;
                    self.failures = 0;
                }
                Ok(Ok(_)) => self.replaced = true,
                _ => self.failures += 1,
            }
            self.reading = None;
            self.checked = Some(now);
        }
        if v["state"] == "running"
            && self.failures < 3
            && self
                .checked
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(3))
        {
            self.request();
        }
    }
}

impl Desktop {
    pub(super) fn pending_page(&mut self, ui: &mut Ui) {
        let transfer = &mut self.home.progress;
        let v = &mut self.home.review;
        if self.job.is_none() {
            transfer.tick(v);
        }
        if transfer.replaced {
            ui.heading("原操作记录已变化");
            ui.label("已停止跟踪。请重新查找方案，不要重复下载。");
            if primary_action(ui, "重新核对") {
                self.daily_job(Action::Discover);
            }
            return;
        }
        let project = &v["recipe"]["project_id"];
        let name = rows(&self.home.catalog["projects"])
            .iter()
            .find(|p| p["project_id"] == *project)
            .and_then(|p| p["name"].as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| project.as_str())
            .unwrap_or("上次操作");
        ui.heading(heading(v));
        caption(
            ui,
            format!(
                "{} · 分身 {}",
                name,
                v["channel_id"].as_str().unwrap_or("未知")
            ),
        );
        let running = v["state"] == "running";
        let failed = v["state"] == "failed";
        let completed = v["state"] == "completed";
        let same_channel = v["channel_id"] == self.home.channel;
        ui.add_space(8.);
        if running {
            if let Some(n) = percent(v) {
                ui.add(
                    egui::ProgressBar::new(n as f32 / 100.)
                        .text(format!("{n}%"))
                        .desired_width(ui.available_width()),
                );
            } else {
                ui.label("主控暂未提供下载百分比。");
            }
            let seconds = transfer.changed.map_or(0, |t| t.elapsed().as_secs());
            caption(ui, format!("当前进度已保持 {seconds} 秒"));
            if seconds >= 60 {
                ui.label("长时间没有新进度。请在 Yomori 检查下载源、镜像和网络；若已到 100%，请检查安装提示。无需重复提交。");
            }
        } else if failed {
            ui.label(match v["operation_status"].as_str() {
                Some("manual_required") => "请在 Yomori 查看安装提示并完成手动设置。",
                Some("hash_mismatch" | "invalid_package" | "incompatible_package") => {
                    "脚本包校验或兼容性检查未通过，请检查来源和版本。"
                }
                Some("rollback_failed") => "回滚失败，请在 Yomori 保留备份并核对安装目录。",
                Some("cancelled" | "canceled") => "请在 Yomori 确认本次操作已结束。",
                _ => "请在 Yomori 检查网络、镜像和安装结果。",
            });
        } else if completed {
            ui.label("继续将校验脚本是否已安装，不会自动创建或启动任务。");
        } else {
            ui.label("请在 Yomori 核对上次操作。未能确认是否结束，不会重复提交。");
        }
        if !same_channel {
            ui.label("这笔操作属于其他分身。请先回到原分身处理。");
        }
        if transfer.failures > 0 {
            ui.colored_label(
                controls::palette(ui).danger,
                "无法取得最新状态，以上为上次结果。请检查主控连接。",
            );
        }
        if running {
            caption(
                ui,
                if transfer.failures >= 3 {
                    "自动检查已暂停，请恢复连接后手动检查。"
                } else {
                    "每 3 秒自动检查 · 不会重新下载"
                },
            );
        }
        ui.add_enabled_ui(transfer.reading.is_none(), |ui| {
            if link(ui, "立即检查") {
                transfer.request();
            }
        });
        if transfer.reading.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
        }
        if transfer.failures == 0
            && transfer.reading.is_none()
            && same_channel
            && (completed || failed)
            && self.can_manage_daily(ui)
        {
            let button = if completed {
                "核对安装并继续"
            } else {
                "已核对结束，关闭记录并返回方案"
            };
            if primary_action(ui, button) {
                self.daily_job(Action::Resolve);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_or_replaced_receipt_cannot_finish_another_download() {
        let mut old = json!({"pending":true,"channel_id":"a","operation_id":"op","change":"download","recipe":{"project_id":"p"},"state":"running","digest":"a".repeat(64)});
        let mut done = old.clone();
        done["state"] = json!("completed");
        assert!(same_operation(&old, &done));
        old["operation_id"] = json!("other");
        assert!(!same_operation(&old, &done));
        assert!(!same_operation(&Value::Null, &Value::Null));
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(done)).unwrap();
        let mut transfer = Transfer {
            reading: Some(rx),
            ..Default::default()
        };
        transfer.tick(&mut old);
        assert!(transfer.replaced);
        assert_eq!(old["state"], "running");
    }
    #[test]
    fn no_fake_progress_or_completion() {
        assert_eq!(percent(&json!({"download_percent":101})), None);
        assert_eq!(percent(&json!({"download_percent":0})), Some(0));
        assert_eq!(percent(&json!({"state":"running"})), None);
        assert_eq!(
            heading(&json!({"state":"running","download_percent":100})),
            "等待安装确认"
        );
    }
}

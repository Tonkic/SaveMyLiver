use super::{RichText, Ui, Value, caption, egui};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn compact(r: &Value) -> bool {
    matches!(r["mode"].as_str(), Some("event_watch" | "event_execute"))
        && r["route"] != "slow"
        && !r["candidate"].is_string()
        && matches!(
            r["diagnosis"]["code"].as_str(),
            None | Some("cancelled" | "cancelled by user")
        )
        && (r["state"] == "confirmed"
            || (r["state"] == "stopped" && r["reason"] == "cancelled by user"))
}

pub(super) fn outcome(r: &Value) -> &'static str {
    match r["state"].as_str() {
        Some("running") if r["stopping"] == true => "正在停止",
        Some("running") if r["transition"]["state"] == "waiting" => "等待切换",
        Some("running") => "进行中",
        Some("stale") => "已停止更新，请检查游戏",
        Some("confirmed") if r["mode"] == "event_watch" => "演练结束",
        Some("confirmed") => "流程结束",
        Some("handoff" | "stopped") => {
            match r["diagnosis"]["code"].as_str().or(r["reason"].as_str()) {
                Some("preview" | "before_click" | "before_key") => "已暂停，未操作",
                Some("cancelled" | "cancelled by user") => "已手动停止",
                Some("release_uncertain" | "delivery_unconfirmed") => "结果不明，请勿重复操作",
                Some("unknown_screen" | "ambiguous_screen" | "unexpected_successor") => {
                    "画面未识别，请检查游戏"
                }
                Some("source_timeout") => "仍匹配原界面，请检查操作结果",
                Some("confirmation_timeout") => "未确认下一界面，请重新观察",
                Some("capture_failed") => "截图失败，请检查窗口",
                Some("target_moved" | "unstable_screen") => "等待画面稳定",
                Some("loop_blocked") => "重复操作已拦截",
                Some(
                    "source_still_visible"
                    | "changed_unconfirmed"
                    | "after_click_handoff"
                    | "after_key_handoff",
                ) => "已发送操作，请确认游戏结果",
                _ if r["route"] == "slow" => "活动中断，请检查游戏画面",
                _ if r["state"] == "handoff" => "已暂停，等待接手",
                _ => "已停止，原因见技术详情",
            }
        }
        _ => "暂无状态",
    }
}

fn elapsed(ms: u64) -> String {
    match ms {
        0..1000 => "不到 1 秒".into(),
        1000..60000 => format!("{} 秒", ms / 1000),
        _ => format!("{} 分 {} 秒", ms / 60000, ms / 1000 % 60),
    }
}

fn age(seconds: u64) -> String {
    match seconds {
        0..60 => "刚刚".into(),
        60..3600 => format!("{} 分钟前", seconds / 60),
        3600..86400 => format!("{} 小时前", seconds / 3600),
        _ => format!("{} 天前", seconds / 86400),
    }
}

pub(super) fn compact_meta(r: &Value) -> Option<String> {
    let mut info = Vec::new();
    if let Some(ms) = r["elapsed_ms"].as_u64() {
        info.push(elapsed(ms));
    }
    if let Some(ms) = r["updated_ms"].as_u64().filter(|v| *v > 0)
        && let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH)
        && let Some(delta) = now.as_secs().checked_sub(ms / 1000)
    {
        info.push(age(delta));
    }
    (!info.is_empty()).then(|| info.join(" · "))
}

pub(super) fn summary(ui: &mut Ui, title: &str, r: &Value) {
    let pal = super::controls::palette(ui);
    let (symbol, color) = match r["state"].as_str() {
        Some("confirmed") => (super::icon::CHECK_CIRCLE, pal.green),
        Some("running") => (super::icon::PULSE, pal.apple_blue),
        _ => (super::icon::WARNING_CIRCLE, pal.launch_orange),
    };
    let status = format!("{symbol} {}", outcome(r));
    ui.horizontal(|ui| {
        let left_w = (ui.available_width() - 124.).max(80.);
        super::controls::left_label(
            ui,
            left_w,
            22.,
            RichText::new(title).size(14.5).strong().color(pal.ink),
        )
        .on_hover_text(title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(status).size(13.).color(color));
        });
    });
    timing(ui, r);
}

pub(super) fn timing(ui: &mut Ui, r: &Value) {
    let pal = super::controls::palette(ui);
    let (mode, color) = match r["mode"].as_str() {
        Some("event_watch") => ("只读演练", pal.link_blue),
        Some("event_execute") => ("实机运行", pal.launch_orange),
        _ => ("活动记录", pal.muted),
    };
    let meta = compact_meta(r);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.;
        ui.label(RichText::new(mode).size(13.).color(color));
        if let Some(text) = meta {
            caption(ui, format!("· {} {text}", super::icon::CLOCK));
        }
    });
}

#[test]
fn activity_labels_distinguish_preview_and_uncertain_results() {
    use serde_json::json;
    assert!(outcome(&json!({"mode":"event_watch","state":"confirmed"})).contains("演练"));
    assert!(outcome(&json!({"state":"stopped","reason":"cancelled by user"})).contains("手动"));
    assert!(outcome(&json!({"state":"stale"})).contains("停止更新"));
    assert!(
        outcome(&json!({"state":"handoff","diagnosis":{"code":"release_uncertain"}}))
            .contains("请勿重复")
    );
    assert_eq!(elapsed(332), "不到 1 秒");
    assert_eq!(elapsed(62000), "1 分 2 秒");
    assert_eq!(age(86400), "1 天前");
}

#[test]
fn only_finished_history_collapses() {
    use serde_json::json;
    let mut record = json!({"mode":"event_execute","state":"confirmed"});
    assert!(compact(&record));
    for state in ["running", "handoff", "stale", "stopped"] {
        record["state"] = json!(state);
        assert!(!compact(&record));
    }
    record["reason"] = json!("cancelled by user");
    assert!(compact(&record));
    record["diagnosis"] = json!({"code":"release_uncertain"});
    assert!(!compact(&record));
    record["diagnosis"] = Value::Null;
    record["route"] = json!("slow");
    assert!(!compact(&record));
}

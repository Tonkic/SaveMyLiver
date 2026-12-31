//! A catalog row can expand for inspection without requesting a download.
use super::*;

fn action(item: &Value, local: Option<&Value>) -> Option<&'static str> {
    let version = |v: &Value| {
        v["version"]
            .as_str()
            .and_then(|s| semver::Version::parse(s).ok())
    };
    match local {
        None => Some("安装"),
        Some(row) if version(item) > version(row) => Some("更新"),
        _ => None,
    }
}

pub(super) fn row(
    ui: &mut Ui,
    item: &Value,
    local: Option<&Value>,
    expanded: &mut Option<String>,
) -> bool {
    let name = item["activity_name"].as_str().unwrap_or_default();
    let id = item["id"].as_str().unwrap_or_default();
    let action = action(item, local);
    let version = item["version"].as_str().unwrap_or_default();
    let mut sub = item["start_date"]
        .as_str()
        .map_or_else(|| format!("v{version}"), |date| format!("{date} 开始"));
    if action.is_none() {
        sub.push_str(" · 已安装");
    }
    let open = expanded.as_deref() == Some(id);
    let fetch = ui
        .horizontal(|ui| {
            let reserve = if action.is_some() {
                64. + surface::GAP
            } else {
                0.
            };
            let width = (ui.available_width() - reserve).max(1.);
            if card_row_header(ui, width, name, &sub, open) {
                *expanded = (!open).then(|| id.to_owned());
            }
            action.is_some_and(|label| {
                controls::outlined_pill(ui, label, true, true)
                    .on_hover_text(format!("下载并{label}：{name}"))
                    .clicked()
            })
        })
        .inner;
    if expanded.as_deref() == Some(id) {
        caption(ui, format!("{id} · v{version}"));
        let hash = item["sha256"].as_str().unwrap_or_default();
        ui.add(egui::Label::new(RichText::new(hash).monospace()).wrap());
    }
    fetch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspect_and_download_are_separate_even_with_long_titles() {
        let name = "测试活动".repeat(10);
        let item = json!({"id":"sample", "version":"1.10.0", "activity_name":name, "sha256":"a".repeat(64)});
        let older = json!({"version":"1.9.0"});
        assert_eq!(action(&item, Some(&item)), None);
        assert_eq!(action(&older, Some(&item)), None);
        for (local, label, dark) in [(None, "安装", false), (Some(&older), "更新", true)] {
            let ctx = egui::Context::default();
            theme_mode(&ctx, dark);
            let mut expanded = None;
            let mut frame = |events| {
                let mut fetch = false;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(340., 460.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            controls::list_panel(ui, |ui| {
                                fetch = row(ui, &item, local, &mut expanded);
                            });
                        });
                    },
                );
                (out, fetch, expanded.clone())
            };
            let (out, _, _) = frame(vec![]);
            let bounds = |label: &str| {
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label}"))
            };
            let button = bounds(label);
            let title = bounds(&name);
            assert!(title.right() < button.left() && button.right() < 340.);
            for (pos, download) in [(title.center(), false), (button.center(), true)] {
                let click = |pressed| egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                };
                assert!(!frame(vec![egui::Event::PointerMoved(pos), click(true)]).1);
                let (_, fetch, open) = frame(vec![click(false)]);
                assert_eq!(fetch, download);
                assert_eq!(open.as_deref(), Some("sample"));
            }
        }
    }
}

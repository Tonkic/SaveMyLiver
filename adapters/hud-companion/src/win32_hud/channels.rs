use super::*;

pub(super) fn tabs(
    canvas: &mut Canvas,
    hits: &mut HitMap,
    snap: &HudSnapshot,
    dpi: i32,
    hover: HitZone,
    fonts: &GpFontSet,
) -> Option<()> {
    let pal = snap.effective_palette();
    for (page, x, w, text) in [
        (HudView::Settings, 54., 84., "外观"),
        (HudView::Channels, 144., 108., "游戏通道"),
    ] {
        if page == HudView::Channels && snap.yomori_status.is_none() {
            continue;
        }
        let rc = RectF::new(sf(x, dpi), sf(9., dpi), sf(w, dpi), sf(32., dpi));
        let zone = HitZone::Page(page);
        let active = page == snap.view;
        canvas.fill_round_rect(
            rc,
            sf(9., dpi),
            if active {
                pal.primary_container
            } else {
                Rgba::new(255, 255, 255, if zone == hover { 36 } else { 12 })
            },
        );
        hits.push(zone, rc);
        GpSurface::attach(canvas)?.draw_text(
            fonts.label_lg,
            fonts.fmt_single_center,
            if active {
                pal.on_primary_container
            } else {
                pal.on_surface
            },
            text,
            rc,
        );
    }
    Some(())
}

pub(super) fn draw(
    canvas: &mut Canvas,
    hits: &mut HitMap,
    dpi: i32,
    hover: HitZone,
    fonts: &GpFontSet,
    pal: &ThemePalette,
) -> Option<()> {
    let (status, settings) = crate::desktop::snapshot()?;
    let rect = |x, y, w, h| RectF::new(sf(x, dpi), sf(y, dpi), sf(w, dpi), sf(h, dpi));
    let mut tile = |zone, rc| {
        canvas.fill_round_rect(
            rc,
            sf(10., dpi),
            Rgba::new(255, 255, 255, if zone == hover { 38 } else { 18 }),
        );
        hits.push(zone, rc);
    };
    let refresh = rect(298., 62., 76., 36.);
    tile(HitZone::RefreshChannels, refresh);
    let guide = rect(14., 446., 360., 38.);
    tile(HitZone::CopyGuide, guide);
    let copy = rect(14., 492., 176., 36.);
    let folder = rect(198., 492., 176., 36.);
    tile(HitZone::CopyConfig, copy);
    tile(HitZone::OpenFolder, folder);
    let row = |i: usize| 120. + i as f32 * 68.;
    let available = !settings.channels.is_empty();
    for (i, (game, _)) in menu::GAMES.iter().enumerate() {
        tile(
            if available {
                HitZone::Channel(game)
            } else {
                HitZone::None
            },
            rect(14., row(i), 360., 58.),
        );
    }
    let surf = GpSurface::attach(canvas)?;
    for (text, rc) in [
        ("刷新", refresh),
        ("复制 AI 每日配置提示词", guide),
        ("复制 MCP 配置", copy),
        ("打开安装目录", folder),
    ] {
        surf.draw_text(
            fonts.label_lg,
            fonts.fmt_single_center,
            pal.on_surface,
            text,
            rc,
        );
    }
    surf.draw_text(
        fonts.body_md,
        fonts.fmt_wrap,
        pal.on_surface,
        &status,
        rect(18., 58., 272., 46.),
    );
    for (i, (game, label)) in menu::GAMES.iter().enumerate() {
        let y = row(i);
        surf.draw_text(
            fonts.label_lg,
            fonts.fmt_single_left,
            pal.on_surface,
            label,
            rect(28., y, 148., 58.),
        );
        let name = settings
            .current
            .get(*game)
            .map(|s| s.strip_prefix("yomori:").unwrap_or(s))
            .map(|key| {
                settings
                    .channels
                    .get(key)
                    .map(String::as_str)
                    .unwrap_or(key)
            })
            .unwrap_or(if available {
                "未绑定"
            } else {
                "暂无可用通道"
            });
        surf.draw_text(
            fonts.body_md,
            fonts.fmt_single_right,
            pal.on_surface_variant,
            name,
            rect(178., y, 158., 58.),
        );
        if available {
            surf.draw_text(
                fonts.headline_sm,
                fonts.fmt_single_center,
                pal.primary,
                "›",
                rect(340., y, 26., 58.),
            );
        }
    }
    surf.draw_text(
        fonts.body_sm,
        fonts.fmt_wrap,
        pal.on_surface_variant,
        if available {
            "点游戏绑定通道；首次配置每日请复制下方提示词。"
        } else {
            "请在 Yomori 中开启 MCP 并添加通道，然后刷新。"
        },
        rect(18., 396., 352., 48.),
    );
    Some(())
}

use super::*;

/// 把天气详情画进胶囊的展开区。y0 是展开区在胶囊画布上的起点（物理像素）。
/// 这里不 build 新窗口、不 present，均由胶囊窗口统一处理。
pub fn draw_expanded(
    canvas: &Canvas,
    fonts: &Fonts,
    scale: f32,
    w: f32,
    section_h: f32,
    y0: f32,
    snap: &WeatherSnapshot,
    date: &str,
    scroll: f32,
    warn_expanded: bool,
) {
    let s = scale;
    // 天气内容从展开区顶部起算；预警条挪到最下方脚注之后，不再占用顶部、不再整体下移。
    let body = y0;
    let pad = 16.0 * s;
    let inner_w = w - pad * 2.0;
    canvas.fill_rect(0.0, y0, w, s.max(1.0), DIVIDER());
    // 2 倍字号时详情高于屏幕，滚动画布并裁到可见区，避免盖到胶囊外。
    canvas.push_clip(0.0, y0, w, section_h);

    if !snap.has_data() {
        let hint = if snap.error.is_empty() {
            "天气获取中…"
        } else {
            "天气暂不可用"
        };
        canvas.draw_text(
            hint,
            0.0,
            y0,
            w,
            section_h,
            fonts.body,
            fonts.center_format,
            TEXT_FAINT(),
        );
        // 即使实况未到，预警条也照常在最下方展示。
        let band_y = warning_band_top(y0, s, scroll);
        draw_warning_band(canvas, fonts, s, pad, inner_w, band_y, &snap.warnings, warn_expanded);
        canvas.pop_clip();
        return;
    }

    // 头行：城市 · 日期，右侧是本地取数时刻。
    let head = if date.is_empty() {
        snap.city.clone()
    } else {
        format!("{} · {}", snap.city, date)
    };
    canvas.draw_text(
        &head,
        pad,
        body + 4.0 * s,
        inner_w * 0.7,
        18.0 * s,
        fonts.body,
        fonts.format,
        TEXT(),
    );
    let stamp = format!("更新 {}", snap.updated);
    let stamp_w = canvas.measure_text(&stamp, fonts.tiny, fonts.format).ceil() + 2.0;
    canvas.draw_text(
        &stamp,
        w - pad - stamp_w,
        body + 4.0 * s,
        stamp_w,
        18.0 * s,
        fonts.tiny,
        fonts.format,
        TEXT_FAINT(),
    );

    // 实况：大温度 + 天气文案 + 风/湿度，右侧留一条暖色竖线做视觉锚点。
    let accent_bar = 3.0 * s;
    canvas.fill_rounded_rect(w - pad - accent_bar, body + 26.0 * s, accent_bar, 46.0 * s, accent_bar / 2.0, ACCENT());
    let temp = format!("{}°", snap.temp.trim_end_matches('°'));
    let temp_w = canvas.measure_text(&temp, fonts.clock, fonts.format).ceil() + 2.0;
    canvas.draw_text(
        &temp,
        pad,
        body + 22.0 * s,
        temp_w,
        42.0 * s,
        fonts.clock,
        fonts.format,
        ACCENT(),
    );
    canvas.draw_text(
        &snap.text,
        pad + temp_w + 8.0 * s,
        body + 32.0 * s,
        inner_w - temp_w - 24.0 * s,
        26.0 * s,
        fonts.body,
        fonts.format,
        TEXT(),
    );
    canvas.draw_text(
        &format!("{}  ·  {}", snap.wind, snap.humidity),
        pad,
        body + 64.0 * s,
        inner_w,
        16.0 * s,
        fonts.small,
        fonts.format,
        TEXT_DIM(),
    );

    canvas.fill_rect(pad, body + 86.0 * s, inner_w, s.max(1.0), DIVIDER());

    // 逐小时曲线。
    let chart_y = body + 92.0 * s - scroll;
    draw_hourly_chart(canvas, fonts, s, pad, chart_y, inner_w, &snap.hourly);

    canvas.fill_rect(pad, body + 182.0 * s - scroll, inner_w, s.max(1.0), DIVIDER());
    canvas.draw_text(
        "未来三天 · 全部数据",
        pad,
        body + 188.0 * s - scroll,
        inner_w,
        14.0 * s,
        fonts.small,
        fonts.format,
        TEXT_DIM(),
    );

    // 三列日卡：每列铺开 7d 接口解析出的全部 20 个字段。
    let gap = 8.0 * s;
    let card_w = (inner_w - gap * 2.0) / 3.0;
    let card_y = body + 206.0 * s - scroll;
    let card_h = 249.0 * s;
    // 两字标签 + 一点余量；26px 在放大展开字号后会把「白天」裁成「白…」。
    let label_w = 34.0 * s;
    let text_x = 6.0 * s;
    let row_h = 13.0 * s;
    for (i, day) in snap.daily.iter().take(3).enumerate() {
        let x = pad + (card_w + gap) * i as f32;
        canvas.fill_rounded_rect(x, card_y, card_w, card_h, 8.0 * s, CARD_BG());
        canvas.fill_rect(x + text_x, card_y + 4.0 * s, card_w - text_x * 2.0, s.max(1.0), DIVIDER());
        canvas.draw_text(
            &day.label(),
            x + text_x,
            card_y + 6.0 * s,
            card_w - text_x * 2.0,
            15.0 * s,
            fonts.small,
            fonts.format,
            if i == 0 { ACCENT() } else { TEXT_DIM() },
        );
        for (row, (label, value)) in day_rows(day).into_iter().enumerate() {
            let ry = card_y + (22.0 + row as f32 * 13.0) * s;
            canvas.draw_text(
                &label,
                x + text_x,
                ry,
                label_w,
                row_h,
                fonts.tiny,
                fonts.format,
                TEXT_FAINT(),
            );
            canvas.draw_text(
                &value,
                x + text_x + label_w + 2.0 * s,
                ry,
                card_w - text_x * 2.0 - label_w - 2.0 * s,
                row_h,
                fonts.tiny,
                fonts.format,
                TEXT(),
            );
        }
    }

    // 脚注：拿到数据才署名和风；错误只在请求失败时露出。
    let footer_y = body + 459.0 * s - scroll;
    if snap.error.is_empty() {
        canvas.draw_text(
            "数据来源：和风天气",
            pad,
            footer_y,
            inner_w,
            14.0 * s,
            fonts.tiny,
            fonts.format,
            TEXT_FAINT(),
        );
    } else {
        canvas.draw_text(
            &snap.error,
            pad,
            footer_y,
            inner_w,
            14.0 * s,
            fonts.tiny,
            fonts.format,
            ERROR_TEXT(),
        );
    }

    // 预警条：展开区最下方、脚注之后，固定预留高度；有预警就地展示，点击展开全文。
    let band_y = warning_band_top(y0, s, scroll);
    draw_warning_band(canvas, fonts, s, pad, inner_w, band_y, &snap.warnings, warn_expanded);
    canvas.pop_clip();
}

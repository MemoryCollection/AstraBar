use super::*;

pub fn one_line(canvas: &Canvas, fonts: &Fonts, text: &str, width: f32) -> String {
    let flat: String = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if canvas.measure_text(&flat, fonts.small, fonts.format) <= width {
        return flat;
    }
    let mut out = String::new();
    for ch in flat.chars() {
        let next = format!("{out}{ch}…");
        if canvas.measure_text(&next, fonts.small, fonts.format) > width {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

pub fn wrap_lines(canvas: &Canvas, fonts: &Fonts, text: &str, width: f32, max_lines: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for ch in text.chars() {
        let next = format!("{line}{ch}");
        if !line.is_empty() && canvas.measure_text(&next, fonts.small, fonts.format) > width {
            out.push(std::mem::take(&mut line));
            if out.len() >= max_lines {
                break;
            }
            line = ch.to_string();
        } else {
            line = next;
        }
    }
    if out.len() < max_lines && !line.is_empty() {
        out.push(line);
    }
    out.truncate(max_lines);
    if text.chars().count() > out.iter().map(|s| s.chars().count()).sum::<usize>() {
        if let Some(last) = out.last_mut() {
            last.push('…');
        }
    }
    out
}

/// 底部小按钮。
pub fn draw_button(canvas: &Canvas, fonts: &Fonts, rect: Rect, text: &str, accent: bool) {
    canvas.fill_rounded_rect(rect.x, rect.y, rect.w, rect.h, 6.0, if accent { crate::palette::clip_translate_bg() } else { crate::palette::clip_translate_plain() });
    canvas.draw_text(
        text,
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        fonts.tiny,
        fonts.center_format,
        if accent { TEXT() } else { DIM() },
    );
}

/// 画剪贴板面板。调用方用 layout() 做命中，几何完全一致。
#[allow(clippy::too_many_arguments)]
pub fn draw_panel(
    canvas: &Canvas,
    fonts: &Fonts,
    s: f32,
    w: f32,
    h: f32,
    y0: f32,
    history: &History,
    selected: Option<usize>,
    translation: Option<&str>,
    translating: bool,
    notice: &str,
    scroll: usize,
) {
    let layout = layout(
        s, w, h, y0,
        history.entries.len(),
        translation.is_some() || translating,
        scroll,
    );
    let pad = 14.0 * s;

    canvas.draw_text("剪贴板历史", pad, y0 + 2.0 * s, 130.0 * s, 28.0 * s, fonts.body_bold, fonts.format, TEXT());
    canvas.draw_text("点击条目复制", pad + 92.0 * s, y0 + 6.0 * s, 130.0 * s, 22.0 * s, fonts.tiny, fonts.format, FAINT());
    canvas.draw_text("×", layout.close.x, layout.close.y, layout.close.w, layout.close.h, fonts.body, fonts.center_format, FAINT());
    canvas.fill_rect(0.0, y0 + 32.0 * s, w, s.max(1.0), DIVIDER());

    for (i, rect) in layout.rows.iter().enumerate() {
        let index = layout.scroll + i;
        let Some(entry) = history.entries.get(index) else { break };
        let is_selected = Some(index) == selected;
        canvas.fill_rounded_rect(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            6.0 * s,
            if is_selected { SELECTED_BG() } else { ROW_BG() },
        );
        canvas.fill_rounded_rect(
            rect.x + 8.0 * s,
            rect.y + 10.0 * s,
            22.0 * s,
            22.0 * s,
            11.0 * s,
            if entry.pinned { crate::palette::clip_pin() } else { crate::palette::clip_chip() },
        );
        canvas.draw_text(
            &(index + 1).to_string(),
            rect.x + 8.0 * s,
            rect.y + 10.0 * s,
            22.0 * s,
            22.0 * s,
            fonts.tiny,
            fonts.center_format,
            if entry.pinned || is_selected { crate::palette::clip_chip_text() } else { DIM() },
        );
        let label = time_label(entry.ts, entry.pinned);
        let text_w = rect.w - 42.0 * s - 76.0 * s;
        canvas.draw_text(
            &one_line(canvas, fonts, &entry.text, text_w),
            rect.x + 36.0 * s,
            rect.y + 9.0 * s,
            text_w,
            26.0 * s,
            fonts.small,
            fonts.format,
            if is_selected { TEXT() } else { DIM() },
        );
        canvas.draw_text(
            &label,
            rect.x + rect.w - 70.0 * s,
            rect.y + 10.0 * s,
            62.0 * s,
            22.0 * s,
            fonts.tiny,
            fonts.format,
            FAINT(),
        );
    }
    if history.entries.is_empty() {
        canvas.draw_text(
            "复制任意文本后会出现在这里",
            pad,
            y0 + 120.0 * s,
            w - pad * 2.0,
            28.0 * s,
            fonts.body,
            fonts.center_format,
            FAINT(),
        );
    }
    if !layout.rows.is_empty() {
        // 右侧细滚动条：让用户一眼看出列表还能翻。
        let count = history.entries.len();
        let visible = layout.rows.len();
        if count > visible {
            let last = layout.rows.last().unwrap();
            let track_x = w - 5.0 * s;
            let track_y = layout.rows[0].y;
            let track_h = last.y + last.h - track_y;
            let thumb_h = (track_h * visible as f32 / count as f32)
                .max(10.0 * s)
                .min(track_h);
            let max_scroll = count - visible;
            let thumb_y = track_y + layout.scroll as f32 / max_scroll as f32 * (track_h - thumb_h);
            canvas.fill_rounded_rect(track_x, track_y, 2.0 * s, track_h, s, DIVIDER());
            canvas.fill_rounded_rect(track_x, thumb_y, 2.0 * s, thumb_h, s, ACCENT());
        }

        let below = count.saturating_sub(layout.scroll + visible);
        let hint = match (layout.scroll > 0, below > 0) {
            (false, true) => format!("另有 {} 条 · 滚轮向下查看", below),
            (true, true) => format!("上方 {} 条 · 下方还有 {} 条", layout.scroll, below),
            (true, false) => format!("上方 {} 条 · 已到底", layout.scroll),
            _ => String::new(),
        };
        if !hint.is_empty() {
            let last = layout.rows.last().unwrap();
            canvas.draw_text(
                &hint,
                pad,
                last.y + last.h + 2.0 * s,
                w - pad * 2.0 - 8.0 * s,
                16.0 * s,
                fonts.tiny,
                fonts.format,
                ACCENT(),
            );
        }
    }

    if let Some(translated) = translation {
        canvas.fill_rounded_rect(
            layout.result.x,
            layout.result.y,
            layout.result.w,
            layout.result.h,
            7.0 * s,
            CARD_BG(),
        );
        canvas.draw_text("译文", layout.result.x + 10.0 * s, layout.result.y + 4.0 * s, 60.0 * s, 18.0 * s, fonts.tiny, fonts.format, ACCENT());
        let lines = wrap_lines(canvas, fonts, translated, layout.result.w - 20.0 * s, 2);
        for (i, line) in lines.iter().enumerate() {
            canvas.draw_text(
                line,
                layout.result.x + 10.0 * s,
                layout.result.y + (22.0 + i as f32 * 16.0) * s,
                layout.result.w - 20.0 * s,
                16.0 * s,
                fonts.small,
                fonts.format,
                TEXT(),
            );
        }
        draw_button(canvas, fonts, layout.copy_result, "复制译文", false);
    } else if translating {
        canvas.draw_text(
            "翻译中…",
            pad,
            layout.result.y + 20.0 * s,
            w - pad * 2.0,
            24.0 * s,
            fonts.body,
            fonts.center_format,
            ACCENT(),
        );
    }

    draw_button(canvas, fonts, layout.translate, if translating { "请稍候" } else { "翻译选中" }, true);
    draw_button(canvas, fonts, layout.clear, "清空", false);
    if !notice.is_empty() {
        canvas.draw_text(
            notice,
            layout.clear.x + layout.clear.w + 8.0 * s,
            layout.clear.y,
            (w - pad - layout.clear.x - layout.clear.w - 8.0 * s).max(1.0),
            layout.clear.h,
            fonts.tiny,
            fonts.format,
            ACCENT(),
        );
    }
}

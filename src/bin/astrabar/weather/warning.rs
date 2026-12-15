use super::*;

/// 预警条实际高度（96 DPI 设计值）。收起态固定 60，展开态按预警条数增高；
/// 没有预警时也保留这 60，避免上下布局跳动。
pub fn warning_band_h(warnings: &[Warning], expanded: bool) -> f32 {
    if !expanded || warnings.is_empty() {
        return WARN_BAND_H;
    }
    let rows = warnings.len().min(MAX_SNAPSHOT_WARNINGS) as f32;
    let text_rows = if expanded { WARN_EXPANDED_TEXT_ROWS } else { WARN_TEXT_ROWS };
    let need = rows * (WARN_TITLE_H + WARN_TEXT_H * text_rows as f32 + 3.0);
    WARN_BAND_H.max(need + 8.0)
}

/// 展开预警全文时比收起态多占的高度（设计像素），用于扩大滚轮范围。
pub fn warning_band_extra(warnings: &[Warning], expanded: bool) -> f32 {
    warning_band_h(warnings, expanded) - WARN_BAND_H
}

/// 预警条顶端相对展开区起点（含滚动），绘制与命中共用同一几何。
pub fn warning_band_top(y0: f32, s: f32, scroll: f32) -> f32 {
    y0 + WARN_BAND_TOP * s - scroll
}

/// 命中预警条（可点区域为整行宽度），供胶囊展开态点击处理使用。
/// x/y/y0 均为胶囊窗口物理坐标；scroll 为天气详情当前滚动的物理像素。
pub fn hit_warning_band(
    x: f32,
    y: f32,
    w: f32,
    y0: f32,
    s: f32,
    scroll: f32,
    warnings: &[Warning],
    expanded: bool,
) -> bool {
    if warnings.is_empty() {
        return false;
    }
    let top = warning_band_top(y0, s, scroll);
    let h = warning_band_h(warnings, expanded) * s;
    x >= 0.0 && x <= w && y >= top && y <= top + h
}

/// 预警正文按宽度折成最多 WARN_TEXT_ROWS 行，返回拼接后的两行文本。
pub fn warn_text_rows(canvas: &Canvas, fonts: &Fonts, text: &str, max_w: f32, max_rows: usize) -> Vec<String> {
    let mut out = Vec::with_capacity(max_rows);
    let mut cur = String::new();
    let mut truncated = false;
    for ch in text.chars() {
        let mut candidate = cur.clone();
        candidate.push(ch);
        if !cur.is_empty() && canvas.measure_text(&candidate, fonts.tiny, fonts.format) > max_w {
            out.push(std::mem::take(&mut cur));
            cur.push(ch);
            if out.len() >= max_rows {
                // 后面还有文字没画：末行留省略号，而不是硬生生断在半个句子上。
                truncated = true;
                break;
            }
        } else {
            cur = candidate;
        }
    }
    if out.len() < max_rows && !cur.is_empty() {
        out.push(cur);
    }
    // 末行超宽（长单词）或被截断时，按实测宽度回退到省略号。
    if let Some(last) = out.last_mut() {
        if truncated || canvas.measure_text(last, fonts.tiny, fonts.format) > max_w {
            let ellipsis_w = canvas.measure_text("…", fonts.tiny, fonts.format);
            let mut trimmed = String::new();
            for ch in last.chars() {
                let mut candidate = trimmed.clone();
                candidate.push(ch);
                if canvas.measure_text(&candidate, fonts.tiny, fonts.format) + ellipsis_w > max_w {
                    break;
                }
                trimmed = candidate;
            }
            trimmed.push('…');
            *last = trimmed;
        }
    }
    out
}

/// 预警短标题：类型 + 等级 + 预警，避开接口里带发布单位和时间戳的长标题。
pub fn warning_title(w: &Warning) -> String {
    if w.type_name.is_empty() {
        w.title.clone()
    } else if w.level.is_empty() {
        format!("{}预警", w.type_name)
    } else {
        format!("{}{}预警", w.type_name, w.level)
    }
}

/// 右上角提示做成小胶囊按钮：有底色、居中文字，明确「可点」而不再是一行灰字。
pub fn draw_hint_pill(
    canvas: &Canvas,
    fonts: &Fonts,
    s: f32,
    pad: f32,
    inner_w: f32,
    y: f32,
    accent: u32,
    label: &str,
) {
    let bw = 66.0 * s;
    let bh = 19.0 * s;
    let x = pad + inner_w - 6.0 * s - bw;
    let bg = (accent & 0x00FF_FFFF) | 0x38_000000;
    canvas.fill_rounded_rect(x, y, bw, bh, bh / 2.0, bg);
    canvas.draw_text(label, x, y, bw, bh, fonts.tiny, fonts.center_format, accent);
}

/// 展开区顶部预警条：收起显示最高等级一条 + 展开按钮；展开就地铺开全部全文。
pub fn draw_warning_band(
    canvas: &Canvas,
    fonts: &Fonts,
    s: f32,
    pad: f32,
    inner_w: f32,
    y0: f32,
    warnings: &[Warning],
    expanded: bool,
) {
    if warnings.is_empty() {
        return;
    }
    let band_h = warning_band_h(warnings, expanded) * s;
    let accent = warning_accent(&warnings[0]);

    // 中性深色卡片底 + 左侧等级色竖条：比整块染成等级色更干净，也和逐时图表区分开。
    canvas.fill_rounded_rect(pad, y0 + 4.0 * s, inner_w, band_h - 8.0 * s, 9.0 * s, crate::palette::wx_band_bg());
    canvas.fill_rounded_rect(pad, y0 + 4.0 * s, 3.0 * s, band_h - 8.0 * s, 1.5 * s, accent);

    let icon = 20.0 * s;
    let ix = pad + 12.0 * s;
    let tx = ix + icon + 10.0 * s;
    // 右侧胶囊按钮占 80 设计像素（含间距），正文和标题都不能压到它下面。
    let text_max = inner_w - (tx - pad) - 80.0 * s;

    if !expanded {
        let w = &warnings[0];
        canvas.fill_rounded_rect(ix, y0 + 11.0 * s, icon, icon, icon / 2.0, accent);
        canvas.draw_text("!", ix, y0 + 11.0 * s, icon, icon, fonts.body_bold, fonts.center_format, crate::palette::wx_bang());
        canvas.draw_text(&warning_title(w), tx, y0 + 7.0 * s, text_max, 17.0 * s, fonts.body_bold, fonts.format, TEXT());
        // 正文按实测字宽折成两行、末行省略号；不再按字符数硬截断在半个句子上。
        let rows = warn_text_rows(canvas, fonts, &w.text, text_max, WARN_TEXT_ROWS);
        for (r, line) in rows.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            canvas.draw_text(
                line,
                tx,
                y0 + (25.0 + r as f32 * 13.0) * s,
                text_max,
                13.0 * s,
                fonts.tiny,
                fonts.format,
                TEXT_DIM(),
            );
        }
        let label = if warnings.len() > 1 {
            format!("展开 {} 条 ▾", warnings.len())
        } else {
            "展开全文 ▾".to_string()
        };
        draw_hint_pill(canvas, fonts, s, pad, inner_w, y0 + 9.0 * s, accent, &label);
        return;
    }

    // 展开态：每条一个等级色点 + 同色标题 + 最多五行正文，整块仍画在同一画布。
    let row_step = WARN_TITLE_H + WARN_TEXT_H * WARN_EXPANDED_TEXT_ROWS as f32 + 3.0;
    for (i, w) in warnings.iter().enumerate() {
        let ry = y0 + (8.0 + i as f32 * row_step) * s;
        let item_accent = warning_accent(w);
        let dot = 7.0 * s;
        canvas.fill_rounded_rect(ix + 6.0 * s, ry + 4.0 * s, dot, dot, dot / 2.0, item_accent);
        canvas.draw_text(&warning_title(w), tx, ry - 2.0 * s, text_max, WARN_TITLE_H * s, fonts.body_bold, fonts.format, item_accent);
        let rows = warn_text_rows(canvas, fonts, &w.text, text_max, WARN_EXPANDED_TEXT_ROWS);
        for (r, line) in rows.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            canvas.draw_text(
                line,
                tx,
                ry + (WARN_TITLE_H - 1.0 + r as f32 * WARN_TEXT_H) * s,
                text_max,
                WARN_TEXT_H * s,
                fonts.tiny,
                fonts.format,
                TEXT_DIM(),
            );
        }
        if i + 1 < warnings.len() {
            let sep = ry + (row_step - 2.0) * s;
            canvas.draw_line(pad + 10.0 * s, sep, pad + inner_w - 10.0 * s, sep, DIVIDER(), s.max(1.0));
        }
    }
    draw_hint_pill(canvas, fonts, s, pad, inner_w, y0 + 7.0 * s, accent, "收起 ▴");
}

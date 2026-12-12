use super::*;

/// 按可用宽度把正文折成多行。优先按 GDI+ 实测字宽断行；累计到 MAX_BODY_ROWS 停止。
pub fn wrap_rows(canvas: &Canvas, fonts: &Fonts, lines: &[String], max_w: f32) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let mut current = String::new();
        for ch in line.chars() {
            if ch == '\n' {
                if !current.is_empty() {
                    rows.push(std::mem::take(&mut current));
                }
                continue;
            }
            let mut candidate = current.clone();
            candidate.push(ch);
            if !current.is_empty() && canvas.measure_text(&candidate, fonts.notice_body, fonts.format) > max_w {
                rows.push(std::mem::take(&mut current));
                current.push(ch);
            } else {
                current = candidate;
            }
            if rows.len() >= MAX_BODY_ROWS {
                return rows;
            }
        }
        if !current.is_empty() {
            rows.push(current);
        }
        if rows.len() >= MAX_BODY_ROWS {
            break;
        }
    }
    rows.truncate(MAX_BODY_ROWS);
    rows
}

/// 画布未就绪时的粗略折行：按中文全角约等于字号估算每行字符数。
pub fn wrap_rows_approx(lines: &[String], max_w: f32, font_px: f32) -> Vec<String> {
    let per_row = (max_w / font_px.max(1.0)).max(1.0) as usize;
    let mut rows = Vec::new();
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        for chunk in chars.chunks(per_row) {
            if rows.len() >= MAX_BODY_ROWS {
                return rows;
            }
            rows.push(chunk.iter().collect());
        }
    }
    rows
}

/// 按动画进度缩放 alpha 通道；颜色常量自带 alpha。
pub fn with_alpha(color: u32, k: f32) -> u32 {
    let a = ((color >> 24) & 0xFF) as f32 * k.clamp(0.0, 1.0);
    (color & 0x00FF_FFFF) | (((a.round() as u32) & 0xFF) << 24)
}

/// 图标圆角方块里的白色符号。纯 GDI+ 绘制，不依赖字体里的特殊字形。
pub fn draw_glyph(
    canvas: &Canvas,
    fonts: &Fonts,
    icon: NoticeIcon,
    x: f32,
    y: f32,
    size: f32,
    alpha: f32,
    accent: u32,
) {
    let white = with_alpha(0xFFFFFFFF, alpha);
    match icon {
        NoticeIcon::Warning => {
            canvas.draw_text("!", x, y, size, size, fonts.clock, fonts.center_format, white);
        }
        NoticeIcon::Info => {
            canvas.draw_text("i", x, y, size, size, fonts.clock, fonts.center_format, white);
        }
        NoticeIcon::Mail => {
            // 信封：白色矩形 + 用图标底色盖出的 V 形封口线。
            let w = size * 0.56;
            let h = w * 0.72;
            let bx = x + (size - w) / 2.0;
            let by = y + (size - h) / 2.0;
            canvas.fill_rect(bx, by, w, h, white);
            let fold = with_alpha(accent, alpha);
            canvas.draw_line(bx, by, bx + w / 2.0, by + h * 0.62, fold, 1.4);
            canvas.draw_line(bx + w, by, bx + w / 2.0, by + h * 0.62, fold, 1.4);
        }
    }
}

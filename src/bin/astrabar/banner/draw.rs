use super::*;

/// 行首禁则标点：不能出现在行首，断行时跟上一字留在同一行。
fn is_line_start_forbidden(ch: char) -> bool {
    matches!(ch,
        '、' | '。' | '，' | '；' | '：' | '？' | '！' | '．' | '…'
        | '）' | '〕' | '】' | '》' | '」' | '』' | '〉' | '›'
        | '%' | '‰' | '℃' | '°'
        | ',' | '.' | ';' | ':' | '?' | '!' | ')' | ']' | '}' | '>'
    )
}

/// 行尾禁则标点：不能出现在行尾，断行时挪到下一行开头。
fn is_line_end_forbidden(ch: char) -> bool {
    matches!(ch,
        '（' | '〔' | '【' | '《' | '「' | '『' | '〈'
        | '(' | '[' | '{' | '<'
    )
}

/// 中文避头尾后处理：逐字断行天然会把标点甩到行首，这里把禁则标点移回合法一侧。
/// 两个折行函数（实测 / 估算）共用，规则只有一处。
pub fn fix_kinsoku(rows: &mut Vec<String>) {
    // 避头：行首是闭标点时，从上行末尾借一个字符把它带走。
    for i in 1..rows.len() {
        if rows[i].chars().next().is_some_and(is_line_start_forbidden) {
            let mut prev: Vec<char> = rows[i - 1].chars().collect();
            if prev.len() > 1 {
                let ch = rows[i].remove(0);
                prev.push(ch);
                rows[i - 1] = prev.into_iter().collect();
            }
        }
    }
    // 避尾：行尾是开括号时，把它推到下一行开头（从后往前，避免连锁越界）。
    for i in (0..rows.len().saturating_sub(1)).rev() {
        if rows[i].chars().last().is_some_and(is_line_end_forbidden) {
            let mut cur: Vec<char> = rows[i].chars().collect();
            if let Some(ch) = cur.pop() {
                rows[i] = cur.into_iter().collect();
                rows[i + 1].insert(0, ch);
            }
        }
    }
}

/// 按可用宽度把正文折成多行。优先按 GDI+ 实测字宽断行；累计到 MAX_BODY_ROWS 停止。
pub fn wrap_rows(canvas: &Canvas, fonts: &Fonts, lines: &[String], max_w: f32) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    'outer: for line in lines {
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
                break 'outer;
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
    fix_kinsoku(&mut rows);
    rows
}

/// 标题只占一行：超宽时按实测字宽截断并补省略号，避免折行盖住正文。
pub fn fit_title(canvas: &Canvas, fonts: &Fonts, text: &str, max_w: f32) -> String {
    let line = text.split('\n').next().unwrap_or("").trim();
    if line.is_empty() || canvas.measure_text(line, fonts.notice_title, fonts.format) <= max_w {
        return line.to_string();
    }
    let chars: Vec<char> = line.chars().collect();
    let ellipsis = "…";
    let tail_w = canvas.measure_text(ellipsis, fonts.notice_title, fonts.format);
    // 找最长的可容纳前缀；前缀加省略号总宽不超过正文区。
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let candidate: String = chars[..mid].iter().collect();
        if canvas.measure_text(&candidate, fonts.notice_title, fonts.format) + tail_w <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        return ellipsis.to_string();
    }
    let mut fitted: String = chars[..lo].iter().collect();
    fitted.push_str(ellipsis);
    fitted
}

/// 画布未就绪时的标题粗截：按全角字宽估算可容纳字符数。
pub fn fit_title_approx(text: &str, max_w: f32, font_px: f32) -> String {
    let line = text.split('\n').next().unwrap_or("").trim();
    let capacity = ((max_w / font_px.max(1.0)).floor() as usize).saturating_sub(1).max(1);
    let fitted: String = line.chars().take(capacity).collect();
    if fitted.chars().count() < line.chars().count() {
        format!("{fitted}…")
    } else {
        fitted
    }
}

/// 画布未就绪时的粗略折行：按中文全角约等于字号估算每行字符数。
pub fn wrap_rows_approx(lines: &[String], max_w: f32, font_px: f32) -> Vec<String> {
    let per_row = (max_w / font_px.max(1.0)).max(1.0) as usize;
    let mut rows = Vec::new();
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        for chunk in chars.chunks(per_row) {
            if rows.len() >= MAX_BODY_ROWS {
                rows.truncate(MAX_BODY_ROWS);
                fix_kinsoku(&mut rows);
                return rows;
            }
            rows.push(chunk.iter().collect());
        }
    }
    rows.truncate(MAX_BODY_ROWS);
    fix_kinsoku(&mut rows);
    rows
}

/// 按动画进度缩放 alpha 通道；颜色常量自带 alpha。
pub fn with_alpha(color: u32, k: f32) -> u32 {
    let a = ((color >> 24) & 0xFF) as f32 * k.clamp(0.0, 1.0);
    (color & 0x00FF_FFFF) | (((a.round() as u32) & 0xFF) << 24)
}

/// 白色图标底板上的彩色符号：字形用通知的 accent 色，纯 GDI+ 绘制不依赖字体字形。
/// 参考图是「白底 + 彩色图标」，故这里不再写死白色。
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
    let ink = with_alpha(accent, alpha);
    match icon {
        NoticeIcon::Warning => {
            canvas.draw_text("!", x, y, size, size, fonts.clock, fonts.center_format, ink);
        }
        NoticeIcon::Info => {
            canvas.draw_text("i", x, y, size, size, fonts.clock, fonts.center_format, ink);
        }
        NoticeIcon::Mail => {
            // 信封：accent 色矩形 + 白底透出的 V 形封口线（用底板色盖出）。
            let w = size * 0.56;
            let h = w * 0.72;
            let bx = x + (size - w) / 2.0;
            let by = y + (size - h) / 2.0;
            canvas.fill_rect(bx, by, w, h, ink);
            let fold = with_alpha(ICON_TILE(), alpha);
            canvas.draw_line(bx, by, bx + w / 2.0, by + h * 0.62, fold, 1.4);
            canvas.draw_line(bx + w, by, bx + w / 2.0, by + h * 0.62, fold, 1.4);
        }
    }
}

//! 旧版浅色主题 CSS 转换器（兼容层）。
//!
//! 线上路径已改用 `tokens::css_variables(light)`：明暗各一套显式令牌值，
//! 样式表只写 `var(--ab-*)`。本模块保留 `to_light_css`，供尚未迁移的外部 CSS
//! 与既有测试使用；新代码不要再调用它——对 CSS 变量它无能为力。
//!
//! 下面是原有映射规则，留作处理裸 hex 时的参考：
//! 按三个规则，解决纯亮度翻转会出现的两类错配：
//! - 中性色（面板底/卡片/正文，带轻微冷色偏也算）：深底翻浅灰白、浅字翻深灰，
//!   输出不带色偏，避免深灰底被当成蓝色强调色而泛紫。
//! - 彩色（强调色/状态色）：按原亮度分层——暗底提亮到浅色区间、亮字压暗到深色区间，
//!   保住色相也保住「底浅字深」的对比关系。
//! - 白字规则块：`color:#fff` 所在的规则块视为「深底 + 白字」按钮，块内背景锁定深色、
//!   白字保持白色。否则浅色化后白字会糊在变浅的按钮上。

use std::collections::HashSet;

/// 把一段 CSS 里的 hex 颜色按明暗映射；返回新字符串。
pub fn to_light_css(css: &str) -> String {
    // WebView2 原生控件（滚动条/输入）跟着 color-scheme 走，浅色下必须翻。
    let css = css.replace("color-scheme: dark", "color-scheme: light");
    let protected = collect_white_text_backgrounds(&css);
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len() + 64);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            if let Some((hex, end, alpha)) = read_hex(bytes, i) {
                let raw = &css[i..end];
                let mapped = if alpha == 255 && is_white(hex) {
                    // 不透明纯白保持（按钮/选中态白字）；带 alpha 的半透明白走中性翻转，
                    // 否则浅色下白叠白会让 hover 高亮消失。近白正文 #f2f2f6 也会翻深。
                    raw.to_string()
                } else if alpha > 0 && protected.contains(&(hex.r, hex.g, hex.b)) {
                    map_color(hex, alpha, Mode::DarkKept)
                } else {
                    map_color(hex, alpha, Mode::Normal)
                };
                out.push_str(&mapped);
                i = end;
                continue;
            }
        }
        let ch = css[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[derive(Clone, Copy)]
struct Rgb {
    r: u8,
    g: u8,
    b: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// 常规：按明暗翻转到浅色主题基调。
    Normal,
    /// 白字按钮的底色：保持深色，白字才站得住。
    DarkKept,
}

/// 从 `#` 处读 `#rgb` / `#rrggbb` / `#rrggbbaa`，返回 (rgb, 结束下标, alpha)。
fn read_hex(bytes: &[u8], at: usize) -> Option<(Rgb, usize, u8)> {
    let mut j = at + 1;
    let mut digits = Vec::with_capacity(8);
    while j < bytes.len() && digits.len() < 8 {
        let c = bytes[j];
        if c.is_ascii_hexdigit() {
            digits.push(c);
            j += 1;
        } else {
            break;
        }
    }
    if j < bytes.len() && bytes[j].is_ascii_hexdigit() {
        return None;
    }
    let val = |slice: &[u8]| -> u8 {
        let s = std::str::from_utf8(slice).unwrap_or("0");
        u8::from_str_radix(s, 16).unwrap_or(0)
    };
    match digits.len() {
        3 => {
            let r = val(&digits[0..1]);
            let g = val(&digits[1..2]);
            let b = val(&digits[2..3]);
            Some((Rgb { r: r * 17, g: g * 17, b: b * 17 }, j, 255))
        }
        6 => Some((
            Rgb { r: val(&digits[0..2]), g: val(&digits[2..4]), b: val(&digits[4..6]) },
            j,
            255,
        )),
        8 => Some((
            Rgb { r: val(&digits[0..2]), g: val(&digits[2..4]), b: val(&digits[4..6]) },
            j,
            val(&digits[6..8]),
        )),
        _ => None,
    }
}

fn is_white(c: Rgb) -> bool {
    c.r >= 250 && c.g >= 250 && c.b >= 250
}

/// 近灰程度：max-min 归一。阈值 0.40 让带轻微冷色偏的深灰（面板底）归入中性，
/// 只有真正有彩色倾向的强调/状态色才走彩色分支。
fn saturation(c: Rgb) -> f32 {
    let max = c.r.max(c.g).max(c.b) as f32;
    let min = c.r.min(c.g).min(c.b) as f32;
    if max <= 0.0 { 0.0 } else { (max - min) / max }
}

fn luminance(c: Rgb) -> f32 {
    (0.299 * c.r as f32 + 0.587 * c.g as f32 + 0.114 * c.b as f32) / 255.0
}

fn gray(v: f32) -> Rgb {
    let b = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb { r: b, g: b, b }
}

/// 保色相地把亮度拉到 `target`：按比例缩放各通道，纯黑给一点底数避免除零。
fn scale_luma(c: Rgb, lum: f32, target: f32) -> Rgb {
    let scale = target / lum.max(0.02);
    let clamp = |v: f32| -> u8 { (v * scale).round().clamp(0.0, 255.0) as u8 };
    Rgb { r: clamp(c.r as f32), g: clamp(c.g as f32), b: clamp(c.b as f32) }
}

/// 收集「含白字」规则块里出现的颜色。这些块是深底按钮，块内背景要保持深色。
fn collect_white_text_backgrounds(css: &str) -> HashSet<(u8, u8, u8)> {
    let bytes = css.as_bytes();
    let mut set = HashSet::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        // 找匹配的右括号（计入 @media 等嵌套块）。
        let mut depth = 1usize;
        let mut j = i + 1;
        while j < bytes.len() && depth > 0 {
            if bytes[j] == b'{' { depth += 1; }
            if bytes[j] == b'}' { depth -= 1; }
            j += 1;
        }
        let end = if depth == 0 { j - 1 } else { bytes.len() };
        let block = &css[i + 1..end];
        if block_has_white_text(block) {
            let bb = block.as_bytes();
            let mut k = 0;
            while k < bb.len() {
                if bb[k] == b'#' {
                    if let Some((rgb, next, _)) = read_hex(bb, k) {
                        set.insert((rgb.r, rgb.g, rgb.b));
                        k = next;
                        continue;
                    }
                }
                k += 1;
            }
        }
        i = j;
    }
    set
}

/// 块内是否声明了白色文字（`color:#fff`），排除 `border-color` / `background-color`。
fn block_has_white_text(block: &str) -> bool {
    let lower = block.to_ascii_lowercase();
    let compact: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = compact.as_bytes();
    let needle = b"color:#fff";
    if bytes.len() < needle.len() {
        return false;
    }
    // 用字节切片比较，避免按字符边界切中文注释时越界。
    for i in 0..=bytes.len() - needle.len() {
        if &bytes[i..i + needle.len()] == needle && (i == 0 || bytes[i - 1] != b'-') {
            return true;
        }
    }
    false
}

fn map_color(c: Rgb, alpha: u8, mode: Mode) -> String {
    let sat = saturation(c);
    let lum = luminance(c);
    let mapped = if alpha == 0 {
        c
    } else if mode == Mode::DarkKept {
        // 白字按钮底：中性压到深灰、彩色压到中深，保住白字对比。
        if sat < 0.40 { gray(0.30) } else { scale_luma(c, lum, 0.36) }
    } else if sat < 0.40 {
        // 中性色：深底→浅灰白、浅字→深灰，输出纯灰不带色偏。
        gray(0.95 - lum * 0.78)
    } else if lum >= 0.5 {
        // 亮彩色多为文字/图标：压暗到浅底可读。
        scale_luma(c, lum, 0.36)
    } else {
        // 暗彩色多为区块底色：提亮到浅色区间，保住「底浅字深」关系。
        scale_luma(c, lum, 0.86)
    };
    if alpha == 255 {
        format!("#{:02x}{:02x}{:02x}", mapped.r, mapped.g, mapped.b)
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", mapped.r, mapped.g, mapped.b, alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_panel_maps_to_neutral_light() {
        // 带冷色偏的深灰面板底不能被当成蓝色，泛紫是此前的主要 bug。
        for panel in ["#1e2027", "#191b21", "#272b3a", "#171922", "#2d3140"] {
            let out = to_light_css(&format!("body {{ background:{panel}; }}"));
            let hex = out.split("background:#").nth(1).unwrap().split(';').next().unwrap();
            let (r, g, b) = decode(hex);
            assert!(luminance(Rgb { r, g, b }) > 0.7, "深底应翻成浅色: {panel} -> {hex}");
            assert!(saturation(Rgb { r, g, b }) < 0.12, "浅底不应泛紫: {panel} -> {hex}");
        }
    }

    #[test]
    fn light_text_maps_to_dark() {
        let out = to_light_css("body { color:#c9c9d2; }");
        let hex = out.split("color:#").nth(1).unwrap().split(';').next().unwrap();
        let (r, g, b) = decode(hex);
        assert!(luminance(Rgb { r, g, b }) < 0.4, "浅字应翻深: {hex}");
    }

    #[test]
    fn chromatic_keeps_hue_and_readable_contrast() {
        let out = to_light_css(".tag { color:#7fd7a4; background:#24402f; }");
        let fg = out.split("color:#").nth(1).unwrap().split(';').next().unwrap();
        let bg = out.split("background:#").nth(1).unwrap().split(';').next().unwrap();
        let (fr, fg_, fb) = decode(fg);
        let (br, bg_, bb) = decode(bg);
        let f = luminance(Rgb { r: fr, g: fg_, b: fb });
        let b = luminance(Rgb { r: br, g: bg_, b: bb });
        assert!(b > f + 0.3, "浅底深字应拉开亮度: fg={fg} bg={bg}");
        assert!(fg_ >= fr && fg_ >= fb, "绿字应保留绿色相: {fg}");
        assert!(bg_ >= br && bg_ >= bb, "绿底应保留绿色相: {bg}");
    }

    #[test]
    fn white_text_button_keeps_dark_bg_and_white_text() {
        let out = to_light_css(".btn.active { background:#4c8df6; border-color:#6aa3ff; color:#fff; }");
        assert!(out.contains("color:#fff"), "按钮白字应保持: {out}");
        let bg = out.split("background:#").nth(1).unwrap().split(';').next().unwrap();
        let (r, g, b) = decode(bg);
        assert!(luminance(Rgb { r, g, b }) < 0.5, "按钮底应保持深色配白字: {bg}");
        assert!(b > r, "按钮底仍应是蓝色: {bg}");
    }

    #[test]
    fn short_and_alpha_forms() {
        let out = to_light_css("a{color:#fff;background:#00000000}");
        assert!(out.contains("color:#fff"), "纯白保持");
        assert!(out.contains("#00000000"), "全透明色保持");
    }

    #[test]
    fn non_color_hash_untouched() {
        let out = to_light_css("a{content:\"#notacolor\"}");
        assert_eq!(out, "a{content:\"#notacolor\"}");
    }

    fn decode(hex: &str) -> (u8, u8, u8) {
        (u8::from_str_radix(&hex[0..2], 16).unwrap(),
         u8::from_str_radix(&hex[2..4], 16).unwrap(),
         u8::from_str_radix(&hex[4..6], 16).unwrap())
    }
}

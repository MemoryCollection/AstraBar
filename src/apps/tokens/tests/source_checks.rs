//! 源码防回归检查：视觉真源只能是 tokens.rs。
//!
//! 三道检查：
//!   1. Dioxus 子应用的样式表/内联样式不许出现裸 hex（必须用 var(--ab-*)）；
//!   2. Win32/GDI 面板绘制模块不许写死 AARRGGBB（必须走 palette::*）；
//!   3. 上述 GDI 模块里 fill_rounded_rect 的圆角参数不许写裸数字（必须走 radius 档位）。
//!
//! 零依赖：只用字符串扫描，不引入 regex。
//! 刻意排除：tokens.rs 自身（真源）、palette.rs（映射层）、render/（绘制原语）、
//! 各 tests.rs（测试数据）、examples/（静态预览外壳）、wechat_icons.rs 等
//! 与主题无关的常量。

use std::path::Path;

const CSS_STYLESHEETS: &[&str] = &[
    "src/apps/ui-common/src/lib.rs",
    "src/apps/settings-ui/src/style.rs",
    "src/apps/quick-panel/src/style.rs",
    "src/apps/calendar-app/src/style.rs",
    "src/apps/mail-app/src/view.rs",
    "src/apps/quick-panel/src/pages/mod.rs",
];

const GDI_PANEL_DRAWS: &[&str] = &[
    "src/bin/astrabar/capsule/draw.rs",
    "src/bin/astrabar/dock/paint.rs",
    "src/bin/astrabar/start_menu/draw.rs",
    "src/bin/astrabar/banner/stack.rs",
    "src/bin/astrabar/banner/draw.rs",
];

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("..")
}

fn read(rel: &str) -> String {
    let path = repo_root().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("读取 {rel} 失败（仓库根 {}）: {e}", repo_root().display()))
}

fn line_of(src: &str, byte: usize) -> usize {
    src.as_bytes()[..byte].iter().filter(|&&b| b == b'\n').count() + 1
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

/// 裸 CSS hex：# 后紧跟 3/6/8 个 hex 字符
fn bare_css_hex(src: &str) -> Vec<(usize, String)> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' && i + 1 < bytes.len() && is_hex(bytes[i + 1]) {
            let mut j = i + 1;
            while j < bytes.len() && is_hex(bytes[j]) {
                j += 1;
            }
            let len = j - i - 1;
            if len == 3 || len == 6 || len == 8 {
                out.push((i, src[i..j].to_string()));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// 裸 GDI ARGB：0x 后紧跟 8 个 hex 字符。
/// 纯 alpha 掩码（低 24 位全 0，如 0x0A000000）是给已有颜色加透明度的调整，
/// 不是新颜色定义，允许出现。
fn bare_argb(src: &str) -> Vec<(usize, String)> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'0' && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X') {
            let start = i;
            let mut j = i + 2;
            while j < bytes.len() && is_hex(bytes[j]) {
                j += 1;
            }
            if j - start == 10 {
                let token = &src[start..j];
                let value = u32::from_str_radix(&src[start + 2..j], 16).unwrap_or(0);
                if value & 0x00FF_FFFF != 0 {
                    out.push((start, token.to_string()));
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// 提取某个函数调用的实参列表（按顶层逗号切分，括号/字符串感知）。
fn call_args(src: &str, name: &str) -> Vec<(usize, Vec<String>)> {
    let mut out = Vec::new();
    let mut offset = 0;
    while let Some(rel) = src[offset..].find(name) {
        let abs = offset + rel;
        let open = abs + name.len();
        if src.as_bytes().get(open) != Some(&b'(') {
            offset = open;
            continue;
        }
        let bytes = src.as_bytes();
        let mut depth = 0i32;
        let mut in_str = false;
        let mut end = open;
        while end < bytes.len() {
            match bytes[end] {
                b'"' => in_str = !in_str,
                b'(' if !in_str => depth += 1,
                b')' if !in_str => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            end += 1;
        }
        if end >= bytes.len() {
            break;
        }
        let inner = &src[open + 1..end];
        let mut args = Vec::new();
        let mut d = 0i32;
        let mut last = 0usize;
        let mut str_open = false;
        for (i, c) in inner.char_indices() {
            match c {
                '"' => str_open = !str_open,
                '(' | '[' | '{' if !str_open => d += 1,
                ')' | ']' | '}' if !str_open => d -= 1,
                ',' if !str_open && d == 0 => {
                    args.push(inner[last..i].to_string());
                    last = i + 1;
                }
                _ => {}
            }
        }
        if last < inner.len() {
            args.push(inner[last..].to_string());
        }
        out.push((abs, args));
        offset = end + 1;
    }
    out
}

/// 圆角参数是否走令牌：R_* 常量、面板常量、或 pill 形（/ 2.0）。
fn radius_uses_token(arg: &str) -> bool {
    let a = arg.trim();
    a.contains("radius::R_")
        || a.contains("RADIUS")
        || a.contains("/ 2.0")
        || a.contains("pill")
}

/// 圆角参数里是否出现裸数字乘 scale（如 `9.0 * s`）。
fn has_bare_scaled_number(arg: &str) -> bool {
    let a = arg.trim();
    for marker in ["* s", "* s,", "* m.scale", "* scale", "*s", "*m.scale"] {
        let mut rest = a;
        while let Some(pos) = rest.find(marker) {
            let before = rest[..pos].trim_end();
            let tail: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if !tail.is_empty() && tail.chars().any(|c| c.is_ascii_digit()) {
                return true;
            }
            rest = &rest[pos + marker.len()..];
        }
    }
    false
}

#[test]
fn css_stylesheets_use_tokens_only() {
    let mut failures = Vec::new();
    for &rel in CSS_STYLESHEETS {
        let src = read(rel);
        for (at, hex) in bare_css_hex(&src) {
            failures.push(format!("{rel}:{} 裸色值 {hex}", line_of(&src, at)));
        }
    }
    assert!(failures.is_empty(), "样式表必须使用 var(--ab-*) 令牌:\n{}", failures.join("\n"));
}

#[test]
fn gdi_panel_draws_use_palette_only() {
    let mut failures = Vec::new();
    for &rel in GDI_PANEL_DRAWS {
        let src = read(rel);
        for (at, color) in bare_argb(&src) {
            failures.push(format!("{rel}:{} 裸色值 {color}", line_of(&src, at)));
        }
    }
    assert!(failures.is_empty(), "GDI 绘图必须用 palette::*（真源在 tokens）:\n{}", failures.join("\n"));
}

#[test]
fn gdi_panel_radii_use_tokens_only() {
    let mut failures = Vec::new();
    for &rel in GDI_PANEL_DRAWS {
        let src = read(rel);
        for (at, args) in call_args(&src, "fill_rounded_rect") {
            // fill_rounded_rect(x, y, w, h, radius, color) —— 圆角是第 5 个参数
            if let Some(radius) = args.get(4) {
                if !radius_uses_token(radius) && has_bare_scaled_number(radius) {
                    failures.push(format!(
                        "{rel}:{} 裸圆角 {}",
                        line_of(&src, at),
                        radius.trim()
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "圆角必须走 radius 档位或 pill 形:\n{}", failures.join("\n"));
}

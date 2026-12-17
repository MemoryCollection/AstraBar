//! 星坞共享设计令牌：所有窗口（Dioxus/WebView2 子程序 + Win32/GDI+ 主程序）
//! 的视觉真源。零依赖，方便被任意一侧引用而不引入对方的渲染栈。
//!
//! 每个令牌有明暗一对取值，集中在这里避免同一个语义在不同窗口写成不同色。
//! `css_variables(light)` 生成注入到 `:root` 的 CSS 变量块；浅色主题是显式的一套值，
//! 不再依赖对深色 CSS 做事后 hex 翻转（旧逻辑留在 ui-common 的 `theme.rs` 作兼容层）。
//! `gdi_argb(name, light)` 供主程序自绘侧取色。
//!
//! `radius` 与 `motion` 是同一份真源里的圆角档位和动效时长，GDI 绘制模块一律引用它们，
//! 不再散落魔法数字。通知浮层按参考图用大圆角 28，容器面板 16，卡片与列表行 8，
//! 小控件 4；胶囊形（pill）按高度一半计算，不设固定档。
//! 强调色保留星坞的品牌蓝：深色 #4c8df6，浅色 #2b7ae6。

/// 圆角档位（96 DPI 设计像素），实际使用时乘 `scale`。
///
/// 档位是收敛后的少数几值，允许把原先 5/9/10px 之类的近似值归到相邻档，
/// 避免同一个语义在每个绘图模块写成不同数。
pub mod radius {
    /// 小控件：图标芯片、小徽标。
    pub const R_SM: f32 = 4.0;
    /// 卡片与列表行：芯片底、开始菜单条目/页脚按钮。
    pub const R_MD: f32 = 8.0;
    /// 较大卡片：开始菜单「所有应用」。
    pub const R_LG: f32 = 12.0;
    /// 容器面板：Dock / 胶囊 / 开始菜单。
    pub const R_PANEL: f32 = 16.0;
    /// 通知浮层卡片（按 macOS 风格参考图的大圆角）。
    pub const R_FLOAT: f32 = 28.0;
    /// 通知卡图标底板。
    pub const R_NOTICE_ICON: f32 = 14.0;
}

/// 动效时长档位（毫秒），与颜色/圆角同属视觉真源。
pub mod motion {
    use std::time::Duration;

    /// 面板进入：胶囊展开、横幅滑入。
    pub const ENTER_MS: u64 = 180;
    /// 面板退出：横幅滑出、关闭淡出。
    pub const EXIT_MS: u64 = 120;
    /// 悬停反馈：Dock 图标缩放。用户明确保留的轻微放大，不归零。
    pub const HOVER_MS: u64 = 140;
    /// 菜单展开：预留档位，当前开始菜单为瞬时显示（无展开动画）。
    pub const MENU_MS: u64 = 80;
    /// 即时切换：天气滚动等不做动画。
    pub const INSTANT_MS: u64 = 0;

    pub fn enter() -> Duration {
        Duration::from_millis(ENTER_MS)
    }
    pub fn exit() -> Duration {
        Duration::from_millis(EXIT_MS)
    }
    pub fn hover() -> Duration {
        Duration::from_millis(HOVER_MS)
    }
}

/// (CSS 变量名, 深色值, 浅色值)
const TOKENS: &[(&str, &str, &str)] = &[
    // —— 结构底色 ——
    ("--ab-frame", "#1e2027", "#f2f3f6"),
    ("--ab-frame-alt", "#191b21", "#e8eaf0"),
    ("--ab-input", "#171922", "#ffffff"),
    ("--ab-surface", "#252832", "#ffffff"),
    ("--ab-surface-alt", "#1c1f2b", "#f7f8fa"),
    ("--ab-surface-2", "#2d3140", "#eceff5"),
    ("--ab-surface-hover", "#40465a", "#d8dce6"),
    ("--ab-line", "#3c4150", "#d2d6e0"),
    ("--ab-line-strong", "#4a5062", "#aeb5c4"),

    // —— 文字 ——
    ("--ab-text", "#f2f2f6", "#24262e"),
    ("--ab-text-muted", "#c9c9d2", "#4e515c"),
    ("--ab-text-subtle", "#92929c", "#6e7280"),
    ("--ab-text-faint", "#85858e", "#7a7e8a"),
    ("--ab-on-signal", "#ffffff", "#ffffff"),

    // —— 强调色 ——
    ("--ab-signal", "#4c8df6", "#2b7ae6"),
    ("--ab-signal-hover", "#6aa3ff", "#4c8df6"),
    ("--ab-signal-strong", "#3d5aa8", "#2b6ac8"),
    ("--ab-signal-bar", "#8ab4f8", "#3675b8"),
    ("--ab-signal-soft", "#31436b", "#d6e4f3"),
    ("--ab-signal-soft-hover", "#3a4d7a", "#c4d8f0"),
    ("--ab-signal-soft-strong", "#2f467f", "#b9cfea"),
    ("--ab-signal-text", "#8fb4ff", "#1b4e9c"),
    ("--ab-signal-line", "#5277bd", "#2b7ae6"),

    // —— 状态 ——
    ("--ab-success", "#4fd18b", "#2e9e5b"),
    ("--ab-warning", "#e5b567", "#b08327"),
    ("--ab-danger", "#e5484d", "#c0392b"),
    ("--ab-danger-hover", "#c42b1c", "#a32b1e"),
    ("--ab-danger-text", "#ff8a9e", "#b02a3d"),
    ("--ab-danger-bg", "#4a2230", "#fae4e8"),
    ("--ab-danger-line", "#5a2b38", "#e0aab5"),
    ("--ab-info-text", "#b9c7e8", "#2b5a9c"),
    ("--ab-status-dim", "#6a6a75", "#9a9ea8"),

    // —— 验证码 / 未读徽章 ——
    ("--ab-code-bg", "#4a3a1e", "#f5e6c8"),
    ("--ab-code-fg", "#ffd68a", "#8a6416"),
    ("--ab-code-box-bg", "#242018", "#fdf6e3"),
    ("--ab-code-box-line", "#6f5a2a", "#d9c07a"),
    ("--ab-code-number", "#ffc857", "#9a6f0a"),
    ("--ab-code-note", "#9c927d", "#7a705c"),
    ("--ab-unread-bg", "#3a4e78", "#d6e4f3"),
    ("--ab-unread-fg", "#bcd2ff", "#1b4e9c"),

    // —— 日历语义色 ——
    ("--ab-festival", "#ff8a9e", "#c23b52"),
    ("--ab-festival-bg", "#3a222c", "#fae4e8"),
    ("--ab-term", "#9bc09a", "#4a7c4a"),
    ("--ab-term-bg", "#243427", "#e4f0e4"),
    ("--ab-holiday", "#ffd08a", "#9a6f1a"),
    ("--ab-holiday-bg", "#3a3020", "#f5ecdc"),
    ("--ab-event", "#ffb02e", "#b87510"),
    ("--ab-event-bg", "#3a2f1c", "#f8eddb"),
    ("--ab-event-bg-hover", "#4a3b24", "#f0e0c4"),
    ("--ab-event-line", "#6b5326", "#c9a24a"),
    ("--ab-task-bg", "#1e2c46", "#e2eaf8"),
    ("--ab-task-bg-hover", "#263860", "#d2e0f4"),
    ("--ab-task-line", "#33507d", "#8fb4e8"),
    ("--ab-done-bg", "#1e3529", "#e0f0e6"),
    ("--ab-done-bg-hover", "#284535", "#cde6d6"),
    ("--ab-done-line", "#2e6047", "#5a9c76"),
    ("--ab-rest", "#7fd7a4", "#3a8f5c"),
    ("--ab-work", "#ffb087", "#b86a2a"),
    ("--ab-work-bg", "#452e20", "#f7e6d8"),

    // —— 滚动条 ——
    ("--ab-scroll-thumb", "#4a5062", "#c2c7d4"),
    ("--ab-scroll-thumb-hover", "#666d85", "#a8aec0"),

    // —— 遮罩与阴影 ——
    ("--ab-selection", "rgba(59,110,210,.45)", "rgba(43,122,230,.25)"),
    ("--ab-veil", "rgba(10,14,22,.92)", "rgba(240,242,248,.92)"),
    ("--ab-elev-2", "0 3px 12px rgba(59,110,210,.35)", "0 3px 12px rgba(0,0,0,.10)"),
    ("--ab-elev-float", "0 14px 34px rgba(0,0,0,.55)", "0 14px 34px rgba(0,0,0,.18)"),

    // —— 圆角 ——
    ("--ab-r-sm", "4px", "4px"),
    ("--ab-r-md", "8px", "8px"),
    ("--ab-r-lg", "12px", "12px"),
    ("--ab-r-pill", "999px", "999px"),
];

/// 生成注入到 `:root` 的 CSS 变量块。明暗各一套显式值，color-scheme 同步切换。
pub fn css_variables(light: bool) -> String {
    let mut out = String::with_capacity(3072);
    out.push_str(":root{color-scheme:");
    out.push_str(if light { "light" } else { "dark" });
    out.push(';');
    for &(name, dark, light_value) in TOKENS {
        out.push_str(name);
        out.push(':');
        out.push_str(if light { light_value } else { dark });
        out.push(';');
    }
    out.push('}');
    out
}

/// 按令牌名取 RGB（ARGB u32），给 Win32/GDI+ 自绘侧后续接入用。
/// `NAME` 形如 `"--ab-signal"`，返回 `0xAARRGGBB`。
pub fn argb(name: &str, light: bool) -> Option<u32> {
    let value = TOKENS
        .iter()
        .find(|(key, _, _)| *key == name)
        .map(|(_, dark, light_value)| if light { *light_value } else { *dark })?;
    let hex = value.strip_prefix('#')?;
    let (r, g, b) = match hex.len() {
        6 => (
            u8::from_str_radix(&hex[0..2], 16).ok()?,
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
        ),
        8 => (
            u8::from_str_radix(&hex[2..4], 16).ok()?,
            u8::from_str_radix(&hex[4..6], 16).ok()?,
            u8::from_str_radix(&hex[6..8], 16).ok()?,
        ),
        _ => return None,
    };
    Some(0xFF00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
}

/// GDI+ 自绘侧专用颜色表（AARRGGBB），与 CSS 令牌同属一份视觉真源。
///
/// 这里收纳两类 CSS 侧不需要的值：半透明叠层（透明任务栏、浮层底材）
/// 和玻璃渐变端点。色值逐项来自原 `palette.rs`，本次搬迁不做数值改动，
/// 保证桌面观感零回归；后续要统一配色只需改这一处。
pub const GDI_COLORS: &[(&str, u32, u32)] = &[
    // —— 通用结构色 ——
    ("panel", 0xFF1A1A1F, 0xFFF2F3F6),
    ("panel_soft", 0xFF22222A, 0xFFE8EAF0),
    ("slot_hover", 0x36FFFFFF, 0x20000000),
    ("separator", 0x59FFFFFF, 0x3A000000),
    ("active", 0xFFEDEDF2, 0xFF2A2D36),
    ("text", 0xFFF2F2F6, 0xFF24262E),
    ("text_dim", 0xFFD2D2DA, 0xFF4E515C),
    ("text_faint", 0xFF85858E, 0xFF727580),
    // —— 胶囊芯片图标色 ——
    // 模块标识色，明暗主题保持一致，不随主题反转。
    ("chip_weather", 0xFFF5A623, 0xFFF5A623),
    ("chip_mail", 0xFF4C8DFF, 0xFF4C8DFF),
    ("chip_clipboard", 0xFF8E6CE8, 0xFF8E6CE8),
    // —— 通知横幅 ——
    ("banner_bg", 0xFA262630, 0xFAFCFCFE),
    ("banner_border", 0x38FFFFFF, 0x38000000),
    ("banner_title", 0xFFFFFFFF, 0xFF1E2027),
    ("banner_body", 0xFFE6E6EE, 0xFF3A3D47),
    ("banner_footer", 0xFFAFAFBC, 0xFF6E7280),
    // 右侧胶囊按钮「查看详情」：浅色毛玻璃底 + 描边 + 灰字，hover 提亮一档。
    ("banner_cta_bg", 0x18FFFFFF, 0x0A000000),
    ("banner_cta_border", 0x2EFFFFFF, 0x24000000),
    ("banner_cta_text", 0xFFD2D2DA, 0xFF6E7280),
    ("banner_cta_hover_bg", 0x2CFFFFFF, 0x18000000),
    // 图标白色圆角底板：明暗主题都用白底，彩色字形压在白底上（参考图风格）。
    ("banner_icon_tile", 0xFFFFFFFF, 0xFFFFFFFF),
    ("banner_close", 0xFFC6C6D0, 0xFF7E828D),
    ("banner_close_hover", 0xFFFFFFFF, 0xFF1E2027),
    // 浮层投影：与 CSS --ab-elev-float 对齐，深色主题重、浅色主题淡；两层叠出柔和外阴影。
    ("float_shadow_far", 0x2E000000, 0x12000000),
    ("float_shadow_near", 0x4D000000, 0x24000000),
    // —— 剪贴板面板 ——
    ("clip_faint", 0xFF8A8A94, 0xFF7A7D88),
    ("clip_accent", 0xFF6FA8DC, 0xFF3675B8),
    ("clip_row_bg", 0x14FFFFFF, 0x14000000),
    ("clip_selected_bg", 0xFF24354B, 0xFFD6E4F3),
    ("clip_divider", 0x2EFFFFFF, 0x2E000000),
    ("clip_pin", 0xFFC89B4A, 0xFFB8862B),
    ("clip_chip", 0xFF30333C, 0xFFD8DBE4),
    ("clip_chip_text", 0xFFFFFFFF, 0xFF24262E),
    ("clip_translate_bg", 0xFF2E4D6E, 0xFFC9DCF0),
    ("clip_translate_plain", 0x22FFFFFF, 0x22000000),
    // —— 弹出菜单 ——
    // 浅色值必须带 FF alpha：少写一个字节 alpha 变 00，浅色模式菜单背景会全透明。
    ("popup_panel", 0xF524242A, 0xFFF7F8FA),
    ("popup_border", 0x30FFFFFF, 0x30000000),
    ("popup_hover", 0x2EFFFFFF, 0x1E000000),
    // —— 开始菜单 ——
    ("menu_panel_top", 0xFF23232B, 0xFFF7F8FA),
    ("menu_panel_bottom", 0xFF16161B, 0xFFECEEF2),
    ("menu_border", 0x28FFFFFF, 0x28000000),
    ("menu_hairline", 0x1CFFFFFF, 0x1C000000),
    ("menu_card", 0x14FFFFFF, 0x14000000),
    ("menu_card_hover", 0x24FFFFFF, 0x20000000),
    ("menu_cell_hover", 0x185B9DFF, 0x224C8AE6),
    ("menu_dim", 0xFFB4B4BE, 0xFF555863),
    ("menu_faint", 0xFF7E7E8A, 0xFF727580),
    ("menu_accent", 0xFF5B9DFF, 0xFF2B7AE6),
    ("menu_accent_soft", 0x305B9DFF, 0x302B7AE6),
    ("menu_accent_text", 0xFFDCEAFF, 0xFF1B4E9C),
    ("menu_hover_soft", 0x14FFFFFF, 0x14000000),
    ("menu_hover_line", 0x66FFFFFF, 0x66000000),
    // —— 天气展开面板 ——
    ("wx_card_bg", 0x14FFFFFF, 0x14000000),
    ("wx_chart_bg", 0x10FFFFFF, 0x10000000),
    ("wx_grid", 0x18FFFFFF, 0x18000000),
    ("wx_area", 0x26F5D08A, 0x30C79A52),
    ("wx_bar", 0x3D6FA8DC, 0x4A5B9DFF),
    ("wx_text_faint", 0xFFA2A2AC, 0xFF747783),
    ("wx_accent", 0xFFF5D08A, 0xFFB08327),
    ("wx_error", 0xFFFF9E91, 0xFFC0392B),
    ("wx_band_bg", 0x1EFFFFFF, 0x1E000000),
    ("wx_bang", 0xFFFFFFFF, 0xFF262832),
    // —— 玻璃主题底材 ——
    ("glass_fill_top", 0xDE2C2E35, 0xE9F3F6F9),
    ("glass_fill_bottom", 0xD927292F, 0xE3EBF0F4),
    ("glass_edge", 0x2AFFFFFF, 0x32000000),
    ("glass_top_edge", 0x5CFFFFFF, 0x6EFFFFFF),
    ("glass_sheen_top", 0x0CFFFFFF, 0x14FFFFFF),
    ("glass_tile", 0xE63A3D46, 0xF0E1E5EC),
    ("glass_tile_hover", 0xF2505460, 0xF6D2D9E4),
    // —— 拟态主题底材 ——
    // 比玻璃更饱和的蓝紫→粉渐变，叠一层冷暖辉光，配更亮的白边与顶沿高光。
    ("morphism_fill_top", 0xD6343A52, 0xE6D6E9F6),
    ("morphism_fill_bottom", 0xD6403450, 0xE6F2DCE6),
    ("morphism_glow_cool", 0x4D4C8DFF, 0x4D6FA8DC),
    ("morphism_glow_warm", 0x4DE87CA8, 0x4DE8A0C8),
    ("morphism_edge", 0x66FFFFFF, 0x7AFFFFFF),
    ("morphism_top_edge", 0xB3FFFFFF, 0xCFFFFFFF),
    ("morphism_sheen_top", 0x26FFFFFF, 0x33FFFFFF),
    ("morphism_tile", 0xE6585F7A, 0xF4FFFFFF),
    ("morphism_tile_hover", 0xF0707C96, 0xFCFFFFFF),
];

/// 按 GDI 语义名取 AARRGGBB。名字拼错时返回 `None`，调用侧用醒目的
/// 洋红兜底，缺色会在界面上一眼暴露，而不是静默变黑。
pub fn gdi_argb(name: &str, light: bool) -> Option<u32> {
    GDI_COLORS
        .iter()
        .find(|(key, _, _)| *key == name)
        .map(|(_, dark, light_value)| if light { *light_value } else { *dark })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_have_every_token() {
        let dark = css_variables(false);
        let light = css_variables(true);
        assert!(dark.contains("--ab-signal:#4c8df6"));
        assert!(light.contains("--ab-signal:#2b7ae6"));
        assert!(dark.contains("color-scheme:dark"));
        assert!(light.contains("color-scheme:light"));
        for &(name, _, _) in TOKENS {
            assert!(dark.contains(name), "深色缺令牌: {name}");
            assert!(light.contains(name), "浅色缺令牌: {name}");
        }
    }

    #[test]
    fn variables_stay_inside_root_block() {
        for light in [false, true] {
            let css = css_variables(light);
            assert!(css.starts_with(":root{"), "变量块必须以 :root 开头");
            assert!(css.ends_with('}'), "变量块必须以右花括号结尾");
            let inner = &css[":root{".len()..css.len() - 1];
            assert!(!inner.contains('}'), "变量块被提前闭合，变量会落到块外失效");
            assert!(
                inner.contains("color-scheme:") && inner.contains("--ab-frame:"),
                "变量必须写在 :root 块内"
            );
        }
    }

    #[test]
    fn gdi_names_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for &(name, _, _) in GDI_COLORS {
            assert!(seen.insert(name), "GDI 语义名重复: {name}");
            assert!(gdi_argb(name, false).is_some(), "暗色取值失败: {name}");
            assert!(gdi_argb(name, true).is_some(), "浅色取值失败: {name}");
        }
        assert!(gdi_argb("not-a-gdi-token", false).is_none());
    }

    #[test]
    fn gdi_colors_have_nonzero_alpha() {
        // 8 位 AARRGGBB 里少写 alpha 字节会变成 0x00——完全透明，
        // 界面上表现为「底材消失」（浅色菜单背景全透明即此笔误）。
        for &(name, dark, light) in GDI_COLORS {
            assert!(dark & 0xFF00_0000 != 0, "GDI 色深色缺 alpha: {name} = {dark:#010X}");
            assert!(light & 0xFF00_0000 != 0, "GDI 色浅色缺 alpha: {name} = {light:#010X}");
        }
    }

    #[test]
    fn argb_keeps_brand_blue() {
        assert_eq!(argb("--ab-signal", false), Some(0xFF4C8DF6));
        assert_eq!(argb("--ab-signal", true), Some(0xFF2B7AE6));
        assert_eq!(argb("--ab-not-a-token", false), None);
    }

    #[test]
    fn radius_tiers_are_ordered_and_distinct() {
        let tiers = [
            radius::R_SM,
            radius::R_MD,
            radius::R_LG,
            radius::R_NOTICE_ICON,
            radius::R_PANEL,
            radius::R_FLOAT,
        ];
        for pair in tiers.windows(2) {
            assert!(pair[0] < pair[1], "圆角档位必须递增: {} >= {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn motion_tiers_match_durations() {
        assert_eq!(motion::enter().as_millis(), motion::ENTER_MS as u128);
        assert_eq!(motion::exit().as_millis(), motion::EXIT_MS as u128);
        assert_eq!(motion::hover().as_millis(), motion::HOVER_MS as u128);
        assert!(motion::ENTER_MS > motion::EXIT_MS);
        assert_eq!(motion::INSTANT_MS, 0);
    }
}

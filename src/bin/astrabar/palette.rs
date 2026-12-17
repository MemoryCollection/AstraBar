//! 主程序自绘浮层的明暗调色板。
//!
//! 色值不在这里定义，统一取自 `astrabar_tokens::GDI_COLORS`，
//! 与 Dioxus/WebView2 子窗口共用一份视觉真源。本文件只负责把 GDI 语义名
//! 映射到令牌名，并维护当前明暗状态。
//!
//! 绘制模块只调用 `palette::xxx()`，不自己写颜色常量；当前明暗由 `set_light()` 切换，
//! 启动时按 settings.json 的 color_mode 设定，之后随设置文件热加载。
//! 语义图标色（天气/预警/芯片）不随明暗变化，仍留在各自模块里。

use std::sync::atomic::{AtomicBool, Ordering};

use astrabar_tokens::gdi_argb;

static LIGHT: AtomicBool = AtomicBool::new(false);

/// 切换到浅色/深色。系统跟随模式下由配置热加载线程重新解析后调用。
pub fn set_light(v: bool) {
    LIGHT.store(v, Ordering::Relaxed);
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// 令牌名写错时用洋红兜底，让缺色在界面上一眼暴露，而不是静默变黑。
#[inline]
fn pick(name: &str) -> u32 {
    gdi_argb(name, is_light()).unwrap_or(0xFFFF00FF)
}

macro_rules! color {
    ($name:ident, $token:literal) => {
        #[inline]
        pub fn $name() -> u32 {
            pick($token)
        }
    };
}

// —— 通用结构色 ——
color!(panel, "panel");
color!(panel_soft, "panel_soft");
color!(slot_hover, "slot_hover");
color!(separator, "separator");
color!(active, "active");
color!(text, "text");
color!(text_dim, "text_dim");
color!(text_faint, "text_faint");

// —— 胶囊芯片图标色 ——
color!(chip_weather, "chip_weather");
color!(chip_mail, "chip_mail");
color!(chip_clipboard, "chip_clipboard");

// —— 通知横幅 ——
color!(banner_bg, "banner_bg");
color!(banner_border, "banner_border");
color!(banner_title, "banner_title");
color!(banner_body, "banner_body");
color!(banner_footer, "banner_footer");
color!(banner_cta_bg, "banner_cta_bg");
color!(banner_cta_border, "banner_cta_border");
color!(banner_cta_text, "banner_cta_text");
color!(banner_cta_hover_bg, "banner_cta_hover_bg");
color!(banner_icon_tile, "banner_icon_tile");
color!(banner_close, "banner_close");
color!(banner_close_hover, "banner_close_hover");
color!(float_shadow_far, "float_shadow_far");
color!(float_shadow_near, "float_shadow_near");

// —— 剪贴板面板 ——
color!(clip_faint, "clip_faint");
color!(clip_accent, "clip_accent");
color!(clip_row_bg, "clip_row_bg");
color!(clip_selected_bg, "clip_selected_bg");
color!(clip_divider, "clip_divider");
color!(clip_pin, "clip_pin");
color!(clip_chip, "clip_chip");
color!(clip_chip_text, "clip_chip_text");
color!(clip_translate_bg, "clip_translate_bg");
color!(clip_translate_plain, "clip_translate_plain");

// —— 弹出菜单 ——
color!(popup_panel, "popup_panel");
color!(popup_border, "popup_border");
color!(popup_hover, "popup_hover");

// —— 开始菜单 ——
color!(menu_panel_top, "menu_panel_top");
color!(menu_panel_bottom, "menu_panel_bottom");
color!(menu_border, "menu_border");
color!(menu_hairline, "menu_hairline");
color!(menu_card, "menu_card");
color!(menu_card_hover, "menu_card_hover");
color!(menu_cell_hover, "menu_cell_hover");
color!(menu_dim, "menu_dim");
color!(menu_faint, "menu_faint");
color!(menu_accent, "menu_accent");
color!(menu_accent_soft, "menu_accent_soft");
color!(menu_accent_text, "menu_accent_text");
color!(menu_hover_soft, "menu_hover_soft");
color!(menu_hover_line, "menu_hover_line");

// —— 天气展开面板 ——
color!(wx_card_bg, "wx_card_bg");
color!(wx_chart_bg, "wx_chart_bg");
color!(wx_grid, "wx_grid");
color!(wx_area, "wx_area");
color!(wx_bar, "wx_bar");
color!(wx_text_faint, "wx_text_faint");
color!(wx_accent, "wx_accent");
color!(wx_error, "wx_error");
color!(wx_band_bg, "wx_band_bg");
color!(wx_bang, "wx_bang");

// —— 玻璃主题底材 ——
color!(glass_fill_top, "glass_fill_top");
color!(glass_fill_bottom, "glass_fill_bottom");

/// 展开态玻璃底材：沿用 glass_fill 令牌的 RGB，仅把 α 强制为 FF。
/// 展开面板面积大，半透明会让下层窗口内容透到正文后面影响可读性；
/// 收起态保持令牌原有的半透明观感。
#[inline]
pub fn glass_fill_top_solid() -> u32 {
    glass_fill_top() | 0xFF000000
}

#[inline]
pub fn glass_fill_bottom_solid() -> u32 {
    glass_fill_bottom() | 0xFF000000
}
color!(glass_edge, "glass_edge");
color!(glass_top_edge, "glass_top_edge");
color!(glass_sheen_top, "glass_sheen_top");
color!(glass_tile, "glass_tile");
color!(glass_tile_hover, "glass_tile_hover");

// —— 拟态主题底材 ——
color!(morphism_fill_top, "morphism_fill_top");
color!(morphism_fill_bottom, "morphism_fill_bottom");

/// 展开态拟态底材：沿用 morphism_fill 令牌的 RGB，仅把 α 强制为 FF。
/// 展开面板面积大，半透明会让下层窗口内容透到正文后面影响可读性；
/// 收起态保持令牌原有的半透明观感。
#[inline]
pub fn morphism_fill_top_solid() -> u32 {
    morphism_fill_top() | 0xFF000000
}

#[inline]
pub fn morphism_fill_bottom_solid() -> u32 {
    morphism_fill_bottom() | 0xFF000000
}
color!(morphism_glow_cool, "morphism_glow_cool");
color!(morphism_glow_warm, "morphism_glow_warm");
color!(morphism_edge, "morphism_edge");
color!(morphism_top_edge, "morphism_top_edge");
color!(morphism_sheen_top, "morphism_sheen_top");
color!(morphism_tile, "morphism_tile");
color!(morphism_tile_hover, "morphism_tile_hover");

#[cfg(test)]
mod tests {
    use super::*;

    // 明暗是进程级状态：两个测试并行跑会互相改写标志，必须串行。
    static PALETTE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn switching_changes_semantic_colors() {
        let _guard = PALETTE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_light(false);
        let dark = panel();
        let dark_text = text();
        set_light(true);
        assert_ne!(panel(), dark);
        assert_ne!(text(), dark_text);
        // 浅色模式下底比字亮，保持可读的对比关系。
        assert!(panel() > text());
        set_light(false);
    }

    #[test]
    fn no_palette_color_falls_back_to_magenta() {
        let _guard = PALETTE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // 每个映射都必须命中令牌，洋红兜底只应在开发期暴露拼写错误。
        for light in [false, true] {
            set_light(light);
            assert_ne!(panel(), 0xFFFF00FF);
            assert_ne!(menu_accent(), 0xFFFF00FF);
            assert_ne!(glass_tile(), 0xFFFF00FF);
        }
        set_light(false);
    }
}

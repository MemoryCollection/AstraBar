//! 主程序自绘浮层的明暗调色板。
//!
//! 每个语义色一对深浅取值，集中在这里便于核对是否漏配。绘制模块只调用
//! `palette::xxx()`，不自己写颜色常量；当前明暗由 `set_light()` 切换，
//! 启动时按 settings.json 的 color_mode 设定，之后随设置文件热加载。
//! 语义图标色（天气/预警/芯片）不随明暗变化，仍留在各自模块里。

use std::sync::atomic::{AtomicBool, Ordering};

static LIGHT: AtomicBool = AtomicBool::new(false);

/// 切换到浅色/深色。系统跟随模式下由配置热加载线程重新解析后调用。
pub fn set_light(v: bool) {
    LIGHT.store(v, Ordering::Relaxed);
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

#[inline]
fn pick(dark: u32, light: u32) -> u32 {
    if is_light() { light } else { dark }
}

macro_rules! color {
    ($name:ident, $dark:expr, $light:expr) => {
        #[inline]
        pub fn $name() -> u32 {
            pick($dark, $light)
        }
    };
}

// —— 通用结构色 ——
color!(panel, 0xFF1A1A1F, 0xFFF2F3F6);
color!(panel_soft, 0xFF22222A, 0xFFE8EAF0);
color!(slot_hover, 0x36FFFFFF, 0x20000000);
color!(separator, 0x59FFFFFF, 0x3A000000);
color!(active, 0xFFEDEDF2, 0xFF2A2D36);
color!(text, 0xFFF2F2F6, 0xFF24262E);
color!(text_dim, 0xFFD2D2DA, 0xFF4E515C);
color!(text_faint, 0xFF85858E, 0xFF727580);

// —— 通知横幅 ——
color!(banner_bg, 0xF22C2C34, 0xF7FFFFFF);
color!(banner_border, 0x30FFFFFF, 0x30000000);
color!(banner_title, 0xFFFFFFFF, 0xFF1E2027);
color!(banner_body, 0xFFE2E2EA, 0xFF3A3D47);
color!(banner_footer, 0xFF9C9CAA, 0xFF6E7280);
color!(banner_close, 0xFFA8A8B6, 0xFF8A8E99);

// —— 剪贴板面板 ——
color!(clip_faint, 0xFF8A8A94, 0xFF7A7D88);
color!(clip_accent, 0xFF6FA8DC, 0xFF3675B8);
color!(clip_row_bg, 0x14FFFFFF, 0x14000000);
color!(clip_selected_bg, 0xFF24354B, 0xFFD6E4F3);
color!(clip_divider, 0x2EFFFFFF, 0x2E000000);
color!(clip_pin, 0xFFC89B4A, 0xFFB8862B);
color!(clip_chip, 0xFF30333C, 0xFFD8DBE4);
color!(clip_chip_text, 0xFFFFFFFF, 0xFF24262E);
color!(clip_translate_bg, 0xFF2E4D6E, 0xFFC9DCF0);
color!(clip_translate_plain, 0x22FFFFFF, 0x22000000);

// —— 弹出菜单 ——
color!(popup_panel, 0xF524242A, 0xF7F8FA);
color!(popup_border, 0x30FFFFFF, 0x30000000);
color!(popup_hover, 0x2EFFFFFF, 0x1E000000);

// —— 开始菜单 ——
color!(menu_panel_top, 0xFF23232B, 0xFFF7F8FA);
color!(menu_panel_bottom, 0xFF16161B, 0xFFECEEF2);
color!(menu_border, 0x28FFFFFF, 0x28000000);
color!(menu_hairline, 0x1CFFFFFF, 0x1C000000);
color!(menu_card, 0x14FFFFFF, 0x14000000);
color!(menu_card_hover, 0x24FFFFFF, 0x20000000);
color!(menu_cell_hover, 0x185B9DFF, 0x224C8AE6);
color!(menu_dim, 0xFFB4B4BE, 0xFF555863);
color!(menu_faint, 0xFF7E7E8A, 0xFF727580);
color!(menu_accent, 0xFF5B9DFF, 0xFF2B7AE6);
color!(menu_accent_soft, 0x305B9DFF, 0x302B7AE6);
color!(menu_accent_text, 0xFFDCEAFF, 0xFF1B4E9C);
color!(menu_hover_soft, 0x14FFFFFF, 0x14000000);
color!(menu_hover_line, 0x66FFFFFF, 0x66000000);

// —— 天气展开面板 ——
color!(wx_card_bg, 0x14FFFFFF, 0x14000000);
color!(wx_chart_bg, 0x10FFFFFF, 0x10000000);
color!(wx_grid, 0x18FFFFFF, 0x18000000);
color!(wx_area, 0x26F5D08A, 0x30C79A52);
color!(wx_bar, 0x3D6FA8DC, 0x4A5B9DFF);
color!(wx_text_faint, 0xFFA2A2AC, 0xFF747783);
color!(wx_accent, 0xFFF5D08A, 0xFFB08327);
color!(wx_error, 0xFFFF9E91, 0xFFC0392B);
color!(wx_band_bg, 0x1EFFFFFF, 0x1E000000);
color!(wx_bang, 0xFFFFFFFF, 0xFF262832);

// —— 玻璃主题底材 ——
color!(glass_fill_top, 0xDE2C2E35, 0xE9F3F6F9);
color!(glass_fill_bottom, 0xD927292F, 0xE3EBF0F4);
color!(glass_edge, 0x2AFFFFFF, 0x32000000);
color!(glass_top_edge, 0x5CFFFFFF, 0x6EFFFFFF);
color!(glass_sheen_top, 0x0CFFFFFF, 0x14FFFFFF);
color!(glass_tile, 0xE63A3D46, 0xF0E1E5EC);
color!(glass_tile_hover, 0xF2505460, 0xF6D2D9E4);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_changes_semantic_colors() {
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
}

use super::*;

/// 胶囊首行的一块内容；绘制和命中共用同一份几何。
#[derive(Clone, Copy)]
pub enum ChipIcon {
    Sun,
    Mail,
    Clipboard,
}

/// 首行的一段落点：日期点击唤日历，时间暂留（后期再定），其余是模块芯片。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    None,
    OpenCalendar,
    Module(CapsuleModule),
}

pub struct CapsuleRowItem {
    pub text: String,
    pub font: *mut GpFont,
    pub color: u32,
    /// 点击首行这段文案时选中哪个模块；时间等中性信息为 None。
    pub module: Option<CapsuleModule>,
    /// 统一的命中语义：日期=唤日历、时间=None（仅 hover）、其余=模块。
    pub action: RowAction,
    /// 是否显示 hover 高亮与手型光标（日期/时间/模块都要反馈）。
    pub interactive: bool,
    pub icon: Option<ChipIcon>,
    pub chip_color: u32,
    pub text_w: f32,
    /// 本段和下一段之间的间距；日期与时间同属一块信息，比模块间距更窄。
    pub gap_after: f32,
    pub x: f32,
    /// 文字墨迹相对排版顶部的偏移与高度；y/h 由row_items 按墨迹中心归位。
    pub ink_y: f32,
    pub ink_h: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 模块图标用基础图形画，不依赖字体里的 emoji，放大缩小都清晰。
pub fn draw_chip_icon(canvas: &Canvas, icon: ChipIcon, x: f32, y: f32, size: f32, scale: f32) {
    match icon {
        ChipIcon::Sun => {
            let cx = x + size / 2.0;
            let cy = y + size / 2.0;
            let r = size * 0.17;
            canvas.draw_dot(cx, cy, r, 0xFF2B2000);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::PI / 4.0;
                let (sin, cos) = a.sin_cos();
                canvas.draw_line(
                    cx + cos * size * 0.28,
                    cy + sin * size * 0.28,
                    cx + cos * size * 0.40,
                    cy + sin * size * 0.40,
                    0xFF2B2000,
                    scale.max(1.0),
                );
            }
        }
        ChipIcon::Clipboard => {
            // 小夹板：顶部夹子 + 板身 + 两条横线，纯图形不依赖字体 glyph。
            let bx = x + size * 0.22;
            let by = y + size * 0.24;
            let bw = size * 0.56;
            canvas.fill_rounded_rect(bx, by, bw, size * 0.62, size * 0.08, 0xFFFFFFFF);
            canvas.fill_rounded_rect(
                x + size * 0.42,
                y + size * 0.16,
                size * 0.16,
                size * 0.12,
                size * 0.03,
                0xFF1A1A1F,
            );
            canvas.draw_line(
                bx + size * 0.10,
                by + size * 0.26,
                bx + bw - size * 0.10,
                by + size * 0.26,
                0xFF5B3FA8,
                scale.max(1.0),
            );
            canvas.draw_line(
                bx + size * 0.10,
                by + size * 0.40,
                bx + bw - size * 0.22,
                by + size * 0.40,
                0xFF5B3FA8,
                scale.max(1.0),
            );
        }
        ChipIcon::Mail => {
            let pad = size * 0.22;
            canvas.fill_rounded_rect(
                x + pad,
                y + size * 0.30,
                size - pad * 2.0,
                size * 0.42,
                size * 0.08,
                0xFFFFFFFF,
            );
            canvas.draw_line(
                x + pad,
                y + size * 0.31,
                x + size / 2.0,
                y + size * 0.52,
                0xFF2F6BD8,
                scale.max(1.0),
            );
            canvas.draw_line(
                x + size - pad,
                y + size * 0.31,
                x + size / 2.0,
                y + size * 0.52,
                0xFF2F6BD8,
                scale.max(1.0),
            );
        }
    }
}

pub struct CapsuleWindow {
    pub hwnd: HWND,
    /// 本屏原始 DPI 与设置页的整体缩放；重建 Metrics 时两者都要带进去。
    pub dpi: u32,
    pub zoom: f32,
    pub metrics: Metrics,
    /// 首行字体：按系统 DPI × 整体缩放，不跟展开区字号设置变化。
    pub fonts: Fonts,
    /// 展开区字体：按设置页倍率放大，天气 / 邮箱详情共用。
    pub expanded_fonts: Fonts,
    /// 设置页的展开区字号倍率；间距和面板尺寸与字体一起按它放大。
    pub font_scale: f32,
    /// 外形：吸顶贴边 or 普通悬空胶囊，设置页切换后热加载。
    pub style: settings::CapsuleStyle,
    pub canvas: Canvas,
    pub modules: Vec<CapsuleModule>,
    pub active: CapsuleModule,
    pub expanded: bool,
    /// 展开时记下前台窗口；一旦用户切走就自动收起。
    pub focus_hwnd: Option<HWND>,
    /// 首行当前悬停的模块芯片，绘制高亮与光标共用（模块芯片用）。
    pub hover_module: Option<CapsuleModule>,
    /// 首行当前悬停的项索引（日期/时间也要 hover 反馈，模块仍走 hover_module）。
    pub hover_index: Option<usize>,
    pub tracking: bool,
    /// 收起态按首行内容实测的宽度，展开时只更新、不立即套用。
    pub collapsed_width: f32,
    pub current_width: f32,
    pub target_width: f32,
    pub current_height: f32,
    pub target_height: f32,
    /// 本次动画的起点；按时间插值，保证不同跨度时长一致、中途切换不跳变。
    pub from_width: f32,
    pub from_height: f32,
    /// 统一进度/缓动状态。
    pub anim: AnimState,
    pub monitor_left: i32,
    pub monitor_width: i32,
    /// 屏幕水平中心在显示器/DPI 变化时算一次，动画每帧只做一次减法。
    pub center_x: i32,
    pub monitor_top: i32,
    pub monitor_height: i32,
}

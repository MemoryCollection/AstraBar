#![allow(non_snake_case)]
#![allow(unused_imports)]
//! @file       ui/src/banner.rs
//! @role      通用通知横幅：右下角堆叠卡片，任何模块投递 Notice 即可展示
//! @functions
//!   - BannerStack::push(notice)     投递一条通知（按 id 去重）
//!   - BannerStack::tick()           驱动滑入/停留/淡出，返回是否仍在动画
//!   - BannerStack::draw()           把全部堆叠卡片画进同一块画布
//!   - BannerStack::hit_close()      命中右上角关闭按钮
//! @depends    render::Canvas/Fonts, win32_overlay::Monitor
//! @state      一块 32bpp DIB + 一个分层窗口，画布按需分配后复用；多模块共用

use std::collections::HashSet;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, SetTimer, ShowWindow, HTCLIENT, HTTRANSPARENT, SW_HIDE, SW_SHOWNOACTIVATE,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_NCHITTEST, WM_TIMER,
};

use crate::render::{ease_out_cubic, phase_progress, Canvas, Fonts};
use crate::win32_overlay::{place_overlay, Monitor};

/// 系统常量在 crate 根是私有的，这里按同一数值本地定义，避免跨模块可见性问题。
const WM_MOUSELEAVE: u32 = 0x02A3;

// 96 DPI 设计值，运行时乘 scale。所有尺寸都走这里，不写死物理像素。
// 卡片比首版放大：右下角通知阅读距离远，字号与卡片一起放大才协调。
/// 卡片改宽扁贴近参考图（约 3.8:1）：480×107 单行基准，比原先 420×98 更舒展。
const DESIGN_CARD_W: f32 = 480.0;
/// 单行正文时的卡片高度基准（仅用于画布按最坏情况预分配）；
/// 实际高度由 BODY_TOP + N*LINE + FOOTER_GAP + FOOTER_H + PAD 逐段相加得出。
/// N=1 时 = 46 + 19 + 8 + 18 + 18 = 109。
const DESIGN_CARD_H: f32 = 109.0;
/// 标题单行绘制区；超出宽度由 fit_title 截断补省略号，绝不允许折行压正文。
const DESIGN_TITLE_TOP: f32 = 16.0;
const DESIGN_TITLE_H: f32 = 26.0;
/// 正文区顶部、行高、页脚（96 DPI 设计值）。
/// 行高 19 配 13px 正文；标题 17bold 拉开层级。
const DESIGN_BODY_TOP: f32 = 46.0;
const DESIGN_BODY_LINE: f32 = 19.0;
/// 正文末行到「来自：xxx」页脚的间距，以及页脚绘制高度。
const DESIGN_FOOTER_GAP: f32 = 8.0;
const DESIGN_FOOTER_H: f32 = 18.0;
/// 右侧胶囊按钮「查看详情」与关闭 × 的尺寸与间距。
const DESIGN_CTA_W: f32 = 84.0;
const DESIGN_CTA_H: f32 = 32.0;
const DESIGN_CTA_GAP: f32 = 8.0;
/// 单条通知最多展示的正文行数；超出截断，避免横幅吃掉整屏。
const MAX_BODY_ROWS: usize = 5;
const DESIGN_CARD_GAP: f32 = 12.0;
/// 参考图圆角更大：浮层取自 radius::R_FLOAT，贴合通知卡片的柔和感。
const DESIGN_RADIUS: f32 = crate::radius::R_FLOAT;
/// 白色图标底板圆角：取自 radius::R_NOTICE_ICON，比卡片小一档。
const DESIGN_ICON_RADIUS: f32 = crate::radius::R_NOTICE_ICON;
const DESIGN_PAD: f32 = 18.0;
const DESIGN_ICON: f32 = 56.0;
const DESIGN_CLOSE: f32 = 24.0;
/// 浮层投影外扩空间：左右按此留白、底部多留一倍容纳向下偏移的阴影。
const DESIGN_SHADOW_PAD: f32 = 12.0;
const DESIGN_RIGHT_MARGIN: f32 = 16.0;
/// 底部留白要避开 Dock（dock 64 + 8 间距），否则横幅压在 Dock 上。
const DESIGN_BOTTOM_MARGIN: f32 = 88.0;
/// 画布一次分配满这个条数，开合/增减不重建 DIB。
const MAX_STACK: usize = 4;

// 动效时长统一取自 motion 令牌：面板进入 180ms、退出 120ms。
const SLIDE_IN: Duration = Duration::from_millis(crate::motion::ENTER_MS as u64);
const HOLD: Duration = Duration::from_secs(6);
const SLIDE_OUT: Duration = Duration::from_millis(crate::motion::EXIT_MS as u64);
const DISMISS_OUT: Duration = Duration::from_millis(crate::motion::EXIT_MS as u64);

// 卡片配色（ARGB）：参考图的深色面板。
fn CARD_BG() -> u32 { crate::palette::banner_bg() }
fn CARD_BORDER() -> u32 { crate::palette::banner_border() }
fn TITLE_COLOR() -> u32 { crate::palette::banner_title() }
fn BODY_COLOR() -> u32 { crate::palette::banner_body() }
fn FOOTER_COLOR() -> u32 { crate::palette::banner_footer() }
fn ICON_TILE() -> u32 { crate::palette::banner_icon_tile() }
fn CTA_BG() -> u32 { crate::palette::banner_cta_bg() }
fn CTA_BORDER() -> u32 { crate::palette::banner_cta_border() }
fn CTA_TEXT() -> u32 { crate::palette::banner_cta_text() }
fn CTA_HOVER_BG() -> u32 { crate::palette::banner_cta_hover_bg() }
fn CLOSE_COLOR() -> u32 { crate::palette::banner_close() }
fn CLOSE_HOVER_COLOR() -> u32 { crate::palette::banner_close_hover() }
fn SHADOW_FAR() -> u32 { crate::palette::float_shadow_far() }
fn SHADOW_NEAR() -> u32 { crate::palette::float_shadow_near() }

// 拟态卡片的底材与描边配色，取自与胶囊/Dock 同源的令牌。
fn MORPH_FILL_TOP() -> u32 { crate::palette::morphism_fill_top() }
fn MORPH_FILL_BOTTOM() -> u32 { crate::palette::morphism_fill_bottom() }
fn MORPH_GLOW_COOL() -> u32 { crate::palette::morphism_glow_cool() }
fn MORPH_GLOW_WARM() -> u32 { crate::palette::morphism_glow_warm() }
fn MORPH_EDGE() -> u32 { crate::palette::morphism_edge() }
fn MORPH_TOP_EDGE() -> u32 { crate::palette::morphism_top_edge() }
fn MORPH_SHEEN_TOP() -> u32 { crate::palette::morphism_sheen_top() }

// ---- split modules ----
mod draw;
mod model;
mod stack;
#[cfg(test)]
mod tests;

pub use draw::*;
pub use model::*;
pub use stack::*;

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
    WM_LBUTTONDOWN, WM_NCHITTEST, WM_TIMER,
};

use crate::render::{ease_out_cubic, phase_progress, Canvas, Fonts};
use crate::win32_overlay::{place_overlay, Monitor};

// 96 DPI 设计值，运行时乘 scale。所有尺寸都走这里，不写死物理像素。
// 卡片比首版放大：右下角通知阅读距离远，字号与卡片一起放大才协调。
const DESIGN_CARD_W: f32 = 420.0;
/// 卡片最小高度（正文 0~2 行）；正文更多行时按行高递增。
const DESIGN_CARD_H: f32 = 116.0;
/// 正文区顶部、行高、页脚高度（96 DPI 设计值）。
const DESIGN_BODY_TOP: f32 = 42.0;
const DESIGN_BODY_LINE: f32 = 20.0;
const DESIGN_FOOTER_H: f32 = 25.0;
/// 单条通知最多展示的正文行数；超出截断，避免横幅吃掉整屏。
const MAX_BODY_ROWS: usize = 5;
const DESIGN_CARD_GAP: f32 = 12.0;
const DESIGN_RADIUS: f32 = 16.0;
const DESIGN_PAD: f32 = 16.0;
const DESIGN_ICON: f32 = 52.0;
const DESIGN_CLOSE: f32 = 24.0;
const DESIGN_RIGHT_MARGIN: f32 = 16.0;
/// 底部留白要避开 Dock（dock 64 + 8 间距），否则横幅压在 Dock 上。
const DESIGN_BOTTOM_MARGIN: f32 = 88.0;
/// 画布一次分配满这个条数，开合/增减不重建 DIB。
const MAX_STACK: usize = 4;

const SLIDE_IN: Duration = Duration::from_millis(260);
const HOLD: Duration = Duration::from_secs(6);
const SLIDE_OUT: Duration = Duration::from_millis(260);
const DISMISS_OUT: Duration = Duration::from_millis(180);

// 卡片配色（ARGB）：参考图的深色面板。
fn CARD_BG() -> u32 { crate::palette::banner_bg() }
fn CARD_BORDER() -> u32 { crate::palette::banner_border() }
fn TITLE_COLOR() -> u32 { crate::palette::banner_title() }
fn BODY_COLOR() -> u32 { crate::palette::banner_body() }
fn FOOTER_COLOR() -> u32 { crate::palette::banner_footer() }
fn CLOSE_COLOR() -> u32 { crate::palette::banner_close() }

// ---- split modules ----
mod draw;
mod model;
mod stack;
#[cfg(test)]
mod tests;

pub use draw::*;
pub use model::*;
pub use stack::*;

#![allow(non_snake_case)]
#![allow(unused_imports)]
//! 开始菜单：固定应用宫格 + 默认收起的「所有应用」+ 底部系统按钮。
//!
//! 与主程序共用 overlay_proc；点窗外由 UI 线程 60ms 定时器收起，不抢焦点、不建全屏覆盖层。
//!
//! 版面全部走 `layout.rs::MenuLayout`：draw 与 rebuild_hits 读同一份结果，
//! 不再各算一遍坐标（早期两份坐标一处改了另一处没改就会「看到的位置点不动」）。

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::Value;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, LoadCursorW, SetCursor, SetWindowPos, ShowWindow, WNDPROC, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
};

use crate::apps;
use crate::render::{paint, Canvas, Fonts, IconBitmap};
use crate::support::config_path_for;
use crate::win32_overlay::{create_overlay_window, Monitor};

/// 版面常量一律按 96 DPI 设计像素写，绘制时乘 `scale`。
const MENU_W: f32 = 420.0;
const PAD: f32 = 18.0;
const RADIUS: f32 = crate::radius::R_PANEL;

/// 面板实色：分层窗逐像素 alpha 只能实色混合（真毛玻璃要 DWM），
/// 半透明会让桌面文字透上来糊成一片灰底，所以直接给不透明底色。
fn PANEL_TOP() -> u32 { crate::palette::menu_panel_top() }
fn PANEL_BOTTOM() -> u32 { crate::palette::menu_panel_bottom() }
fn BORDER() -> u32 { crate::palette::menu_border() }
fn HAIRLINE() -> u32 { crate::palette::menu_hairline() }
fn CARD() -> u32 { crate::palette::menu_card() }
fn CARD_HOVER() -> u32 { crate::palette::menu_card_hover() }
/// 宫格悬停用一点冷色：纯白高亮在深底上会发灰，淡蓝跟底部「设置」按钮呼应。
fn CELL_HOVER() -> u32 { crate::palette::menu_cell_hover() }
fn TEXT() -> u32 { crate::palette::text() }
fn DIM() -> u32 { crate::palette::menu_dim() }
fn FAINT() -> u32 { crate::palette::menu_faint() }
fn ACCENT() -> u32 { crate::palette::menu_accent() }
fn ACCENT_SOFT() -> u32 { crate::palette::menu_accent_soft() }
fn ACCENT_TEXT() -> u32 { crate::palette::menu_accent_text() }

// ---- split modules ----
mod config;
mod draw;
mod layout;
mod model;
mod util;
mod window;

#[cfg(test)]
mod preview;

pub use config::*;
pub use draw::*;
pub use layout::*;
pub use model::*;
pub use util::*;
pub use window::*;

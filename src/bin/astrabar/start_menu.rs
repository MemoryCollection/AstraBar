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
const RADIUS: f32 = 16.0;

/// 面板实色：分层窗逐像素 alpha 只能实色混合（真毛玻璃要 DWM），
/// 半透明会让桌面文字透上来糊成一片灰底，所以直接给不透明底色。
const PANEL_TOP: u32 = 0xFF23232B;
const PANEL_BOTTOM: u32 = 0xFF16161B;
const BORDER: u32 = 0x28FFFFFF;
const HAIRLINE: u32 = 0x1CFFFFFF;
const CARD: u32 = 0x14FFFFFF;
const CARD_HOVER: u32 = 0x24FFFFFF;
/// 宫格悬停用一点冷色：纯白高亮在深底上会发灰，淡蓝跟底部「设置」按钮呼应。
const CELL_HOVER: u32 = 0x185B9DFF;
const TEXT: u32 = 0xFFF2F2F6;
const DIM: u32 = 0xFFB4B4BE;
const FAINT: u32 = 0xFF7E7E8A;
const ACCENT: u32 = 0xFF5B9DFF;
const ACCENT_SOFT: u32 = 0x305B9DFF;
const ACCENT_TEXT: u32 = 0xFFDCEAFF;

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

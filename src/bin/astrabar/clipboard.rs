#![allow(non_snake_case)]
#![allow(unused_imports)]
//! @file       ui/src/clipboard.rs
//! @role      剪贴板历史：纯文本监听 / 落盘 / 胶囊展开面板（列表 / 置顶 / 翻译入口）
//! @functions
//!   - History::poll / promote / toggle_pin / clear   系统剪贴板取样与历史维护
//!   - suppress_next / write_text                     应用内复制不重复进历史
//!   - layout / ClipHit / draw_panel                  面板几何、命中、GDI+ 绘制
//! @depends    render::Canvas/Fonts, support::config_path_for, Win32 剪贴板与 chrono
//! @state      历史存 data/clipboard.json；面板画在胶囊同一窗口同一块 Canvas 上

use chrono::{Datelike, TimeZone};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
};
use windows::Win32::System::Memory::GlobalLock;

use crate::render::{Canvas, Fonts};

/// 剪贴板展开区尺寸（96 DPI 设计值），比邮箱窄，参考历史面板截图。
pub const EXPANDED_WIDTH: f32 = 360.0;
pub const EXPANDED_HEIGHT: f32 = 400.0;

const MAX_ITEMS: usize = 60;
const MAX_CHARS: usize = 4000;
const ROW_H: f32 = 46.0;
const VISIBLE_ROWS: usize = 6;

fn TEXT() -> u32 { crate::palette::text() }
fn DIM() -> u32 { crate::palette::text_dim() }
fn FAINT() -> u32 { crate::palette::clip_faint() }
fn ACCENT() -> u32 { crate::palette::clip_accent() }
fn ROW_BG() -> u32 { crate::palette::clip_row_bg() }
fn SELECTED_BG() -> u32 { crate::palette::clip_selected_bg() }
fn DIVIDER() -> u32 { crate::palette::clip_divider() }
fn CARD_BG() -> u32 { crate::palette::panel_soft() }

// ---- split modules ----
mod draw;
mod history;
mod model;
#[cfg(test)]
mod tests;

pub use draw::*;
pub use history::*;
pub use model::*;

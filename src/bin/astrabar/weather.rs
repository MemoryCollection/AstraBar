#![allow(non_snake_case)]
#![allow(unused_imports)]
//! @file       ui/src/weather.rs
//! @role      天气模块：后台取和风实况/逐时/三天预报 + GDI+ 展开区绘制
//! @functions
//!   - WeatherSnapshot::capsule_text()          胶囊一行展示文案
//!   - WeatherSnapshot::has_data()              是否拿到过实况（决定署名是否显示）
//!   - config_path()                            配置文件落点（exe 同目录优先，开发期回退源码根）
//!   - spawn_fetcher(tx)                        后台线程：每 10 分钟取实况 + 逐时 + 三天预报
//!   - expanded_height(scale) -> i32            胶囊展开区物理高度
//!   - draw_expanded(...)                       实况头 + 逐时温度曲线 + 三日全字段表格
//! @depends    astrabar::core::weather, chrono, render::Canvas/Fonts
//! @state      顶部胶囊同一窗口内展开；逐时曲线与三日 20 个 API 字段全部绘制

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 设置页保存配置后打这条标记，取数线程下次巡检（1 秒内）立刻用新配置刷新。
static RELOAD_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn request_reload() {
    RELOAD_REQUESTED.store(true, Ordering::Relaxed);
}

use astrabar::core::support::data_path;
use astrabar::core::weather::{
    fetch_daily, fetch_hourly, fetch_now, fetch_warnings, Daily, Hourly, QWeatherConfig, Warning,
};
use chrono::Local;

use crate::banner::{Notice, NoticeAction, NoticeIcon};
use crate::render::{Canvas, Fonts};

/// 天气展开页宽度（96 DPI 设计值）：三天各 17 行全字段需要比旧 420 更宽的列，
/// 否则「白天/夜间」这类两字标签会被省略号吃掉。仍小于邮箱展开宽度，画布不吃额外内存。
pub const EXPANDED_WIDTH: f32 = 520.0;

/// 快照只保留最近 3 条预警；横幅通知独立按 id 去重，不受此上限影响。
pub const MAX_SNAPSHOT_WARNINGS: usize = 3;

/// 预警条保留高度（96 DPI 设计值）。EXPANDED_HEIGHT 的预算已含这段。
const WARN_BAND_H: f32 = 60.0;
/// 预警条顶端相对展开区起点的偏移（96 DPI 设计值）：天气内容 479 + 间隔后接预警条，
/// 即预警条挪到展开区最下方，压在「数据来源」脚注之后。
const WARN_BAND_TOP: f32 = 479.0;
/// 展开全文时每条预警的标题行高与正文行高。
const WARN_TITLE_H: f32 = 15.0;
const WARN_TEXT_H: f32 = 13.0;
/// 收起态正文最多两行；点「展开全文」后放到五行，让按钮真的有可见效果。
const WARN_TEXT_ROWS: usize = 2;
const WARN_EXPANDED_TEXT_ROWS: usize = 5;

/// 字体/颜色按 96 DPI 设计值写，运行时乘 scale 得物理像素（见项目 DPI 约定）。
fn CARD_BG() -> u32 { crate::palette::wx_card_bg() }
fn CHART_BG() -> u32 { crate::palette::wx_chart_bg() }
fn DIVIDER() -> u32 { crate::palette::clip_divider() }
fn GRID() -> u32 { crate::palette::wx_grid() }
fn AREA() -> u32 { crate::palette::wx_area() }
fn BAR() -> u32 { crate::palette::wx_bar() }
fn TEXT() -> u32 { crate::palette::text() }
fn TEXT_DIM() -> u32 { crate::palette::text_dim() }
fn TEXT_FAINT() -> u32 { crate::palette::wx_text_faint() }
fn ACCENT() -> u32 { crate::palette::wx_accent() }
fn ERROR_TEXT() -> u32 { crate::palette::wx_error() }

// ---- split modules ----
mod chart;
mod fetch;
mod model;
mod panel;
mod warning;
#[cfg(test)]
mod tests;

pub use chart::*;
pub use fetch::*;
pub use model::*;
pub use panel::*;
pub use warning::*;

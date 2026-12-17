//! 桌面底层能力（UI 无关）
//!
//! 每组能力都只输出数据 / 事件，不绑定 Skia 或任何 GUI 框架：
//! - `tray`：系统托盘托管、图标表、点击/悬停转发、弹窗守位
//! - `system`：任务栏控制、单实例互斥、守护进程、开机自启、热键
//! - `weather`：和风天气 JWT 与数据拉取
//! - `mail`：IMAP IDLE 收信与邮件解析

pub mod calendar;
pub mod clipboard;
pub mod color_mode;
pub mod config;
pub mod support;

pub mod tray;
pub mod system;
pub mod weather;
pub mod mail;
pub mod translate;
pub mod wechat;
pub mod wifi_locations;

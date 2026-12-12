//! AstraBar - 桌面底层能力库（UI 无关）
//!
//! 从 LuminaBar 抽离出的四组底层能力。只输出数据 / 事件，不绑定 Skia 或任何 GUI 框架，
//! 新 UI 可以用 egui / slint / WPF(FFI) / 原生 Win32 等任意方式接入。
//!
//! # 模块
//! - [`core::tray`]：系统托盘全套——假 `Shell_TrayWnd` 托管、NOTIFYICONDATA 解析、
//!   图标栅格化与共享表、点击/悬停回调投递、只读枚举兜底、悬停浮窗守位。
//! - [`core::system`]：任务栏隐藏/恢复、单实例互斥、守护进程、开机自启、热键、WorkerW。
//! - [`core::weather`]：和风天气 EdDSA JWT 签名、实况/逐时/三天预报/城市搜索。
//! - [`core::mail`]：多服务商预设、IMAP IDLE 收信、验证码抽取、邮件快照。
//! - [`core::config`]：底层共用的配置结构（邮箱账号、托盘图标尺寸）。
//! - [`core::support`]：exe 同目录数据路径与诊断日志。
//!
//! # 新 UI 需要提供的三样东西
//! 1. **图标尺寸**：启动时调用 [`core::config::set_tray_icon_size`]（物理像素，默认 40）。
//! 2. **图标位置**：托盘图标画出来后，把每个槽位的屏幕矩形写进
//!    [`core::tray::PlacementTable`]，并把整条 Dock 矩形传给
//!    [`core::tray::move_host_to`]。应用查询 `Shell_NotifyIconGetRect` / 摆浮窗时会用。
//! 3. **邮箱通知**：把 [`core::mail::MailNotify`] 回调接到你的 UI 事件循环
//!    （channel / 自定义消息均可），收到通知后读 `MailSnapshot`。
//!
//! # 不负责的部分
//! 窗口创建与消息循环、像素绘制、布局与动画、配置 UI、数据落盘格式——全部留给新 UI 层。
//! 数据拉取（天气/邮件）在库内后台线程完成，UI 只读共享快照。

pub mod core;

/// 邮箱跨进程协议（watch / mail-app → 主程序的 loopback 消息）。
pub mod mail_ipc;

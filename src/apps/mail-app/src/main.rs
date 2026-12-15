#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! 星坞邮箱窗口：由主程序在点击通知横幅/胶囊时按需拉起。
//! 用法：astrabar-mail-app.exe [--open <base64url(account_id)> <uid>]
//! 无参数时显示默认账号最近 3 天邮件；带 --open 时定位到指定账号和 UID。
//! 数据只在这个进程存活期间驻留，关闭即释放。

mod fetch;
mod view;

use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;

use fetch::MailStore;

/// 单实例互斥体名，与已有窗口查找分开用。
const MAIL_MUTEX: &str = r"Local\AstraBar.MailAppGuard";
/// 专用窗口类名：标题会随邮件变化，不能用标题找窗口。
const MAIL_WINDOW_CLASS: &str = "AstraBar.MailWindow.Wry";

/// 与设置窗口一致的设计尺寸（settings-ui/src/main.rs: 782×505 × 8/7）。
const WINDOW_WIDTH: f32 = 782.0 * 8.0 / 7.0;
const WINDOW_HEIGHT: f32 = 505.0 * 8.0 / 7.0;

fn main() {
    // 单实例：已有邮箱窗口时把旧窗口激活到前台，不重复拉起 IMAP 连接。
    // 先零等待探测，避免 acquire 内部的 1.2 秒竞态等待拖慢前台唤醒。
    if astrabar::core::support::is_single_instance_held(MAIL_MUTEX) {
        astrabar::core::support::activate_window_by_class(MAIL_WINDOW_CLASS);
        return;
    }
    let _singleton = match astrabar::core::support::acquire_single_instance(MAIL_MUTEX) {
        Some(guard) => guard,
        None => {
            // 极小概率的并发启动竞态：等到了锁但没抢到，仍然唤醒已有窗口。
            astrabar::core::support::activate_window_by_class(MAIL_WINDOW_CLASS);
            return;
        }
    };
    // 主程序 IPC 端口消失即退出；单独启动（没有主程序）时不启用。
    astrabar::core::support::spawn_ipc_parent_guard(
        astrabar::mail_ipc::IPC_ADDR,
        astrabar::mail_ipc::IPC_PORT,
        || std::process::exit(0),
    );

    let args: Vec<String> = std::env::args().skip(1).collect();
    let wants_open = args.first().map(|s| s == "--open").unwrap_or(false);
    let (account_id, uid) = if args.len() == 3 && wants_open {
        let account_id = astrabar::mail_ipc::base64url_decode(&args[1])
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let uid = args[2].parse::<u32>().ok();
        (account_id, uid)
    } else {
        (None, None)
    };

    let store = if wants_open && args.len() != 3 {
        MailStore::err_msg("无效的启动参数")
    } else {
        MailStore::opened(account_id.as_deref(), uid)
    };

    let title = match store.selected() {
        Some(mail) => format!("邮箱 — {}", mail.subject.chars().take(36).collect::<String>()),
        None => "星坞邮箱".to_string(),
    };

    dioxus::LaunchBuilder::desktop()
        .with_context(store)
        .with_cfg(
            dioxus::desktop::Config::new()
                // 去掉 WRY 默认的 Window / Edit 菜单栏。
                .with_menu(None)
                // 避免 WebView 加载前闪白，与 view.rs 的深色背景一致。
                .with_background_color((23, 23, 28, 255))
                // 窗口刚建好、WebView 尚未创建时定位，避免先闪现在左上角。
                .with_on_window(|window, _dom| {
                    use dioxus::desktop::tao::dpi::{PhysicalPosition, Position};
                    let Some(monitor) = window.current_monitor() else { return };
                    let screen = monitor.size();
                    let outer = window.outer_size();
                    let origin = monitor.position();
                    let x = origin.x + ((screen.width as i32 - outer.width as i32) / 2).max(0);
                    let y = origin.y + ((screen.height as i32 - outer.height as i32) / 2).max(0);
                    window.set_outer_position(Position::Physical(PhysicalPosition::new(x, y)));
                })
                .with_window(
                    dioxus::desktop::WindowBuilder::new()
                        .with_title(title)
                        .with_window_classname(MAIL_WINDOW_CLASS)
                        .with_inner_size(dioxus::desktop::LogicalSize::new(
                            WINDOW_WIDTH,
                            WINDOW_HEIGHT,
                        ))
                        // 固定尺寸：去掉 WS_THICKFRAME（没有可拖拽的缩放边框），
                        // 但保留 WS_MAXIMIZEBOX，最大化按钮照常可用（实测 IsZoomed 会变 true）。
                        .with_resizable(false)
                        .with_maximizable(true)
                        // 不显示原生标题栏；view.rs 的顶栏自绘承担拖动与窗口按钮。
                        // 固定尺寸去掉 WS_THICKFRAME，保留 WS_MAXIMIZEBOX 供双击最大化。
                        .with_decorations(false)
                        .with_theme(Some(dioxus::desktop::tao::window::Theme::Dark)),
                ),
        )
        .launch(view::app);
}

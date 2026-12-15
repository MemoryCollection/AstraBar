#![windows_subsystem = "windows"]
//! 星坞快速设置面板：Dioxus/WebView2 独立子进程。
//! - 单页：亮度/音量/电源模式 + Wi-Fi 列表。
//! - 独立进程：关闭即退出；窗口失焦自动关闭；主程序退出时 IPC 守护联动退出。
//! - 单实例互斥：再次打开时激活已有窗口。

mod actions;
mod pages;
mod state;
mod style;

use std::time::Duration;

use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;
use dioxus::prelude::*;

use state::PanelState;
use style::STYLE;

const PANEL_MUTEX: &str = r"Local\AstraBar.QuickPanelGuard";
const PANEL_WINDOW_CLASS: &str = "AstraBar.QuickPanel.Wry";
const WINDOW_TITLE: &str = "星坞 快速设置";
const WINDOW_WIDTH: f64 = 400.0;
const WINDOW_HEIGHT: f64 = 520.0;

/// 主程序传来的贴靠锚点：`--anchor-x <格中心x> --anchor-bottom <面板下沿y>`（物理像素）。
/// 单独启动面板时没有参数，退回主屏右下角。
fn anchor_from_args() -> Option<(i32, i32)> {
    let mut args = std::env::args().skip(1);
    let (mut ax, mut bottom) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--anchor-x" => ax = args.next().and_then(|v| v.parse().ok()),
            "--anchor-bottom" => bottom = args.next().and_then(|v| v.parse().ok()),
            _ => {}
        }
    }
    match (ax, bottom) {
        (Some(x), Some(b)) => Some((x, b)),
        _ => None,
    }
}

fn main() {
    if astrabar::core::support::is_single_instance_held(PANEL_MUTEX) {
        astrabar::core::support::activate_window_by_class(PANEL_WINDOW_CLASS);
        return;
    }
    let _guard = match astrabar::core::support::acquire_single_instance(PANEL_MUTEX) {
        Some(g) => g,
        None => {
            astrabar::core::support::activate_window_by_class(PANEL_WINDOW_CLASS);
            return;
        }
    };
    // 主程序 IPC 端口消失即跟随退出；单独启动面板时不启用（连接失败会自己退出）。
    astrabar::core::support::spawn_ipc_parent_guard(
        astrabar::mail_ipc::IPC_ADDR,
        astrabar::mail_ipc::IPC_PORT,
        || std::process::exit(0),
    );

    // 主程序会带上 Dock 上的锚点；没有参数（单独启动）就用右下角兜底。
    let anchor = anchor_from_args();

    dioxus::LaunchBuilder::desktop()
        .with_cfg(
            dioxus::desktop::Config::new()
                .with_menu(None)
                .with_background_color((30, 32, 39, 255))
                .with_on_window(move |window, _dom| {
                    use dioxus::desktop::tao::dpi::{PhysicalPosition, Position};
                    use dioxus::desktop::tao::platform::windows::WindowExtWindows;
                    if let Some(monitor) = window.current_monitor() {
                        let screen = monitor.size();
                        let origin = monitor.position();
                        let outer = window.outer_size();
                        let (x, y) = match anchor {
                            // 面板底边贴着 Dock 上沿，水平以那一格为中心（像系统快速设置贴着托盘）。
                            Some((ax, bottom)) => {
                                let w = outer.width as i32;
                                let x = (ax - w / 2).clamp(
                                    origin.x + 8,
                                    (origin.x + screen.width as i32 - w - 8).max(origin.x),
                                );
                                (x, (bottom - outer.height as i32).max(origin.y))
                            }
                            // 兜底：主屏右下角，底部留 96 物理像素避开 Dock。
                            None => (
                                origin.x + screen.width as i32 - outer.width as i32 - 24,
                                (origin.y + screen.height as i32 - outer.height as i32 - 96)
                                    .max(origin.y),
                            ),
                        };
                        window.set_outer_position(Position::Physical(PhysicalPosition::new(x, y)));
                    }
                    // 窗口是 with_visible(false) 建的：先打上工具窗口样式（不进任务栏/Alt+Tab），
                    // 再显示并抢前台——顺序反了就压不住建窗时登记的任务栏按钮，也没有焦点可失。
                    let hwnd = window.hwnd();
                    astrabar::core::support::mark_tool_window(hwnd);
                    astrabar::core::support::show_and_focus(hwnd);
                })
                .with_window(
                    dioxus::desktop::WindowBuilder::new()
                        .with_title(WINDOW_TITLE)
                        .with_window_classname(PANEL_WINDOW_CLASS)
                        .with_inner_size(dioxus::desktop::LogicalSize::new(WINDOW_WIDTH, WINDOW_HEIGHT))
                        .with_decorations(false)
                        .with_resizable(false)
                        .with_visible(false)
                        .with_skip_taskbar(true)
                        .with_theme(Some(dioxus::desktop::tao::window::Theme::Dark)),
                ),
        )
        .launch(app);
}

fn app() -> Element {
    // 失焦即关：comctl32 的子类化必须在窗口线程调用，所以放在 UI 的 hook 里。
    // 先确保面板拿到前台——没焦点就收不到 WM_ACTIVATE(失活)，失焦关闭永远不会触发。
    use_hook(|| {
        use dioxus::desktop::tao::platform::windows::WindowExtWindows;
        if let Some(panel) =
            dioxus::prelude::try_consume_context::<dioxus::desktop::DesktopContext>()
        {
            let hwnd = panel.hwnd();
            astrabar::core::support::show_and_focus(hwnd);
            astrabar::core::support::install_close_on_blur(hwnd);
        }
    });

    let st = use_signal(PanelState::default);
    use_context_provider(|| st);

    // 启动即拉取一次并主动扫描 Wi-Fi，之后每 4 秒刷新（信号/连接状态、音量被外部改动等）。
    use_future(move || async move {
        actions::refresh(st);
        actions::scan_wifi(st);
        loop {
            tokio::time::sleep(Duration::from_secs(4)).await;
            actions::refresh(st);
        }
    });

    let light = astrabar::core::color_mode::load_is_light();
    let css = astrabar_ui_style::with_local_mode(STYLE, light);
    rsx! {
        style { {css} }
        div { class: "app",
            div { class: "title-row",
                span { class: "title", "快速设置" }
                span { class: "sub", "星坞" }
                button {
                    class: "close",
                    onclick: move |_| dioxus::desktop::window().close(),
                    "×"
                }
            }
            {pages::home::view()}
        }
    }
}

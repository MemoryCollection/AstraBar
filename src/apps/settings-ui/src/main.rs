#![windows_subsystem = "windows"]
//! 星坞设置窗口：Dioxus/WebView2 独立子进程。
//! - 独立进程：关闭即退出，内存全部归还；主程序零 Dioxus 依赖。
//! - 配置走 data/ 下同一份 JSON，主程序 2 秒文件戳热加载。
//! - 单实例互斥；已有窗口再点开时激活到前台。

mod actions;
mod components;
mod config;
mod file_dialog;
mod pages;
mod state;
mod style;

use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;
use dioxus::prelude::*;

use astrabar_ui_style::titlebar::TitleBar;

use state::{SettingsState, PAGES};
use style::STYLE;

const SETTINGS_MUTEX: &str = r"Local\AstraBar.SettingsGuard";
/// 标题会变，用专用类名找已有窗口并激活。
const SETTINGS_WINDOW_CLASS: &str = "AstraBar.SettingsWindow.Wry";
const WINDOW_TITLE: &str = "星坞 设置";
/// 窗口尺寸（782×505 × 8/7 设计像素）。
const WINDOW_WIDTH: f32 = 782.0 * 8.0 / 7.0;
const WINDOW_HEIGHT: f32 = 505.0 * 8.0 / 7.0;

fn main() {
    if astrabar::core::support::is_single_instance_held(SETTINGS_MUTEX) {
        astrabar::core::support::activate_window_by_class(SETTINGS_WINDOW_CLASS);
        return;
    }
    let _guard = match astrabar::core::support::acquire_single_instance(SETTINGS_MUTEX) {
        Some(g) => g,
        None => {
            astrabar::core::support::activate_window_by_class(SETTINGS_WINDOW_CLASS);
            return;
        }
    };
    // 主程序 IPC 端口消失即跟随退出；单独启动设置窗口时不启用。
    astrabar::core::support::spawn_ipc_parent_guard(
        astrabar::mail_ipc::IPC_ADDR,
        astrabar::mail_ipc::IPC_PORT,
        || std::process::exit(0),
    );

    let mut initial = SettingsState::load();
    // 离屏/截图核对用：ASTRABAR_SETTINGS_PAGE=<页序号>（0 起）直接打开指定页。
    if let Ok(value) = std::env::var("ASTRABAR_SETTINGS_PAGE") {
        if let Ok(index) = value.trim().parse::<usize>() {
            if index < PAGES.len() {
                initial.page = index;
            }
        }
    }
    // DPI 跟随关闭时用物理尺寸建窗，配合 CSS zoom 倒数抵消 WebView2 的 DPR，
    // 系统缩放变化后设置窗口仍保持设计大小；开启时用逻辑尺寸随系统缩放。
    let follow_system_dpi = initial.general.settings_follow_system_dpi;
    let window_size = if follow_system_dpi {
        dioxus::desktop::tao::dpi::Size::Logical(dioxus::desktop::LogicalSize::new(
            WINDOW_WIDTH as f64,
            WINDOW_HEIGHT as f64,
        ))
    } else {
        dioxus::desktop::tao::dpi::Size::Physical(
            dioxus::desktop::tao::dpi::PhysicalSize::new(
                WINDOW_WIDTH.round() as u32,
                WINDOW_HEIGHT.round() as u32,
            ),
        )
    };

    dioxus::LaunchBuilder::desktop()
        .with_context(initial)
        .with_cfg(
            dioxus::desktop::Config::new()
                .with_menu(None)
                .with_background_color((30, 32, 39, 255))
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
                        .with_title(WINDOW_TITLE)
                        .with_window_classname(SETTINGS_WINDOW_CLASS)
                        .with_inner_size(window_size)
                        // 自绘标题栏：隐藏原生 caption；固定尺寸去掉 WS_THICKFRAME，
                        // 保留 WS_MAXIMIZEBOX，双击标题栏仍可最大化/还原。
                        .with_decorations(false)
                        .with_resizable(false)
                        .with_maximizable(true)
                        .with_theme(Some(dioxus::desktop::tao::window::Theme::Dark)),
                ),
        )
        .launch(app);
}

fn app() -> Element {
    let initial = use_context::<SettingsState>();
    let mut st = use_signal(|| initial);
    use_context_provider(|| st);

    // 邮箱页状态圆点来自 watch 心跳文件，窗口开着时定时重读；过期即为未运行。
    use_hook(|| {
        let mut poller = st;
        spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                {
                    let mut s = poller.write();
                    s.refresh_mail_watch_status();
                    s.refresh_dpi_zoom();
                }
            }
        });
    });

    let s = st.read();
    let page = s.page;
    let notice = s.notice.clone();
    let zoom = s.ui_scale * s.dpi_zoom;
    drop(s);

    let light = astrabar::core::color_mode::load_is_light();
    let css = astrabar_ui_style::with_local_mode(STYLE, light);
    let content = match page {
        0 => pages::general::view(),
        1 => pages::capsule::view(),
        2 => pages::dock::view(),
        3 => pages::weather::view(),
        4 => pages::mail::view(),
        5 => pages::calendar::view(),
        6 => pages::clipboard::view(),
        7 => pages::start::view(),
        8 => pages::wechat::view(),
        _ => pages::general::view(),
    };

    rsx! {
        style { {css} }
        div { class: "shell", style: "zoom: {zoom};",
            TitleBar { title: WINDOW_TITLE.to_string() }
            div { class: "app",
                aside { class: "sidebar",
                    div { class: "brand", "星坞" }
                    for (label, idx) in PAGES.iter().enumerate().map(|(i, l)| (*l, i)) {
                        button {
                            key: "nav-{idx}",
                            class: if idx == page { "nav active" } else { "nav" },
                            onclick: move |_| st.write().page = idx,
                            "{label}"
                        }
                    }
                    div { class: "sidebar-foot",
                        div { "右键胶囊打开设置" }
                        div { "Ctrl+Alt+O 退出" }
                    }
                }
                div { class: "main",
                    div { class: "scroll", {content} }
                    footer { class: "footer",
                        span { class: "notice", "{notice}" }
                        button { class: "btn", onclick: move |_| actions::revert(st), "还原" }
                        button { class: "btn active", onclick: move |_| actions::apply(st), "应用" }
                        button { class: "btn", onclick: move |_| dioxus::desktop::window().close(), "关闭" }
                    }
                }
            }
        }
    }
}

#![windows_subsystem = "windows"]
//! 星坞日历窗口：Dioxus/WebView2 独立子进程。
//! 由主程序点击胶囊日期或日程横幅按需拉起；数据读 data/calendar.json，关闭即退。
//! 「飞书任务」在界面上作为待办显示：新增/编辑/完成/删除都会回写飞书任务接口。

mod lunar_info;
mod style;
mod view;

use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;
use dioxus::prelude::*;

use astrabar::core::calendar::model::CalendarCache;
use view::CalendarState;

const CALENDAR_MUTEX: &str = r"Local\AstraBar.CalendarGuard";
pub(crate) const WINDOW_CLASS: &str = "AstraBar.CalendarWindow.Wry";
const WINDOW_TITLE: &str = "星坞 日历";
const WINDOW_WIDTH: f64 = 810.0;
const WINDOW_HEIGHT: f64 = 495.0;

fn main() {
    if astrabar::core::support::is_single_instance_held(CALENDAR_MUTEX) {
        astrabar::core::support::activate_window_by_class(WINDOW_CLASS);
        return;
    }
    let _guard = match astrabar::core::support::acquire_single_instance(CALENDAR_MUTEX) {
        Some(g) => g,
        None => {
            astrabar::core::support::activate_window_by_class(WINDOW_CLASS);
            return;
        }
    };
    // 主程序退出即跟随退出；单独启动时不启用。
    astrabar::core::support::spawn_ipc_parent_guard(
        astrabar::mail_ipc::IPC_ADDR,
        astrabar::mail_ipc::IPC_PORT,
        || std::process::exit(0),
    );

    let cache = astrabar::core::calendar::store::load_cache();
    let config = astrabar::core::calendar::store::load_config();
    let initial = CalendarState::new(cache, config.remind_minutes());

    dioxus::LaunchBuilder::desktop()
        .with_context(initial)
        .with_cfg(
            dioxus::desktop::Config::new()
                .with_menu(None)
                .with_background_color((27, 27, 33, 255))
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
                        .with_window_classname(WINDOW_CLASS)
                        .with_inner_size(dioxus::desktop::LogicalSize::new(WINDOW_WIDTH, WINDOW_HEIGHT))
                        .with_decorations(false)
                        .with_resizable(true)
                        .with_theme(Some(dioxus::desktop::tao::window::Theme::Dark)),
                ),
        )
        .launch(app);
}

fn app() -> Element {
    let initial = use_context::<CalendarState>();
    let mut st = use_signal(|| initial);
    use_context_provider(|| st);

    // 每次打开日历窗口同步一次飞书：先显示本地缓存，后台拉取完成后就地刷新。
    // 窗口可能在拉取期间被关闭，跨 await 写 Signal 用 catch_unwind 兜住避免崩进程。
    use_future(move || async move {
        let synced = tokio::task::spawn_blocking(|| {
            astrabar::core::calendar::sync_once()
        })
        .await;
        if let Ok(cache) = synced {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                st.write().apply_synced(cache);
            }));
        }
    });

    let light = astrabar::core::color_mode::load_is_light();
    let css = astrabar_ui_style::with_local_mode(style::STYLE, light);
    rsx! {
        style { {css} }
        {view::view()}
    }
}

/// 供 view 层写盘的小工具（勾选/添加后保存缓存）。
pub(crate) fn save_cache(cache: &CalendarCache) {
    let _ = astrabar::core::calendar::store::save_cache(cache);
}

//! 从胶囊日期拉起独立日历窗口（Dioxus 子进程）。关闭即退，主程序零 Dioxus 依赖。

use std::path::PathBuf;

/// 与 calendar-app/main.rs 的窗口类名一致，用于唤醒已有窗口。
const CALENDAR_WINDOW_CLASS: &str = "AstraBar.CalendarWindow.Wry";

fn calendar_exe() -> PathBuf {
    let dir = astrabar::core::support::exe_dir();
    let exe = dir.join("astrabar-calendar.exe");
    if exe.exists() {
        return exe;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(if cfg!(debug_assertions) { "debug" } else { "release" })
        .join("astrabar-calendar.exe")
}

/// 点击胶囊日期：已有日历窗口就激活置前，否则拉起子进程。
pub fn open_calendar() {
    if astrabar::core::support::activate_window_by_class(CALENDAR_WINDOW_CLASS) {
        return;
    }
    let exe = calendar_exe();
    if !exe.exists() {
        eprintln!("日历窗口程序不存在：{}", exe.display());
        return;
    }
    if let Err(e) = astrabar::core::system::child_job::spawn(&exe, &[] as &[&str]) {
        eprintln!("启动日历窗口失败：{e}");
    }
}

//! 打开 GPUI Kit 设置子进程。主程序自身不加载 GPUI，子进程关闭即释放全部内存。

use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
};

/// 设置窗口标题（与 settings-ui/main.rs 的 TitlebarOptions.title 一致）。
const SETTINGS_TITLE: &str = "星坞 设置";

/// 若设置窗口已打开，把它唤醒到前台；返回是否找到。
fn wake_existing() -> bool {
    let title: Vec<u16> = SETTINGS_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(hwnd) = FindWindowW(None, PCWSTR(title.as_ptr())) else { return false; };
        if hwnd.0.is_null() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
        true
    }
}

/// 子进程 exe 与主程序同目录（build-release 会一起产出）。
fn settings_exe() -> PathBuf {
    let dir = astrabar::core::support::exe_dir();
    let exe = dir.join("astrabar-settings.exe");
    if exe.exists() {
        return exe;
    }
    // 开发期：workspace 的 target/debug 或 target/release 同级目录。
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("target")
        .join(if cfg!(debug_assertions) { "debug" } else { "release" })
        .join("astrabar-settings.exe");
    dev
}

/// 启动设置窗口：已打开则唤醒置前，否则拉起子进程。
/// 子进程仍保留命名互斥体兜底（防止主程序之外的重复启动）。
pub fn open_settings() {
    if wake_existing() {
        return;
    }
    let exe = settings_exe();
    if !exe.exists() {
        eprintln!("设置窗口程序不存在：{}", exe.display());
        return;
    }
    // 不能加 CREATE_NO_WINDOW：窗口系统会把窗口创建在屏幕外（-25600），表现为窗口打不开。
    // 主程序与子进程都是 windows_subsystem=windows，本身无控制台，也不会闪黑框。
    let mut cmd = std::process::Command::new(&exe);
    if let Err(e) = cmd.spawn() {
        eprintln!("启动设置窗口失败：{e}");
    }
}

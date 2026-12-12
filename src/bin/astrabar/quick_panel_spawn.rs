//! 打开快速设置子进程（Dioxus/WebView2）。主程序自身不加载 Dioxus，子进程关闭即释放全部内存。

use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowRect, IsIconic, IsWindowVisible, SetForegroundWindow, SetWindowPos,
    ShowWindow, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE,
};

/// 与 quick-panel/main.rs 的 WindowBuilder title 一致。
const PANEL_TITLE: &str = "星坞 快速设置";
/// 与 quick-panel/main.rs 的 window classname 一致（单实例激活用）。
const PANEL_WINDOW_CLASS: &str = "AstraBar.QuickPanel.Wry";

/// 唤醒已开的面板，并按当前 Dock 位置重新贴靠。找不到可见窗口返回 false。
fn wake_existing(anchor_x: i32, bottom_y: i32) -> bool {
    let title: Vec<u16> = PANEL_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
    let class: Vec<u16> = PANEL_WINDOW_CLASS.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        // 先按标题找，再用窗口类名兜底（Dioxus 的标题可能带后缀）。
        let hwnd = FindWindowW(None, PCWSTR(title.as_ptr()))
            .or_else(|_| FindWindowW(PCWSTR(class.as_ptr()), None))
            .unwrap_or_default();
        if hwnd.0.is_null() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        // Dock 的缩放/位置可能变过：保持尺寸，只挪到新锚点。
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            let _ = SetWindowPos(
                hwnd,
                None,
                anchor_x - w / 2,
                bottom_y - h,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
        true
    }
}

fn panel_exe() -> PathBuf {
    let dir = astrabar::core::support::exe_dir();
    let exe = dir.join("astrabar-quick-panel.exe");
    if exe.exists() {
        return exe;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("target")
        .join(if cfg!(debug_assertions) { "debug" } else { "release" })
        .join("astrabar-quick-panel.exe")
}

/// 已打开则唤醒并重新贴靠，否则拉起子进程。
///
/// `anchor_x` 是 Dock 里「快速设置」格的屏幕中心 x，`bottom_y` 是面板下沿该贴的 y
/// （Dock 上沿再往上留一点缝）。两者都是物理像素，和 tao 的 `PhysicalPosition` 同一坐标系。
pub fn open_quick_panel(anchor_x: i32, bottom_y: i32) {
    if wake_existing(anchor_x, bottom_y) {
        return;
    }
    let exe = panel_exe();
    if !exe.exists() {
        eprintln!("快速设置面板程序不存在：{}", exe.display());
        return;
    }
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("--anchor-x")
        .arg(anchor_x.to_string())
        .arg("--anchor-bottom")
        .arg(bottom_y.to_string());
    if let Err(e) = cmd.spawn() {
        eprintln!("启动快速设置面板失败：{e}");
    }
}

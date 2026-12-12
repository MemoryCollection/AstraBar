//! @file       hotkey.rs
//! @role       全局热键注册与分发
//! @functions
//!   - HK_TOGGLE / HK_TRAY       Ctrl+Alt+Space / Ctrl+Alt+L（均切开始菜单，`--hotkeys` 才注册）
//!   - HK_QUIT                   Ctrl+Alt+O：退出程序（默认常开）
//!   - register_hotkeys(hwnd)    注册开始菜单热键
//!   - register_quit_hotkey(hwnd) 注册退出热键（不依赖任何启动参数）
//!   - unregister_hotkeys(hwnd) 退出时注销
//!   - handle_hotkey(wparam)    判断/分发热键消息
//! @depends    windows-rs
//! @state      设置从开始菜单进入；Ctrl+Alt+O 退出，任务栏隐藏后这是唯一可靠的退出入口

use windows::Win32::Foundation::{WPARAM, HWND};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, VK_SPACE,
};

pub const HK_TOGGLE: i32 = 1;   // Ctrl+Alt+Space：唤出/隐藏开始菜单
pub const HK_TRAY: i32 = 2;     // Ctrl+Alt+L：打开开始菜单
pub const HK_QUIT: i32 = 3;     // Ctrl+Alt+O：退出程序

/// 注册开始菜单热键（`--hotkeys` 调试开关）。返回成功注册的数量，失败逐个跳过不致命。
pub unsafe fn register_hotkeys(hwnd: HWND) -> usize {
    let mut ok = 0;
    // Win+Shift+Space 在 Win11 被输入法/触摸键盘占用，改用 Ctrl+Alt 组合降低冲突。
    // MOD_CONTROL=2, MOD_ALT=1
    match RegisterHotKey(Some(hwnd), HK_TOGGLE, MOD_CONTROL | MOD_ALT, VK_SPACE.0 as u32) {
        Ok(_) => ok += 1,
        Err(e) => eprintln!("热键 HK_TOGGLE 注册失败: {e:?}"),
    }
    // 'L' = 0x4C（Lumina）
    match RegisterHotKey(Some(hwnd), HK_TRAY, MOD_CONTROL | MOD_ALT, 0x4C) {
        Ok(_) => ok += 1,
        Err(e) => eprintln!("热键 HK_TRAY 注册失败: {e:?}"),
    }
    ok
}

/// 注册 Ctrl+Alt+O 退出热键。**默认常开**，不受 `--hotkeys` 影响。
///
/// 任务栏被隐藏、托盘被接管之后，用户手上几乎没有别的退出入口，
/// 因此这个热键不能做成调试开关。注册失败（被别的程序占用）只记日志、不影响启动。
pub unsafe fn register_quit_hotkey(hwnd: HWND) -> Result<(), windows::core::Error> {
    // 'O' = 0x4F（Quit / Off）
    RegisterHotKey(Some(hwnd), HK_QUIT, MOD_CONTROL | MOD_ALT, 0x4F)
}

#[allow(dead_code)]
pub unsafe fn unregister_hotkeys(hwnd: HWND) {
    let _ = UnregisterHotKey(Some(hwnd), HK_TOGGLE);
    let _ = UnregisterHotKey(Some(hwnd), HK_TRAY);
    let _ = UnregisterHotKey(Some(hwnd), HK_QUIT);
}

/// 是否是本模块注册的热键。
pub fn handle_hotkey(wparam: WPARAM) -> Option<i32> {
    match wparam.0 {
        x if x == HK_TOGGLE as usize => Some(HK_TOGGLE),
        x if x == HK_TRAY as usize => Some(HK_TRAY),
        x if x == HK_QUIT as usize => Some(HK_QUIT),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_hotkey_id_is_distinct_and_dispatches() {
        // 三个热键 id 必须互不相同，否则 WM_HOTKEY 的 wParam 会认错动作。
        assert_ne!(HK_QUIT, HK_TOGGLE);
        assert_ne!(HK_QUIT, HK_TRAY);
        assert_eq!(handle_hotkey(WPARAM(HK_QUIT as usize)), Some(HK_QUIT));
        assert_eq!(handle_hotkey(WPARAM(HK_TOGGLE as usize)), Some(HK_TOGGLE));
        assert_eq!(handle_hotkey(WPARAM(99)), None);
    }
}

use super::*;

/// 用 ShellExecute 启动程序（开始菜单与 Dock 固定项）。
pub fn launch(path: &str) -> bool {
    let wide = wide(path);
    let ret = unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("open"),
            PCWSTR(wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    let ok = (ret.0 as isize) > 32;
    crate::core::support::debug(&format!("launch {} ok={} ret={}", path, ok, ret.0 as isize));
    ok
}

/// 固定项右键——在资源管理器中选中 exe 所在文件。
pub fn reveal_in_explorer(path: &str) -> bool {
    let params = format!("/select,\"{path}\"");
    let wide = wide(&params);
    let ret = unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("open"),
            windows::core::w!("explorer.exe"),
            PCWSTR(wide.as_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
    (ret.0 as isize) > 32
}

/// 激活一个运行中的程序窗口（前置；仅在最小化时先恢复显示）。
///
/// `IsWindow` 先校验句柄，避免 Dock 刷新间隙点到已销毁的 HWND。
/// 不能无条件 `ShowWindow(SW_RESTORE)`——`SW_RESTORE` 对**最大化**窗口的语义是
/// 「取消最大化」，会把用户点开的最大化窗口还原成普通大小。只有 `IsIconic` 为真
/// （最小化）时才需要恢复，普通/最大化窗口保持原状直接前置。
/// 调用方必须在本进程的 `with_state` 借用之外调用：本函数会同步投递
/// `WM_ACTIVATEAPP` / `WM_KILLFOCUS`，重入 `RefCell::borrow_mut()` 会 panic
/// 并穿透 `extern "system"` 窗口过程，最终以 0xC0000409 崩溃（真机复现）。
/// 按 PID 找到该程序的可见主窗口并激活（不切换最小化语义）。
/// 用于点击任务管理器实时托盘图：托盘宿主 HWND 是消息窗口，不是用户看到的主窗口。
/// 找不到时返回 false，调用方再回退到启动程序。
pub fn activate_pid_window(pid: u32) -> bool {
    if pid == 0 || pid == unsafe { GetCurrentProcessId() } {
        return false;
    }
    let mut ctx = PidWindowCtx { pid, hwnd: 0 };
    unsafe {
        let _ = EnumWindows(
            Some(pid_window_cb),
            LPARAM(&mut ctx as *mut PidWindowCtx as isize),
        );
    }
    if ctx.hwnd == 0 {
        return false;
    }
    unsafe { activate_window(ctx.hwnd) };
    true
}

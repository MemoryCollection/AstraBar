use super::*;

pub struct PidWindowCtx {
    pub pid: u32,
    pub hwnd: usize,
}

pub unsafe extern "system" fn pid_window_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut PidWindowCtx);
    let pid = pid_from_hwnd(hwnd.0 as usize);
    if pid == ctx.pid {
        let title_len = GetWindowTextLengthW(hwnd);
        let taskbar = is_taskbar_app(hwnd);
        crate::core::support::debug(&format!(
            "pid window scan hwnd={} pid={} taskbar={} title_len={} visible={}",
            hwnd.0 as usize, pid, taskbar, title_len, IsWindowVisible(hwnd).as_bool()
        ));
        if taskbar && title_len > 0 {
            ctx.hwnd = hwnd.0 as usize;
            return BOOL(0);
        }
    }
    BOOL(1)
}

pub unsafe fn activate_window(hwnd: usize) {
    let h = HWND(hwnd as *mut core::ffi::c_void);
    if !IsWindow(Some(h)).as_bool() {
        crate::core::support::debug(&format!("activate skip stale hwnd={}", hwnd));
        return;
    }
    let iconic = IsIconic(h).as_bool();
    let zoomed = IsZoomed(h).as_bool();
    if iconic {
        let _ = ShowWindow(h, SW_RESTORE);
    }
    let _ = SetForegroundWindow(h);
    crate::core::support::debug(&format!(
        "activate hwnd={} iconic={} zoomed={} fg={}",
        hwnd,
        iconic,
        zoomed,
        GetForegroundWindow().0 as usize
    ));
}

/// 点击运行中图标的切换语义——前台且非最小化则最小化，否则恢复最小化窗口并激活。
/// 「前台」= 实时 `GetForegroundWindow()` 命中，或 `recently_foreground`（调用方用 100 ms
/// 前台采样提前判定的「点击前它刚在前台」）。后者必不可少：点 Dock 图标会先把本窗激活，
/// 系统还会把前台清成 NULL，等到这里再查已经读不到原窗口了。
/// 与 `activate_window` 一样必须在 `with_state` 借用之外调用，避免同步失焦消息重入。
pub unsafe fn activate_or_minimize(hwnd: usize, recently_foreground: bool) {
    let h = HWND(hwnd as *mut core::ffi::c_void);
    if !IsWindow(Some(h)).as_bool() {
        crate::core::support::debug(&format!("activate/minimize skip stale hwnd={}", hwnd));
        return;
    }
    let iconic = IsIconic(h).as_bool();
    let zoomed = IsZoomed(h).as_bool();
    let was_foreground = is_foreground(hwnd) || recently_foreground;
    crate::core::support::debug(&format!(
        "toggle decide hwnd={} iconic={} zoomed={} recent_fg={} was_fg={}",
        hwnd, iconic, zoomed, recently_foreground, was_foreground
    ));
    if was_foreground && !iconic {
        let _ = ShowWindow(h, SW_MINIMIZE);
        crate::core::support::debug(&format!("minimize hwnd={} zoomed={}", hwnd, zoomed));
    } else {
        crate::core::support::debug(&format!(
            "activate click hwnd={} iconic={} zoomed={} fg={}",
            hwnd,
            iconic,
            zoomed,
            GetForegroundWindow().0 as usize
        ));
        activate_window(hwnd);
    }
}

/// 自绘菜单「关闭」——对该 PID 的可见顶层窗口投递 WM_CLOSE，给程序保存机会。
/// pid 取不到时退回直接关闭锚点窗口；一律跳过本程序自身。
pub fn close_windows(hwnd: usize, pid: u32) {
    let self_pid = unsafe { GetCurrentProcessId() };
    let mut ctx = CloseCtx {
        pid,
        self_pid,
        count: 0,
    };
    if pid != 0 && pid != self_pid {
        unsafe {
            let _ = EnumWindows(
                Some(close_cb),
                windows::Win32::Foundation::LPARAM(&mut ctx as *mut CloseCtx as isize),
            );
        }
    }
    if ctx.count == 0 && hwnd != 0 {
        let h = HWND(hwnd as *mut core::ffi::c_void);
        if unsafe { IsWindow(Some(h)).as_bool() } {
            let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            ctx.count = 1;
        }
    }
    crate::core::support::debug(&format!(
        "close windows pid={} hwnd={} posted={}", pid, hwnd, ctx.count
    ));
}

pub struct CloseCtx {
    pub pid: u32,
    pub self_pid: u32,
    pub count: u32,
}

pub unsafe extern "system" fn close_cb(
    hwnd: windows::Win32::Foundation::HWND,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::core::BOOL {
    let ctx = &mut *(lparam.0 as *mut CloseCtx);
    if !IsWindowVisible(hwnd).as_bool()
        || !GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null()
    {
        return windows::core::BOOL(1);
    }
    if GetWindowTextLengthW(hwnd) <= 0 {
        return windows::core::BOOL(1);
    }
    let h = hwnd.0 as usize;
    let owner = pid_from_hwnd(h);
    if owner == 0 || owner == ctx.self_pid || owner != ctx.pid {
        return windows::core::BOOL(1);
    }
    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
    ctx.count += 1;
    windows::core::BOOL(1)
}

/// 该窗口当前是否在前台（Dock 运行指示器用）。
pub unsafe fn is_foreground(hwnd: usize) -> bool {
    let h = GetForegroundWindow();
    !h.0.is_null() && h.0 as usize == hwnd
}

pub fn wide(text: &str) -> Vec<u16> {
    OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub struct HandleGuard(pub HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.0); }
    }
}

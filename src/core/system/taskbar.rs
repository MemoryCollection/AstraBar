//! @file       taskbar.rs
//! @role       系统任务栏运行时隐藏与退出恢复
//! @functions
//!   - TaskbarHider::start() -> Result<Self, String>  校验 Explorer 属主后隐藏任务栏、撑满工作区并启动守护
//!   - TaskbarHider::reshide()                        Explorer 重启后立刻重新隐藏并重新撑满工作区（全局入口）
//!   - TaskbarHider::is_hidden() -> bool              任务栏当前是否处于隐藏状态
//!   - find_explorer_taskbar() -> Option<HWND>        枚举并只认 explorer.exe 的 Shell_TrayWnd（供托盘托管复用）
//!   - expand_work_area() / restore_work_area(..)     (private) 工作区撑满/还原（去掉任务栏占位）
//!   - is_explorer_exe(path) -> bool                  (private) 进程路径文件名判断（大小写不敏感）
//! @depends    windows-rs (Win32_UI_WindowsAndMessaging), win::appicon::exe_from_hwnd
//! @state      隐藏后把工作区撑满整屏（否则其他程序最大化仍给任务栏留一条空白），退出按原始工作区还原

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetSystemMetrics, IsWindowVisible, ShowWindow, SystemParametersInfoW,
    SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA, SPI_SETWORKAREA, SPIF_SENDCHANGE, SW_HIDE, SW_SHOW,
};

/// 守护线程轮询间隔：只做一次 IsWindowVisible，开销可忽略。
const GUARD_INTERVAL: Duration = Duration::from_millis(500);

/// 是否有隐藏器在运行：TaskbarCreated 时由窗口过程调用 reshide()。
static HIDING: AtomicBool = AtomicBool::new(false);

/// 任务栏隐藏器。Drop 时先停守护线程，再恢复任务栏与工作区。
pub struct TaskbarHider {
    stop: Arc<AtomicBool>,
    guard: Option<JoinHandle<()>>,
    /// 隐藏前的工作区，退出时原样还回去（None 表示没改过，或原值就是整屏）。
    restore_work_area: Option<RECT>,
}

impl Drop for TaskbarHider {
    fn drop(&mut self) {
        HIDING.store(false, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
        if let Some(g) = self.guard.take() {
            let _ = g.join();
        }
        // 只要 start 成功接管过隐藏，退出就负责恢复——即使启动时任务栏已经是隐藏的
        // （那是上一个实例被强杀后留下的，不能因为「不是我藏的」就不还）。
        if let Some(hwnd) = find_explorer_taskbar() {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
            eprintln!("系统任务栏已恢复显示");
        }
        // 任务栏重新可见后 Explorer 会自己重算工作区；这里再兜一次底，避免它没算。
        if let Some(rect) = self.restore_work_area.take() {
            if restore_work_area(&rect) {
                eprintln!("工作区已还原");
            }
        }
    }
}

impl TaskbarHider {
    /// 启动隐藏：只处理 Explorer 自己的任务栏，第三方宿主一律跳过。
    pub fn start() -> Result<Self, String> {
        let hwnd = find_explorer_taskbar().ok_or("找不到 Explorer 的 Shell_TrayWnd")?;
        // 启动时若已经是隐藏状态（强杀后立刻重启），不要把它当成「无需恢复」。
        let already_hidden = !unsafe { IsWindowVisible(hwnd) }.as_bool();
        if !already_hidden {
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return Err("任务栏隐藏未生效，放弃接管".into());
        }

        // 光隐藏窗口不够——任务栏的 AppBar 预留还在工作区里，
        // 其他程序最大化时底部仍会空出一条任务栏宽的“占位”。这里把工作区撑满整屏。
        // 若原值已经是整屏，说明是上个实例强杀后遗留的撑满态，写回去等于没还原，
        // 直接丢弃记录，交给 Explorer 在任务栏重新可见后自己重算。
        let restore_work_area = expand_work_area().filter(|r| !same_rect(r, &screen_rect()));

        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let area = work_area();
        let guard = thread::Builder::new()
            .name("taskbar-hide-guard".into())
            .spawn(move || {
                while !thread_stop.load(Ordering::SeqCst) {
                    thread::sleep(GUARD_INTERVAL);
                    if let Some(hwnd) = find_explorer_taskbar() {
                        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
                        }
                    }
                    // Explorer 在全屏切换/重启后可能把工作区改回去，发现被缩就再撑满。
                    if let Some(full) = area {
                        if work_area().map_or(false, |cur| !same_rect(&cur, &full)) {
                            let _ = set_work_area(&full, false);
                        }
                    }
                }
            })
            .map_err(|e| format!("守护线程启动失败: {e}"))?;

        HIDING.store(true, Ordering::SeqCst);
        eprintln!("系统任务栏已隐藏（退出程序后自动恢复）");
        Ok(Self { stop, guard: Some(guard), restore_work_area })
    }

    /// Explorer 重启后立即重新隐藏新任务栏；未启用隐藏器时是空操作。
    pub fn reshide() {
        if !HIDING.load(Ordering::SeqCst) {
            return;
        }
        if let Some(hwnd) = find_explorer_taskbar() {
            let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        // Explorer 重启后工作区会被重算成「扣掉任务栏」，这里同步再撑满。
        let full = screen_rect();
        if work_area().map_or(false, |cur| !same_rect(&cur, &full)) {
            let _ = set_work_area(&full, false);
        }
    }

    /// 任务栏当前是否不可见（真机探针/自检用）。
    pub fn is_hidden() -> bool {
        match find_explorer_taskbar() {
            Some(hwnd) => !unsafe { IsWindowVisible(hwnd) }.as_bool(),
            None => false,
        }
    }
}

// ── 工作区 ────────────────────────────────────────────────────────────────

/// 整屏矩形（物理像素）。
fn screen_rect() -> RECT {
    RECT {
        left: 0,
        top: 0,
        right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
        bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) },
    }
}

/// 读当前工作区。
fn work_area() -> Option<RECT> {
    let mut rect = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut rect as *mut RECT as *mut _), Default::default()) }
        .ok()
        .map(|_| rect)
}

/// 写工作区。
///
/// `broadcast=false` 时必须用：带 SPIF_SENDCHANGE 会发 WM_SETTINGCHANGE，Explorer 的任务栏
/// 收到后立刻用它自己的 AppBar 位置把工作区再盖回去（实测「返回 TRUE 但值没变」），
/// 所以撑满这一步只能静默写；退出还原时才广播，让已最大化的窗口缩回任务栏上方。
fn set_work_area(rect: &RECT, broadcast: bool) -> bool {
    let mut value = *rect;
    let flags = if broadcast { SPIF_SENDCHANGE } else { Default::default() };
    unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some(&mut value as *mut RECT as *mut _),
            flags,
        )
    }
    .is_ok()
}

fn same_rect(a: &RECT, b: &RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

/// 把工作区撑满整屏，返回原始工作区（供退出还原）。失败返回 None。
fn expand_work_area() -> Option<RECT> {
    let old = work_area()?;
    let full = screen_rect();
    if same_rect(&old, &full) {
        return Some(old);
    }
    if !set_work_area(&full, false) {
        return None;
    }
    Some(old)
}

/// 还原工作区（退出时调用；带广播让已最大化的窗口缩回任务栏上方）。
fn restore_work_area(rect: &RECT) -> bool {
    set_work_area(rect, true)
}

/// 找到 Explorer 进程自己的 Shell_TrayWnd；托盘托管开启时 FindWindow 可能命中假窗口，
/// 这里按进程路径过滤，绝不隐藏第三方任务栏宿主。
pub fn find_explorer_taskbar() -> Option<HWND> {
    // 托盘托管开启时会有第二个 Shell_TrayWnd（我们的假窗口），
    // FindWindowW 可能命中它。改为枚举所有同类窗口并按 exe 属主筛出 Explorer 的那个。
    struct Ctx {
        found: Option<HWND>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        let mut class = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n.min(64)]);
        if class == "Shell_TrayWnd" {
            let exe = crate::core::tray::appicon::exe_from_hwnd(hwnd.0 as usize);
            if is_explorer_exe(&exe) {
                ctx.found = Some(hwnd);
                return BOOL(0); // 找到即停
            }
        }
        BOOL(1)
    }
    let mut ctx = Ctx { found: None };
    unsafe {
        let _ = EnumWindows(
            Some(cb),
            LPARAM(&mut ctx as *mut Ctx as isize),
        );
    }
    ctx.found
}

fn is_explorer_exe(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case("explorer.exe"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::is_explorer_exe;

    #[test]
    fn only_explorer_taskbar_is_hidden() {
        assert!(is_explorer_exe(r"C:\Windows\explorer.exe"));
        assert!(is_explorer_exe(r"C:\Windows\EXPLORER.EXE"));
        assert!(!is_explorer_exe(r"C:\Tools\retrobar.exe"));
        assert!(!is_explorer_exe(""));
    }
}

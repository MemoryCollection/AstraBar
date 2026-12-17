#![windows_subsystem = "windows"]
//! 星坞快速设置面板：Win32 分层窗 + GDI+ 自绘的独立子进程。
//! - 单页：亮度/音量/电源模式 + Wi-Fi 列表；失焦自动关闭，主程序退出联动退出。
//! - 单实例互斥：再次打开时激活已有窗口，由主程序按 Dock 锚点重新贴靠。
//! - 系统查询/写入全在工作线程，UI 线程只更新内存状态并重绘一帧。

mod actions;
mod app;
mod input;
mod layout;
mod paint;
mod state;
mod view;

use std::sync::mpsc::channel;

use astrabar::core::support::{
    acquire_single_instance, activate_window_by_class, is_single_instance_held, show_and_focus,
    spawn_ipc_parent_guard,
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, MDT_EFFECTIVE_DPI,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetMessageW, KillTimer, LoadCursorW, RegisterClassExW,
    SetTimer, SetWindowPos, TranslateMessage, WNDCLASSEXW, CS_HREDRAW,
    CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_NOZORDER, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_POPUP,
};

use app::{Panel, PANEL};
use layout::Layout;
use paint::{gdiplus_shutdown, gdiplus_startup, Canvas, Fonts};
use state::{Hit, PanelState};

const PANEL_MUTEX: &str = r"Local\AstraBar.QuickPanelGuard";
/// 与主程序 quick_panel_spawn.rs / apps.rs 的过滤名单一致，不动它们也能找到本窗。
const PANEL_WINDOW_CLASS: &str = "AstraBar.QuickPanel.Wry";
const WINDOW_TITLE: &str = "星坞 快速设置";
pub(crate) const TIMER_REFRESH: usize = 1;
pub(crate) const TIMER_BLUR: usize = 2;
pub(crate) const TIMER_OUTSIDE: usize = 3;
pub(crate) const BLUR_DELAY_MS: u32 = 150;
const REFRESH_MS: u32 = 4000;
const OUTSIDE_CHECK_MS: u32 = 60;

/// 主程序传来的贴靠锚点：`--anchor-x <格中心x> --anchor-bottom <面板下沿y>`（物理像素）。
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
    ax.zip(bottom)
}

fn current_scale(hwnd: HWND) -> f32 {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.0.is_null() {
        return 1.0;
    }
    let (mut x, mut y) = (96u32, 96u32);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    (x.max(48) as f32 / 96.0).clamp(0.75, 3.0)
}

fn rebuild_render(layout: Layout) -> Option<(Canvas, Fonts)> {
    let canvas = Canvas::new(layout.width, layout.height).ok()?;
    let fonts = Fonts::new(layout.scale).ok()?;
    Some((canvas, fonts))
}

fn place_window(hwnd: HWND, l: &Layout, anchor: Option<(i32, i32)>) {
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.0.is_null() {
        return;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return;
    }
    let (ox, oy) = (info.rcMonitor.left, info.rcMonitor.top);
    let (sw, sh) = (info.rcMonitor.right - ox, info.rcMonitor.bottom - oy);
    let (x, y) = match anchor {
        // 面板底边贴 Dock 上沿，水平以那一格为中心。
        Some((ax, bottom)) => {
            let x = (ax - l.width / 2).clamp(ox + 8, (ox + sw - l.width - 8).max(ox));
            (x, (bottom - l.height).max(oy))
        }
        // 单独启动：主屏右下角，底部留 96 物理像素避开 Dock。
        None => (ox + sw - l.width - 24, (oy + sh - l.height - 96).max(oy)),
    };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x,
            y,
            l.width,
            l.height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if is_single_instance_held(PANEL_MUTEX) {
        activate_window_by_class(PANEL_WINDOW_CLASS);
        return;
    }
    let _guard = match acquire_single_instance(PANEL_MUTEX) {
        Some(g) => g,
        None => {
            activate_window_by_class(PANEL_WINDOW_CLASS);
            return;
        }
    };
    spawn_ipc_parent_guard(
        astrabar::mail_ipc::IPC_ADDR,
        astrabar::mail_ipc::IPC_PORT,
        || std::process::exit(0),
    );

    let token = match gdiplus_startup() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("GDI+ 初始化失败：{e}");
            return;
        }
    };
    let anchor = anchor_from_args();

    unsafe {
        let instance = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("获取模块句柄失败：{e}");
                gdiplus_shutdown(token);
                return;
            }
        };
        let class: Vec<u16> =
            PANEL_WINDOW_CLASS.encode_utf16().chain(std::iter::once(0)).collect();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(app::wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
        let title: Vec<u16> = WINDOW_TITLE.encode_utf16().chain(std::iter::once(0)).collect();
        let initial = Layout::new(1.0);
        let hwnd = match CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            initial.width,
            initial.height,
            None,
            None,
            Some(instance.into()),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("创建面板窗口失败：{e}");
                gdiplus_shutdown(token);
                return;
            }
        };

        // 按窗口实际所在屏的 DPI 重建布局/画布：多屏不同缩放下锚点仍是物理像素。
        let layout = Layout::new(current_scale(hwnd));
        let Some((canvas, fonts)) = rebuild_render(layout.clone()) else {
            gdiplus_shutdown(token);
            return;
        };
        place_window(hwnd, &layout, anchor);

        let (tx, rx) = channel();
        let panel = Panel {
            hwnd,
            canvas,
            fonts,
            layout,
            state: PanelState::default(),
            tx,
            rx,
            hover: Hit::None,
            drag: None,
            worker_busy: false,
            light: astrabar::core::color_mode::load_is_light(),
            outside_ready: false,
            prev_mouse_down: false,
        };
        PANEL.with(|cell| *cell.borrow_mut() = Some(panel));
        let _ = SetTimer(Some(hwnd), TIMER_REFRESH, REFRESH_MS, None);
        let _ = SetTimer(Some(hwnd), TIMER_OUTSIDE, OUTSIDE_CHECK_MS, None);
        // 启动即拉一次；工作线程结束会 PostMessage 回 UI 线程。
        PANEL.with(|cell| {
            if let Some(p) = cell.borrow_mut().as_mut() {
                p.worker_busy = true;
                actions::refresh(p.tx.clone(), p.hwnd);
            }
        });
        show_and_focus(hwnd.0 as isize);

        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = KillTimer(Some(hwnd), TIMER_REFRESH);
        let _ = KillTimer(Some(hwnd), TIMER_BLUR);
        let _ = KillTimer(Some(hwnd), TIMER_OUTSIDE);
    }

    // Canvas/Fonts 必须在 GDI+ 关闭前释放。
    PANEL.with(|cell| *cell.borrow_mut() = None);
    gdiplus_shutdown(token);
}

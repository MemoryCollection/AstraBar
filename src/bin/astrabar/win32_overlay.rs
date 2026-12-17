//! Win32 浮层窗口底座：无边框、置顶、不抢焦点、按像素 alpha 命中。
//! 绘制由 render::Canvas 负责，这里只管窗口生命周期和显示器枚举。

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, MDT_EFFECTIVE_DPI,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, LoadCursorW, LoadIconW, RegisterClassExW, SetWindowPos, ShowWindow,
    CS_HREDRAW, CS_VREDRAW, HWND_TOPMOST, IDC_ARROW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SW_SHOWNORMAL, SW_SHOWNOACTIVATE, WNDCLASSEXW, WNDPROC, WS_EX_APPWINDOW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
};

pub type OverlayResult<T> = Result<T, Box<dyn std::error::Error>>;

/// 一块显示器的物理像素矩形与有效 DPI。
/// DPI 单独取出来，是因为布局必须按 dpi/96 缩放，否则 125% 缩放下 UI 只有设计尺寸的 0.8。
#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub dpi: u32,
}

impl Monitor {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// 枚举所有显示器的物理像素矩形（rcMonitor）与各自 DPI。
pub fn enumerate_monitors() -> OverlayResult<Vec<Monitor>> {
    struct Context {
        monitors: Vec<Monitor>,
    }

    unsafe extern "system" fn enum_callback(
        monitor: windows::Win32::Graphics::Gdi::HMONITOR,
        _hdc: windows::Win32::Graphics::Gdi::HDC,
        _clip: *mut RECT,
        data: LPARAM,
    ) -> windows::core::BOOL {
        let ctx = &mut *(data.0 as *mut Context);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let mut dpix = 96u32;
            let mut dpiy = 96u32;
            // 进程已是 PER_MONITOR_AWARE_V2，这里拿到的是该屏的实际 DPI；失败就退回 96。
            let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpix, &mut dpiy) };
            ctx.monitors.push(Monitor {
                left: info.rcMonitor.left,
                top: info.rcMonitor.top,
                right: info.rcMonitor.right,
                bottom: info.rcMonitor.bottom,
                dpi: dpix.max(48),
            });
        }
        windows::core::BOOL(1)
    }

    let mut ctx = Context { monitors: Vec::new() };
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_callback),
            LPARAM(&mut ctx as *mut Context as isize),
        );
    }
    Ok(ctx.monitors)
}

/// 取 hwnd 当前所在显示器：多屏同 DPI 时按 DPI 猜会选错屏，必须用窗口位置。
pub fn monitor_for_window(hwnd: HWND) -> Option<Monitor> {
    let handle = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if handle.0.is_null() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(handle, &mut info) }.as_bool() {
        return None;
    }
    let mut dpix = 96u32;
    let mut dpiy = 96u32;
    let _ = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpix, &mut dpiy) };
    Some(Monitor {
        left: info.rcMonitor.left,
        top: info.rcMonitor.top,
        right: info.rcMonitor.right,
        bottom: info.rcMonitor.bottom,
        dpi: dpix.max(48),
    })
}

/// 必须在任何窗口创建之前调用。
pub fn enable_per_monitor_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// 创建一个透明分层浮层窗口。窗口内容靠 UpdateLayeredWindow 提供。
pub fn create_overlay_window(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    proc: WNDPROC,
) -> OverlayResult<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("AstraBarOverlay");
        // 资源 ID 1 = assets/astrabar.rc 里的主图标；窗口类共享同一 HICON，不必逐窗加载。
        let app_icon = LoadIconW(Some(hinstance.into()), PCWSTR(1usize as *const u16)).ok();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: proc,
            hInstance: hinstance.into(),
            hIcon: app_icon.unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class_name,
            hIconSm: app_icon.unwrap_or_default(),
            ..Default::default()
        };
        // 同一个进程重复注册返回 0，忽略即可。
        let _ = RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            class_name,
            w!(""),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        Ok(hwnd)
    }
}

/// 设置窗口：普通（非分层、非置顶）窗口，带 WS_EX_APPWINDOW，
/// 所以任务栏有图标、Alt+Tab 能切换。主程序 Dock/胶囊仍是不进 Alt+Tab 的工具窗。


/// Dock 宽度跟随图标数量变化时，同时改尺寸和水平位置（保持居中）。
pub fn place_overlay(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) {
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, width, height, SWP_NOACTIVATE);
    }
}

/// 圆角矩形命中测试，给 WM_NCHITTEST 兜底。
pub fn inside_rounded_rect(x: i32, y: i32, width: i32, height: i32, radius: i32) -> bool {
    if radius <= 0 || x < 0 || y < 0 || x > width || y > height {
        return x >= 0 && y >= 0 && x <= width && y <= height;
    }
    let cx = x.clamp(radius, width - radius);
    let cy = y.clamp(radius, height - radius);
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= radius * radius
}

/// 吸顶胶囊命中测试：顶边铺满、两肩内凹、底部圆角。
/// 上半段两侧按肩线内收（用贝塞尔近似），下半段按圆角矩形。
pub fn inside_sticky_capsule(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    shoulder_w: i32,
    shoulder_h: i32,
    bottom_r: i32,
) -> bool {
    if x < 0 || y < 0 || x > width || y > height {
        return false;
    }
    let sw = shoulder_w.min(width / 3).max(1);
    let sh = shoulder_h.min(height / 3).max(1);
    let br = bottom_r.min((height - sh) / 2).max(1);

    // 肩部：从顶边全宽线性收窄到主体宽度（够用的近似，误差在 2px 内）。
    if y < sh {
        let inset = sw as f32 * (1.0 - y as f32 / sh as f32);
        return (x as f32) >= inset && (x as f32) <= width as f32 - inset;
    }
    // 主体：两侧到肩宽为止，底部两角圆角。
    if x < sw || x > width - sw {
        return false;
    }
    if y > height - br {
        let cx = x.clamp(sw + br, width - sw - br);
        let cy = height - br;
        let dx = x - cx;
        let dy = y - cy;
        return dx * dx + dy * dy <= br * br;
    }
    true
}

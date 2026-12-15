//! 通用窗口尺寸工具：按「内容测量值」设置窗口客户区高度，宽度保持不变。
//!
//! 高度完全由网页侧实测的内容高度驱动（见 set_client_height_from_content）：
//! 不做任何基于 DPI 的推算，比例用「当前窗口实际客户区高度 / 当前视口 CSS 高度」
//! 现场求得，因此 100% / 125% / 150% 缩放下都能精确贴合内容。

use dioxus::desktop::tao::platform::windows::WindowExtWindows;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

use std::sync::atomic::{AtomicI32, Ordering};

static LAST_H: AtomicI32 = AtomicI32::new(0);

/// 当前窗口客户区的物理像素高度。
pub fn client_height_px() -> i32 {
    let raw = dioxus::desktop::window().hwnd();
    if raw == 0 {
        return 0;
    }
    let hwnd = HWND(raw as *mut std::ffi::c_void);
    let mut cr = RECT::default();
    unsafe {
        if GetClientRect(hwnd, &mut cr).is_err() {
            return 0;
        }
    }
    cr.bottom - cr.top
}

/// 依据内容测量值调整窗口高度。
/// - `content_h`：网页侧实测的内容自然高度（CSS 像素）。
/// - `viewport_h`：网页侧当前视口高度（CSS 像素），用于与 `client_height_px()` 求缩放比例。
///
/// 目标物理高度 = content_h × (当前客户区物理高度 / viewport_h)，与上次相差小于
/// 4px 时忽略，避免抖动。宽度与左上角位置始终保持不变。
pub fn set_client_height_from_content(content_h: f64, viewport_h: f64) {
    if !content_h.is_finite() || content_h <= 0.0 || !viewport_h.is_finite() || viewport_h <= 0.0 {
        return;
    }
    let phys_client = client_height_px();
    if phys_client <= 0 {
        return;
    }
    let scale = phys_client as f64 / viewport_h;
    let want_client = (content_h * scale).round() as i32;
    let last = LAST_H.load(Ordering::Relaxed);
    if (want_client - last).abs() < 4 {
        return;
    }
    LAST_H.store(want_client, Ordering::Relaxed);

    let raw = dioxus::desktop::window().hwnd();
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut std::ffi::c_void);
    unsafe {
        let mut wr = RECT::default();
        let mut cr = RECT::default();
        if GetWindowRect(hwnd, &mut wr).is_err() || GetClientRect(hwnd, &mut cr).is_err() {
            return;
        }
        // 外框与客户的高度差即自绘窗口边框，需加回去才是 SetWindowPos 要的外框高度。
        let frame = (wr.bottom - wr.top) - (cr.bottom - cr.top);
        let want_outer = want_client + frame;
        let _ = SetWindowPos(
            hwnd,
            None,
            wr.left,
            wr.top,
            wr.right - wr.left,
            want_outer,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

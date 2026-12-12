//! @file       workerw.rs
//! @role       天气窗口嵌入桌面层（WorkerW）
//! @functions
//!   - find_workerw()                   找真正承载桌面图标的 WorkerW（必要时请求 Explorer 创建）
//!   - attach_to_workerw(child)         把天气窗 SetParent 到桌面层
//!   - icon_host() -> Option<HWND>      (private) 直接托管 SHELLDLL_DefView 的顶层窗
//!   - is_attached(child)               校验父窗口是否已是桌面层
//! @depends    windows-rs
//! @state      兼容 DefView 挂在 WorkerW 或 Progman 两种桌面结构

// 挂载在天气部件绘制后调用；探测逻辑已有单测覆盖解析路径。
#![allow(dead_code)]

use windows::core::w;
use windows::Win32::Foundation::{LPARAM, HWND, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetAncestor, GetClassNameW, SendMessageTimeoutW,
    SetParent, GA_PARENT, SMTO_ABORTIFHUNG,
};

/// 当前窗口结构里，真正托管 SHELLDLL_DefView（桌面图标）的顶层窗口。
/// 实测本机是 WorkerW 而非 Progman，不能假定固定层级。
fn icon_host() -> Option<HWND> {
    let mut list: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect_top_cb),
            LPARAM(&mut list as *mut Vec<HWND> as isize),
        );
    }
    list.into_iter().find(|h| unsafe { defview_child(*h) })
}

unsafe extern "system" fn collect_top_cb(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    let list = &mut *(lparam.0 as *mut Vec<HWND>);
    list.push(hwnd);
    windows::core::BOOL(1)
}

/// 找到可用于嵌桌面的 WorkerW。
///
/// 关键（实测踩坑）：若 DefView 挂在 WorkerW 下，必须挂到**同一个 WorkerW**
/// 并 SetWindowPos(HWND_BOTTOM)。挂到它后面的 WorkerW 会被宿主 WorkerW 的
/// 壁纸层整块盖住——层级自检全过但屏幕上什么都看不见。
/// 只有 DefView 挂在 Progman 下时，才需要取 Progman 之后新建的 WorkerW。
pub unsafe fn find_workerw() -> Option<HWND> {
    if let Some(host) = icon_host() {
        if is_workerw(host) {
            return Some(host);
        }
    }

    // 本机实测：DefView 挂在 Progman 下，且 Progman 之后没有 WorkerW。
    // 0x052C 让 Explorer 生成承载桌面层的新 WorkerW；生成后再取图标宿主。
    if let Ok(progman) = FindWindowW(w!("Progman"), None) {
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
        if let Some(host) = icon_host() {
            // 挂到 DefView 宿主本身并沉底；挂到它后面的空 WorkerW 会被整块盖住。
            return Some(host);
        }

        // Explorer 未响应时仍可挂 Progman：它是壁纸/图标的父层。
        let mut list: Vec<HWND> = Vec::new();
        let _ = EnumWindows(
            Some(collect_top_cb),
            LPARAM(&mut list as *mut Vec<HWND> as isize),
        );
        for h in list {
            if is_workerw(h) {
                return Some(h);
            }
        }
        return Some(progman);
    }
    None
}

unsafe fn is_workerw(hwnd: HWND) -> bool {
    let mut cls = [0u16; 64];
    GetClassNameW(hwnd, &mut cls);
    String::from_utf16_lossy(&cls).starts_with("WorkerW")
}

/// 顶层窗口是否直接托管 SHELLDLL_DefView（桌面图标层）。
pub unsafe fn defview_child(top: HWND) -> bool {
    let def = FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), None);
    matches!(def, Ok(h) if !h.0.is_null())
}

/// 把天气窗挂到 WorkerW。成功返回 true。
pub unsafe fn attach_to_workerw(child: HWND) -> bool {
    let Some(worker) = find_workerw() else { return false; };
    SetParent(child, Some(worker)).is_ok()
}

#[allow(dead_code)]
pub unsafe fn is_attached(child: HWND) -> bool {
    let parent = unsafe { GetAncestor(child, GA_PARENT) };
    if parent.0.is_null() { return false; }
    let worker = unsafe { find_workerw() };
    match worker {
        Some(w) => w.0 == parent.0,
        None => false,
    }
}

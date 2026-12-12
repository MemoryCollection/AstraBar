//! 胶囊是 WS_EX_NOACTIVATE 浮层，鼠标滚轮按 Win32 规则发给焦点窗口，
//! 而不是光标下的胶囊窗口——结果是展开面板里的滚轮完全没反应。
//! 这里用 WH_MOUSE_LL 在滚轮经过时判断光标是否落在胶囊矩形内，
//! 只把这一条消息转发给胶囊，吞掉它避免连带滚动下面的应用。
//!
//! 回调跑在安装钩子所在线程（UI 线程），只做矩形判断 + PostMessage，绝不碰 UI 状态。

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetWindowRect, MSLLHOOKSTRUCT, PostMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, HHOOK, WH_MOUSE_LL,
};

const WM_MOUSEWHEEL: usize = 0x020A;
/// 转发到胶囊窗口的自定义消息；wparam 与 WM_MOUSEWHEEL 同编码，lparam 是屏幕坐标。
pub const WM_CAPSULE_WHEEL: u32 = 0x8000 + 4;

thread_local! {
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

struct HookState {
    target: HWND,
    /// 只有胶囊处于「展开且当前模块可滚动」时才为 true，其余时刻放行滚轮。
    enabled: Arc<AtomicBool>,
}

pub struct MouseWheelHook {
    hook: HHOOK,
}

impl MouseWheelHook {
    pub fn install(target: HWND, enabled: Arc<AtomicBool>) -> Result<Self, String> {
        let hinstance = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
        let hook = unsafe {
            SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), Some(hinstance.into()), 0)
                .map_err(|e| e.to_string())?
        };
        STATE.with(|cell| {
            *cell.borrow_mut() = Some(HookState { target, enabled });
        });
        Ok(Self { hook })
    }
}

impl Drop for MouseWheelHook {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWindowsHookEx(self.hook);
        }
        STATE.with(|cell| *cell.borrow_mut() = None);
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && wparam.0 == WM_MOUSEWHEEL {
        let handled = STATE.with(|cell| {
            let binding = cell.borrow();
            let Some(state) = binding.as_ref() else {
                return false;
            };
            if !state.enabled.load(Ordering::Relaxed) {
                return false;
            }
            let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(state.target, &mut rect) }.is_err() {
                return false;
            }
            if info.pt.x < rect.left
                || info.pt.x >= rect.right
                || info.pt.y < rect.top
                || info.pt.y >= rect.bottom
            {
                return false;
            }
            let delta = (info.mouseData >> 16) as i16;
            let wp = WPARAM(((delta as u16 as u32) << 16) as usize);
            let lp = LPARAM(
                (((info.pt.y as u16 as u32) << 16) | info.pt.x as u16 as u32) as i32 as isize,
            );
            let _ = unsafe { PostMessageW(Some(state.target), WM_CAPSULE_WHEEL, wp, lp) };
            true
        });
        if handled {
            return LRESULT(1);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

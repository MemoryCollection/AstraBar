//! 接管 Win 键：单独点一下 Win 弹 AstraBar 开始菜单，Win+E/R/L 等组合键照常交给系统。
//!
//! 移植自 Orbit-C# 的 WinKeyHook，核心是**按下/抬起必须配平**：
//!   · 只吞按下：系统没见过 Win，Win+E 变成裸 E；
//!   · 只吞抬起：系统以为 Win 一直按着，之后打字全带 Win 修饰（卡键）；
//!   · 补了按下却没补抬起：同样卡键，而且松手也解不开。
//! 账本只有两栏：物理 Win 是否按着、是否替系统补过一次按下。任何路径结束时都能配平。
//!
//! 低级钩子回调跑在安装它的线程（UI 线程）上，状态用 thread_local 持有；
//! 回调里绝不碰 UI，只 PostMessage 给开始菜单窗口。

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, KBDLLHOOKSTRUCT, KBDLLHOOKSTRUCT_FLAGS, PostMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, HHOOK,
};

const VK_LWIN: u32 = 0x5B;
const VK_RWIN: u32 = 0x5C;
const LLKHF_EXTENDED: u32 = 0x01;
const LLKHF_INJECTED: u32 = 0x10;
/// 注入事件上的记号，便于将来排查日志；也让钩子能识别自己注入的事件。
const MARKER: usize = 0x0B17;
/// 补发的 Win 按下挂超过这个时间就主动松开，避免锁屏/UAC 换桌面吞掉物理抬起。
const INJECTED_TIMEOUT_MS: u64 = 5000;

struct HookState {
    target: HWND,
    toggle_msg: u32,
    enabled: Arc<AtomicBool>,
    /// 物理 Win 正按着（系统不知道）。
    win_down: bool,
    /// 已经替系统补过一次 Win 按下，抬起时必须补回去。
    injected_down: bool,
    win_vk: u32,
    injected_at: u64,
    /// 看门狗已替这次按下收尾，迟到的物理抬起只吞掉、不再弹菜单。
    released_by_watchdog: bool,
}

thread_local! {
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

/// 低级键盘钩子。必须一直持有到进程退出；Drop 时会补发欠系统的 Win 抬起。
pub struct WinKeyHook {
    hook: HHOOK,
}

impl WinKeyHook {
    /// `toggle_msg` 由调用方定义（WM_APP+n），回调 PostMessage 给 target 切换开始菜单。
    pub fn install(
        target: HWND,
        toggle_msg: u32,
        enabled: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let hinstance = unsafe { GetModuleHandleW(None) }
            .map_err(|e| e.to_string())?;
        let hook = unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), Some(hinstance.into()), 0)
                .map_err(|e| e.to_string())?
        };
        STATE.with(|cell| {
            *cell.borrow_mut() = Some(HookState {
                target,
                enabled,
                toggle_msg,
                win_down: false,
                injected_down: false,
                win_vk: VK_LWIN,
                injected_at: 0,
                released_by_watchdog: false,
            });
        });
        Ok(Self { hook })
    }

    /// 设置项「接管 Win 键」关闭时调用：立刻松开可能欠着的注入按下。
    pub fn set_enabled(&mut self, enabled: bool) {
        STATE.with(|cell| {
            let mut guard = cell.borrow_mut();
            let Some(state) = guard.as_mut() else { return };
            state.enabled.store(enabled, Ordering::Relaxed);
            if !enabled && state.injected_down {
                state.injected_down = false;
                state.win_down = false;
                send_vk(state.win_vk, true);
            }
        });
    }
}

impl Drop for WinKeyHook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWindowsHookEx(self.hook) };
        // 钩子一撤，系统就再也收不到那次抬起了；现在补上，否则键盘会一直带 Win 修饰。
        STATE.with(|cell| {
            let mut guard = cell.borrow_mut();
            if let Some(state) = guard.as_mut() {
                if state.injected_down {
                    state.injected_down = false;
                    send_vk(state.win_vk, true);
                }
                state.win_down = false;
            }
        });
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 {
        return unsafe { CallNextHookEx(None, code, wparam, lparam) };
    }
    // 钩子跑在输入管线里，任何 panic 都会带走整个进程；这里不做会 panic 的操作。
    handle(code, wparam, lparam)
        .unwrap_or_else(|| unsafe { CallNextHookEx(None, code, wparam, lparam) })
}

/// None 表示放行；Some(LRESULT(1)) 表示吞掉。
fn handle(_code: i32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let message = wparam.0 as u32;
    let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
    let up = message == WM_KEYUP || message == WM_SYSKEYUP;
    if !down && !up {
        return None;
    }

    // 自己注入的事件一律放行，否则重放会自己吞自己变成无限套娃。
    if KBDLLHOOKSTRUCT_FLAGS(info.flags.0).contains(KBDLLHOOKSTRUCT_FLAGS(LLKHF_INJECTED)) {
        return None;
    }

    STATE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some(state) = guard.as_mut() else { return None };

        if !state.enabled.load(Ordering::Relaxed) {
            return None;
        }

        // 看门狗：组合键的注入按下挂太久（锁屏/UAC 换桌面丢了物理抬起），主动配平。
        if state.injected_down && state.win_down && millis() - state.injected_at > INJECTED_TIMEOUT_MS {
            state.injected_down = false;
            state.released_by_watchdog = true;
            send_vk(state.win_vk, true);
        }

        if info.vkCode == VK_LWIN || info.vkCode == VK_RWIN {
            return handle_win_key(state, info, down);
        }

        // 防御：不该出现「补过按下却没见过物理按下」，真撞上先解掉，宁可不做组合键。
        if state.injected_down && !state.win_down {
            state.injected_down = false;
            send_vk(state.win_vk, true);
        }

        // Win 按着时的第一个其他键：把 Win 修饰补给系统，再重放这一下。
        // 注入事件排在当前事件之后处理，所以只补 Win 按下救不了这第一个键。
        if state.win_down && down && !state.injected_down {
            // 钩子回调在输入热路径，未开诊断时连 format! 的分配都省掉。
            if crate::diag::enabled() {
                crate::diag::log(
                    "winkey",
                    format!("combo: inject Win down + replay vk={} scan={}", info.vkCode, info.scanCode),
                );
            }
            state.injected_down = true;
            state.injected_at = millis();
            send_vk(state.win_vk, false);
            send_key(info, true);
            return Some(LRESULT(1));
        }
        None
    })
}

fn handle_win_key(state: &mut HookState, info: &KBDLLHOOKSTRUCT, down: bool) -> Option<LRESULT> {
    if crate::diag::enabled() {
        crate::diag::log(
            "winkey",
            format!(
                "vk={} down={} win_down={} injected={} watchdog={}",
                info.vkCode, down, state.win_down, state.injected_down, state.released_by_watchdog
            ),
        );
    }
    if down {
        // 按住时的自动重复也吞掉，否则系统会收到一串没有配对的按下。
        if !state.win_down {
            state.win_down = true;
            state.win_vk = info.vkCode;
            state.released_by_watchdog = false;
        }
        return Some(LRESULT(1));
    }

    if !state.win_down {
        // 没见过按下就来的抬起：钩子装上之前 Win 已按着（例如程序刚启动）。
        // 必须放行，让系统靠这一下把状态清干净；吞掉才是真的卡键。
        return None;
    }
    state.win_down = false;
    let vk = state.win_vk;

    if state.injected_down {
        // 这一轮是组合键：把替系统补的那次按下配平，不弹菜单。
        state.injected_down = false;
        send_vk(vk, true);
        return Some(LRESULT(1));
    }
    if state.released_by_watchdog {
        state.released_by_watchdog = false;
        return Some(LRESULT(1));
    }

    // 单独点了一下 Win：交给 UI 线程弹菜单，回调里不碰窗口状态。
    let _ = unsafe { PostMessageW(Some(state.target), state.toggle_msg, WPARAM(0), LPARAM(0)) };
    Some(LRESULT(1))
}

fn millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn send_vk(vk: u32, key_up: bool) {
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk as u16),
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS(if key_up { KEYEVENTF_KEYUP.0 } else { 0 }),
                time: 0,
                dwExtraInfo: MARKER,
            },
        },
    };
    let _ = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
}

/// 重放一个物理按键，保留扩展键标志（方向键/小键盘靠它区分）。
fn send_key(info: &KBDLLHOOKSTRUCT, key_down: bool) {
    let mut flags = if key_down { 0 } else { KEYEVENTF_KEYUP.0 };
    if info.flags.0 & LLKHF_EXTENDED != 0 {
        flags |= KEYEVENTF_EXTENDEDKEY.0;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(info.vkCode as u16),
                wScan: info.scanCode as u16,
                dwFlags: KEYBD_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: MARKER,
            },
        },
    };
    let _ = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
}

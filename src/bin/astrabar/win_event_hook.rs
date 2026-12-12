//! @file       win_event_hook.rs
//! @role       窗口事件钩子：把「运行程序列表/前台指示点」从 200ms 轮询改成事件驱动
//! @functions
//!   - install(target)   装一组 WinEvent 钩子（前台/显示/隐藏/销毁/改名/cloaked）
//!   - uninstall(hooks)  退出时摘钩
//!   - take_windows_dirty / take_foreground_dirty  UI 线程取走置脏标志
//!   - WM_APP_REFRESH    钩子回调投递给 Dock 窗口的消息，wndproc 收到即走 refresh_data
//! @depends    windows-rs (user32 SetWinEventHook)
//! @state      事件驱动窗口跟踪
//!
//! 设计约束：
//! - 回调跑在 UI 线程（OUTOFCONTEXT 经消息泵派发），必须零耗时：只做
//!   `idObject/idChild` 过滤 + 原子置位 + 一次 PostMessage，绝不查窗口属性。
//! - 事件范围刻意避开 EVENT_OBJECT_LOCATIONCHANGE(0x800B)——拖动窗口时它
//!   每像素都发，会把消息泵灌满。
//! - 事件只是「触发器」：错过也不丢正确性，refresh_data 里有 ≥1s 的兜底全扫。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT,
};
// SetWinEventHook 所在模块：windows-rs 的 Accessibility feature（仅引用类型，无运行时依赖）。
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};

/// 钩子置脏后投给 Dock 窗口：wndproc 收到按 TIMER_DATA 同路径处理。
/// 自定义消息区段 WM_APP+1..4 已被占用（开始菜单/邮件选择/复制/滚轮），顺延 +5。
pub const WM_APP_REFRESH: u32 = 0x8000 + 5;

/// OBJID_WINDOW = 0x00000000（winuser.h 宏，windows-rs 无对应常量，字面量代替）。
const OBJID_WINDOW: i32 = 0;

static WINDOWS_DIRTY: AtomicBool = AtomicBool::new(false);
static FOREGROUND_DIRTY: AtomicBool = AtomicBool::new(false);
static TARGET_HWND: AtomicUsize = AtomicUsize::new(0);

/// 装钩子。`target` 是 refresh_data 所在的 Dock 窗口（TIMER_DATA 的宿主）。
/// 任一钩子失败都算整体失败（缺前台事件会导致指示点只能靠 1s 兜底刷新）。
pub fn install(target: HWND) -> Result<Vec<HWINEVENTHOOK>, String> {
    TARGET_HWND.store(target.0 as usize, Ordering::Relaxed);

    // (event_min, event_max)：0x8001..=0x800A 覆盖销毁/显示/隐藏/父子变化/重排，
    // 止步于 LOCATIONCHANGE(0x800B) 之前；改名与 cloaked 单独开钩。
    let ranges: [(u32, u32); 3] = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (0x8001, 0x800A),
        (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_CLOAKED),
    ];
    let mut hooks = Vec::with_capacity(ranges.len());
    for (min, max) in ranges {
        let hook = unsafe {
            SetWinEventHook(
                min,
                max,
                None,
                Some(win_event_proc),
                0, // 全部进程
                0, // 全部线程
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_invalid() {
            for h in &hooks {
                unsafe { let _ = UnhookWinEvent(*h); }
            }
            return Err(format!("SetWinEventHook({min:#x}..{max:#x}) failed"));
        }
        hooks.push(hook);
    }
    Ok(hooks)
}

pub fn uninstall(hooks: &[HWINEVENTHOOK]) {
    for hook in hooks {
        unsafe { let _ = UnhookWinEvent(*hook); }
    }
    TARGET_HWND.store(0, Ordering::Relaxed);
}

/// 取走「运行程序列表可能变了」标志（钩子只置位，这里消费后清零）。
pub fn take_windows_dirty() -> bool {
    WINDOWS_DIRTY.swap(false, Ordering::Relaxed)
}

/// 取走「前台窗口可能变了」标志。
pub fn take_foreground_dirty() -> bool {
    FOREGROUND_DIRTY.swap(false, Ordering::Relaxed)
}

/// 事件过滤 + 置脏 + 触发。热路径约定：只允许这几行。
unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // 只关心顶层窗口对象；控件级事件（idObject != 0）直接丢弃。
    if id_object != OBJID_WINDOW || id_child != 0 {
        return;
    }
    match event {
        EVENT_SYSTEM_FOREGROUND => FOREGROUND_DIRTY.store(true, Ordering::Relaxed),
        EVENT_OBJECT_DESTROY
        | EVENT_OBJECT_SHOW
        | EVENT_OBJECT_HIDE
        | EVENT_OBJECT_NAMECHANGE
        | EVENT_OBJECT_CLOAKED => WINDOWS_DIRTY.store(true, Ordering::Relaxed),
        // 0x8001..=0x800A 区间里其余事件（父子变化/重排等）也视作列表可能变化。
        _ => WINDOWS_DIRTY.store(true, Ordering::Relaxed),
    }
    let target = TARGET_HWND.load(Ordering::Relaxed);
    if target != 0 {
        let _ = PostMessageW(
            Some(HWND(target as *mut core::ffi::c_void)),
            WM_APP_REFRESH,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

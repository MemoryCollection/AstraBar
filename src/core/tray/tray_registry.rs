//! @file       tray_registry.rs
//! @role       从真 Explorer 托盘读注册权威值（回调消息号 / 协议版本 / UID）
//! @functions
//!   - Authority       一条 TRAYDATA 摘要（hwnd/uid/msg/ver/exe/tip）
//!   - lookup(hwnd,uid) 按 hwnd+uid 找权威注册信息
//!   - find_wechat()    按 exe/tip 找微信的权威注册信息
//!   - read_all()       枚举真 Explorer ToolbarWindow32 的全部图标
//! @depends    windows-rs
//! @state      对齐 Orbit-C# TrayRegistry：假宿主收到的 SHELLTRAYDATA 在 MODIFY 帧
//!             uCallbackMessage/uVersion 可能是 0（尤其微信闪烁），直接发会投到 WM_NULL；
//!             Explorer 的 TRAYDATA 里始终保存着注册时的真值。

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_OPERATION,
    PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, SendMessageW,
};

/// 一条图标注册的权威信息。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Authority {
    pub hwnd: usize,
    pub uid: u32,
    pub msg: u32,
    pub ver: u32,
    pub exe: String,
    pub tip: String,
}

const TB_GETBUTTON: u32 = 0x0417;
const TB_BUTTONCOUNT: u32 = 0x0418;

use super::tray_layout::{self, TrayLayout};

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn usize_at(b: &[u8], off: usize) -> Option<usize> {
    if std::mem::size_of::<usize>() == 8 {
        let s = b.get(off..off + 8)?;
        Some(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]) as usize)
    } else {
        u32_at(b, off).map(|v| v as usize)
    }
}

fn wstr_at(b: &[u8], off: usize, max_chars: usize) -> String {
    let mut out = Vec::with_capacity(max_chars);
    for i in 0..max_chars {
        let Some(v) = u32_at(b, off + i * 2) else { break };
        let c = (v & 0xffff) as u16;
        if c == 0 { break; }
        out.push(c);
    }
    String::from_utf16_lossy(&out)
}

/// 找到真 Explorer 的托盘工具栏（按 PID 排除本进程假宿主）。
fn real_tray_toolbar() -> Option<HWND> {
    let me = unsafe { GetCurrentProcessId() };
    let mut cur: Option<HWND> = None;
    for _ in 0..16 {
        let tray = unsafe { FindWindowExW(None, cur, w!("Shell_TrayWnd"), None).ok()? };
        cur = Some(tray);

        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(tray, Some(&mut pid)); }
        if pid == 0 || pid == me { continue; }

        let notify = unsafe {
            FindWindowExW(Some(tray), None, w!("TrayNotifyWnd"), None).ok()?
        };
        let pager = unsafe {
            FindWindowExW(Some(notify), None, w!("SysPager"), None).ok()
        };
        let tb = match pager {
            Some(p) => unsafe {
                FindWindowExW(Some(p), None, w!("ToolbarWindow32"), None).ok()
            },
            None => None,
        };
        let tb = match tb {
            Some(h) => h,
            None => unsafe {
                FindWindowExW(Some(notify), None, w!("ToolbarWindow32"), None).ok()?
            },
        };
        if tb.0.is_null() { continue; }
        return Some(tb);
    }
    None
}

// ---------------------------------------------------------------------------
// 跨进程读缓存。
// send_click / send_hover 原本每次交互都走一遍 OpenProcess + VirtualAllocEx +
// TB_GETBUTTON + ReadProcessMemory（已证实热点）。这里按 TTL + IconTable generation
// 双重失效缓存：静止期交互零跨进程读；图标增删时由 generation 立即触发重读。
// ---------------------------------------------------------------------------
const CACHE_TTL: Duration = Duration::from_millis(1500);
/// generation 变化后允许重读的最小间隔，避免图标闪烁（每秒多次 apply）打穿缓存。
const GEN_REFRESH_GAP: Duration = Duration::from_millis(300);
/// 读失败（空结果）时保留旧值复用的降级 TTL——比正常 TTL 短，
/// 尽快重试真实读取，又不至于每次点击都打到失败的跨进程读上。
const DEGRADED_TTL: Duration = Duration::from_millis(400);

struct Cache {
    data: Vec<Authority>,
    generation: u64,
    at: Instant,
    valid: bool,
    /// 当前缓存内容来自「读失败时保留的旧值」，用短 TTL。
    degraded: bool,
}

static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();

fn cache() -> &'static Mutex<Cache> {
    CACHE.get_or_init(|| {
        Mutex::new(Cache {
            data: Vec::new(),
            generation: 0,
            at: Instant::now(),
            valid: false,
            degraded: false,
        })
    })
}

/// 带 generation 的读路径。generation 传 `IconTable::generation()`：
/// 图标增删/闪烁会 bump，缓存据此在最短间隔后重读权威值。
pub fn read_all_with_generation(generation: u64) -> Vec<Authority> {
    cached(Some(generation))
}

/// 不关心 generation 的调用方（启动枚举、lookup、find_wechat）走 TTL 缓存。
pub fn read_all() -> Vec<Authority> {
    cached(None)
}

/// 显式作废缓存（托盘宿主重启、注册表结构切换时调用）。
pub fn invalidate() {
    if let Ok(mut guard) = cache().lock() {
        guard.valid = false;
    }
}

fn cached(generation: Option<u64>) -> Vec<Authority> {
    let now = Instant::now();
    {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if guard.valid {
            let age = now.saturating_duration_since(guard.at);
            // 降级缓存（读失败保留的旧值）只服务很短一段时间，尽快重试真实读取。
            let ttl = if guard.degraded { DEGRADED_TTL } else { CACHE_TTL };
            let generation_changed = generation
                .is_some_and(|g| g != guard.generation)
                && age >= GEN_REFRESH_GAP;
            if age < ttl && !generation_changed {
                return guard.data.clone();
            }
        }
    }
    let data = read_all_uncached();
    let keep = {
        let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        let (keep, degraded) = resolve_cache(&guard.data, data);
        *guard = Cache {
            generation: generation.unwrap_or(guard.generation),
            data: keep.clone(),
            at: Instant::now(),
            valid: true,
            degraded,
        };
        keep
    };
    keep
}

/// 决定一次重读之后缓存里该放什么。
///
/// 跨进程读失败（返回空表）与「托盘真的没有图标」无法区分，而 Explorer
/// 重启 / 权限抖动时的瞬时失败并不罕见。规则：
/// - 读到空但上一份缓存非空 → 保留旧值并标记降级（短 TTL，尽快重试）；
///   权威值过期最坏的后果是把消息投给已死的窗口（SendNotifyMessage 静默失败），
///   比把缓存里的回调消息号整段丢掉更可预期。
/// - 其余情况（读到数据 / 两代都空）→ 用新结果，视为正常。
fn resolve_cache(old: &[Authority], fresh: Vec<Authority>) -> (Vec<Authority>, bool) {
    if fresh.is_empty() && !old.is_empty() {
        (old.to_vec(), true)
    } else {
        (fresh, false)
    }
}

/// 真正跨进程枚举真 Explorer 托盘的全部图标注册信息；读不到时返回空表（降级）。
fn read_all_uncached() -> Vec<Authority> {
    let Some(tb) = real_tray_toolbar() else {
        crate::core::support::debug("tray_registry: real_tray_toolbar not found, degrade to empty");
        return Vec::new();
    };

    let mut tb_pid = 0u32;
    unsafe { GetWindowThreadProcessId(tb, Some(&mut tb_pid)); }
    if tb_pid == 0 {
        crate::core::support::debug("tray_registry: toolbar pid=0, degrade to empty");
        return Vec::new();
    }

    // 先探测 Explorer 位数选布局，未验证布局（32 位 Explorer）降级返回空，
    // 绝不硬猜偏移读远端内存。
    let Some(l) = tray_layout::for_process(tb_pid) else {
        crate::core::support::debug("tray_registry: no verified layout for explorer pid, degrade to empty");
        return Vec::new();
    };
    read_all_with_layout(tb, tb_pid, l)
}

/// 按给定布局读权威值（layout 探测与实际读取分离，便于复用与测试）。
fn read_all_with_layout(tb: windows::Win32::Foundation::HWND, tb_pid: u32, l: &TrayLayout) -> Vec<Authority> {
    unsafe {
        let Ok(process) = OpenProcess(
            PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            tb_pid,
        ) else { return Vec::new(); };
        struct HandleGuard(HANDLE);
        impl Drop for HandleGuard {
            fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
        }
        let _process_guard = HandleGuard(process);

        let count = SendMessageW(tb, TB_BUTTONCOUNT, None, None).0;
        if count <= 0 { return Vec::new(); }

        let buf = VirtualAllocEx(
            process,
            None,
            l.traydata_size.max(l.tbbutton_size),
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        );
        if buf.is_null() { return Vec::new(); }
        struct MemGuard { process: HANDLE, ptr: *mut c_void }
        impl Drop for MemGuard {
            fn drop(&mut self) {
                unsafe { let _ = VirtualFreeEx(self.process, self.ptr, 0, MEM_RELEASE); }
            }
        }
        let _mem_guard = MemGuard { process, ptr: buf };

        let mut out = Vec::new();
        let mut button = vec![0u8; l.tbbutton_size];
        let mut data = vec![0u8; l.traydata_size];
        for i in 0..count {
            let _ = SendMessageW(
                tb,
                TB_GETBUTTON,
                Some(WPARAM(i as usize)),
                Some(LPARAM(buf as isize)),
            );
            if ReadProcessMemory(
                process, buf as *const c_void, button.as_mut_ptr() as *mut c_void,
                button.len(), None,
            ).is_err() { continue; }
            let Some(dw) = usize_at(&button, l.tbbutton_dwdata) else { continue };
            if dw == 0 { continue; }
            if ReadProcessMemory(
                process, dw as *const c_void, data.as_mut_ptr() as *mut c_void,
                data.len(), None,
            ).is_err() { continue; }
            let Some(hwnd) = usize_at(&data, l.off_hwnd) else { continue };
            if hwnd == 0 { continue; }
            out.push(Authority {
                hwnd,
                uid: u32_at(&data, l.off_uid).unwrap_or(0),
                msg: u32_at(&data, l.off_callback).unwrap_or(0),
                ver: u32_at(&data, l.off_version).unwrap_or(0),
                exe: wstr_at(&data, l.off_exe, l.exe_chars).to_ascii_lowercase(),
                tip: wstr_at(&data, l.off_tip, l.tip_chars),
            });
        }
        out
    }
}

/// 按 hwnd+uid 找权威注册信息；找不到返回 None。
pub fn lookup(hwnd: usize, uid: u32) -> Option<Authority> {
    read_all().into_iter().find(|e| e.hwnd == hwnd && e.uid == uid)
}

/// 找微信的权威注册信息（路径/提示文字判断）。
pub fn find_wechat() -> Option<Authority> {
    read_all().into_iter().find(|e| {
        e.exe.contains("weixin") || e.exe.contains("wechat") || e.tip.contains("微信")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn authority(hwnd: usize) -> Authority {
        Authority { hwnd, uid: 1, msg: 0x8001, ver: 4, exe: "a.exe".into(), tip: String::new() }
    }

    #[test]
    fn empty_read_keeps_previous_and_marks_degraded() {
        // 读失败（空结果）但之前有数据：保留旧值，标记降级走短 TTL。
        let (data, degraded) = resolve_cache(&[authority(1), authority(2)], Vec::new());
        assert!(degraded);
        assert_eq!(data.len(), 2);
    }

    #[test]
    fn fresh_read_replaces_and_clears_degraded() {
        let old = [authority(1)];
        let (data, degraded) = resolve_cache(&old, vec![authority(9)]);
        assert!(!degraded, "读到数据就不是降级");
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].hwnd, 9);

        // 两代都空（托盘真的没有图标）：用空结果，不是降级。
        let (data, degraded) = resolve_cache(&[], Vec::new());
        assert!(!degraded);
        assert!(data.is_empty());
    }
}

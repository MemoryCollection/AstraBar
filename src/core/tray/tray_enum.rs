//! @file       tray_enum.rs
//! @role       只读托盘图标枚举：从 Explorer 通知区工具栏挖 TRAYDATA
//! @functions
//!   - TrayApp                          一个系统托盘程序（身份/PID/exe/tip/回调/像素）
//!   - enumerate(icon_size)             只读枚举 Explorer 托盘按钮（任务栏隐藏时仍有效）
//!   - parse_traydata(raw) -> Option<TrayData>  (private) 校验并解析 x64 TRAYDATA
//!   - find_tray_toolbars(taskbar)       (private) 定位 TrayNotifyWnd 下的 ToolbarWindow32
//!   - u16_at / u32_at / u64_at / wchars_at / guid_at (private) 偏移读取，纯函数可单测
//! @depends    windows-rs (Controls/Memory/Debug/Threading), tray_icon, tray_msg, appicon
//! @state      托盘托管失败时的只读兜底（Win11 XAML 托盘下无效，仅老系统）

// 本模块复用 tray_msg 定义的同一套身份规则。
#![allow(dead_code)]

use std::ffi::c_void;

use windows::core::{w, BOOL};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::Win32::UI::Controls::{
    ImageList_GetIcon, HIMAGELIST, ILD_TRANSPARENT, TBBUTTON, TB_BUTTONCOUNT, TB_GETBUTTON,
    TB_GETIMAGELIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumChildWindows, FindWindowExW, FindWindowW, GetClassNameW,
    GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG,
};

use super::appicon::{exe_from_hwnd, icon_from_exe};
use super::tray_icon::{rasterize_icon, IconPixels};
use super::tray_layout::{self, TrayLayout};
use super::tray_msg::TrayIdentity;

/// 单个系统托盘程序。
#[derive(Clone, Debug)]
pub struct TrayApp {
    pub identity: TrayIdentity,
    /// 注册图标的窗口所属进程（Dock 按 PID 去重时用）。
    pub pid: u32,
    pub exe: String,
    pub tip: String,
    pub callback_msg: u32,
    pub version: u32,
    /// 与 IconEntry 一致用 Arc 共享像素，进图标表/快照时不拷贝。
    pub pixels: std::sync::Arc<IconPixels>,
}

/// 解析出的 TRAYDATA 字段（已从原始字节读出并校验）。
#[derive(Clone, Debug)]
struct TrayData {
    hwnd: usize,
    uid: u32,
    callback_msg: u32,
    version: u32,
    exe: String,
    tip: String,
    guid: Option<[u8; 16]>,
}

fn u16_at(b: &[u8], off: usize) -> u16 {
    b.get(off..off + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .unwrap_or(0)
}

fn u32_at(b: &[u8], off: usize) -> u32 {
    b.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .unwrap_or(0)
}

fn u64_at(b: &[u8], off: usize) -> u64 {
    b.get(off..off + 8)
        .map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
        .unwrap_or(0)
}

fn wchars_at(b: &[u8], off: usize, count: usize) -> String {
    let mut out = String::new();
    for i in 0..count {
        let c = u16_at(b, off + i * 2);
        if c == 0 {
            break;
        }
        out.push(char::from_u32(c as u32).unwrap_or('\u{fffd}'));
    }
    out
}

fn guid_at(b: &[u8], off: usize) -> Option<[u8; 16]> {
    b.get(off..off + 16)
        .and_then(|s| <[u8; 16]>::try_from(s).ok())
        .filter(|g| g.iter().any(|&x| x != 0))
}

/// 校验并解析一条 TRAYDATA。回调消息号必须落在 [0x400, 0xFFFF]，
/// 借此把工具栏上的「显示桌面」等外壳按钮挡在 Dock 之外。
/// 偏移全部来自传入的布局假设，不硬编码。
fn parse_traydata(raw: &[u8], l: &TrayLayout) -> Option<TrayData> {
    if raw.len() < l.traydata_size {
        return None;
    }
    let hwnd = u64_at(raw, l.off_hwnd) as usize;
    if hwnd == 0 {
        return None;
    }
    let callback_msg = u32_at(raw, l.off_callback);
    if callback_msg < 0x400 || callback_msg == u32::MAX {
        return None;
    }
    let uid = u32_at(raw, l.off_uid);
    let version = u32_at(raw, l.off_version);
    Some(TrayData {
        hwnd,
        uid,
        callback_msg,
        version,
        exe: wchars_at(raw, l.off_exe, l.exe_chars),
        tip: wchars_at(raw, l.off_tip, l.tip_chars),
        guid: guid_at(raw, l.off_guid),
    })
}

/// 只读枚举 Explorer 托盘按钮。任何一步失败都返回空（Dock 退回只有运行中项）。
pub fn enumerate(icon_size: u32) -> Vec<TrayApp> {
    if std::mem::size_of::<usize>() != 8 {
        return Vec::new(); // x86 宿主读不了 x64 工具栏，明确降级
    }
    unsafe {
        let taskbar = match FindWindowW(w!("Shell_TrayWnd"), None) {
            Ok(h) if !h.0.is_null() => h,
            _ => return Vec::new(),
        };
        // 只读模式不接管：只认 Explorer 自己的任务栏，第三方宿主一律不碰。
        let owner = exe_from_hwnd(taskbar.0 as usize);
        if !is_explorer_exe(&owner) {
            return Vec::new();
        }
        let mut explorer_pid = 0u32;
        GetWindowThreadProcessId(taskbar, Some(&mut explorer_pid));
        if explorer_pid == 0 {
            return Vec::new();
        }
        // 先探测 Explorer 位数选布局；未验证的布局（32 位 Explorer）
        // 直接降级，绝不硬猜偏移读远端内存。
        let Some(layout) = tray_layout::for_process(explorer_pid) else {
            return Vec::new();
        };
        let toolbars = find_tray_toolbars(taskbar);
        if toolbars.is_empty() {
            return Vec::new();
        }
        let Ok(process) = OpenProcess(
            PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE,
            false,
            explorer_pid,
        ) else {
            return Vec::new();
        };
        let _handle_guard = HandleGuard(process);

        let mut out = Vec::new();
        for tb in toolbars {
            let count = send_u32(tb, TB_BUTTONCOUNT, 0, 0).min(256);
            if count == 0 {
                continue;
            }
            let buf_size = layout.tbbutton_size + layout.traydata_size + 64;
            let remote = VirtualAllocEx(process, None, buf_size, MEM_COMMIT, PAGE_READWRITE);
            if remote.is_null() {
                continue;
            }
            let _buf_guard = RemoteBufGuard { process, ptr: remote };

            let himl = HIMAGELIST(send_u32(tb, TB_GETIMAGELIST, 0, 0) as isize);
            for i in 0..count {
                let got = send_u32(tb, TB_GETBUTTON, i as usize, remote as usize);
                if got == 0 {
                    continue;
                }
                let mut tbb = TBBUTTON::default();
                if ReadProcessMemory(
                    process,
                    remote,
                    &mut tbb as *mut TBBUTTON as *mut c_void,
                    std::mem::size_of::<TBBUTTON>(),
                    None,
                )
                .is_err()
                {
                    continue;
                }
                if tbb.dwData == 0 || tbb.iBitmap < 0 {
                    continue;
                }
                let mut raw = [0u8; 1112];
                let read_len = layout.traydata_size.min(raw.len());
                if ReadProcessMemory(
                    process,
                    tbb.dwData as *const c_void,
                    raw.as_mut_ptr() as *mut c_void,
                    read_len,
                    None,
                )
                .is_err()
                {
                    continue;
                }
                let Some(data) = parse_traydata(&raw[..read_len], layout) else { continue };

                // 图标优先取工具栏 imagelist 的真实小图标；失败时用 exe 大图标兜底。
                let mut pixels = IconPixels::default();
                if himl.0 != 0 {
                    let hicon = ImageList_GetIcon(himl, tbb.iBitmap, ILD_TRANSPARENT);
                    if !hicon.0.is_null() {
                        pixels = rasterize_icon(hicon.0 as isize, icon_size).unwrap_or_default();
                        let _ = DestroyIcon(hicon);
                    }
                }
                if pixels.is_empty() && !data.exe.is_empty() {
                    pixels = icon_from_exe(&data.exe, icon_size).unwrap_or_default();
                }
                if pixels.is_empty() {
                    continue;
                }

                let mut pid = 0u32;
                GetWindowThreadProcessId(
                    HWND(data.hwnd as *mut c_void),
                    Some(&mut pid),
                );
                out.push(TrayApp {
                    identity: TrayIdentity {
                        hwnd: data.hwnd,
                        uid: data.uid,
                        guid: data.guid,
                    },
                    pid,
                    exe: data.exe,
                    tip: data.tip,
                    callback_msg: data.callback_msg,
                    version: data.version,
                    pixels: std::sync::Arc::new(pixels),
                });
            }
        }
        out
    }
}

/// SendMessageTimeout 取一个 usize 结果；Explorer 卡死时 500ms 超时放弃。
unsafe fn send_u32(hwnd: HWND, msg: u32, wparam: usize, lparam: usize) -> usize {
    let mut result = 0usize;
    let _ = SendMessageTimeoutW(
        hwnd,
        msg,
        WPARAM(wparam),
        LPARAM(lparam as isize),
        SMTO_ABORTIFHUNG,
        500,
        Some(&mut result),
    );
    result
}

/// 定位通知区工具栏：优先 TrayNotifyWnd → SysPager → ToolbarWindow32 链路，
/// 找不到再枚举所有后代 ToolbarWindow32（Win11 变体）。
unsafe fn find_tray_toolbars(taskbar: HWND) -> Vec<HWND> {
    let mut out = Vec::new();
    let notify = FindWindowExW(Some(taskbar), None, w!("TrayNotifyWnd"), None)
        .unwrap_or_default();
    let parent = if notify.0.is_null() {
        taskbar
    } else {
        FindWindowExW(Some(notify), None, w!("SysPager"), None).unwrap_or(notify)
    };
    if let Ok(tb) = FindWindowExW(Some(parent), None, w!("ToolbarWindow32"), None) {
        if !tb.0.is_null() {
            out.push(tb);
        }
    }

    struct Ctx {
        list: Vec<HWND>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        let mut name = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut name) as usize;
        let class = String::from_utf16_lossy(&name[..n.min(64)]);
        if class == "ToolbarWindow32" && !ctx.list.contains(&hwnd) {
            ctx.list.push(hwnd);
        }
        BOOL(1)
    }
    let mut ctx = Ctx { list: Vec::new() };
    let _ = EnumChildWindows(
        Some(taskbar),
        Some(cb),
        LPARAM(&mut ctx as *mut Ctx as isize),
    );
    for h in ctx.list {
        if !out.contains(&h) {
            out.push(h);
        }
    }
    out
}

fn is_explorer_exe(path: &str) -> bool {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case("explorer.exe"))
        .unwrap_or(false)
}

struct HandleGuard(HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct RemoteBufGuard {
    process: HANDLE,
    ptr: *mut c_void,
}
impl Drop for RemoteBufGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = VirtualFreeEx(self.process, self.ptr, 0, MEM_RELEASE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn traydata_bytes(hwnd: u64, uid: u32, callback: u32, version: u32, exe: &str, tip: &str) -> Vec<u8> {
        let l = tray_layout::X64;
        let mut b = vec![0u8; l.traydata_size];
        b[l.off_hwnd..l.off_hwnd + 8].copy_from_slice(&hwnd.to_le_bytes());
        b[l.off_uid..l.off_uid + 4].copy_from_slice(&uid.to_le_bytes());
        b[l.off_callback..l.off_callback + 4].copy_from_slice(&callback.to_le_bytes());
        b[l.off_version..l.off_version + 4].copy_from_slice(&version.to_le_bytes());
        for (i, c) in exe.encode_utf16().take(l.exe_chars).enumerate() {
            b[l.off_exe + i * 2..l.off_exe + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }
        for (i, c) in tip.encode_utf16().take(l.tip_chars).enumerate() {
            b[l.off_tip + i * 2..l.off_tip + i * 2 + 2].copy_from_slice(&c.to_le_bytes());
        }
        b[l.off_guid..l.off_guid + 16].copy_from_slice(&[7u8; 16]);
        b
    }

    #[test]
    fn parses_traydata_fields() {
        let raw = traydata_bytes(0x1234_5678, 9, 0x8001, 4, "C:\\App\\a.exe", "微信");
        let d = parse_traydata(&raw, &tray_layout::X64).expect("合法 TRAYDATA 应解析成功");
        assert_eq!(d.hwnd, 0x1234_5678);
        assert_eq!(d.uid, 9);
        assert_eq!(d.callback_msg, 0x8001);
        assert_eq!(d.version, 4);
        assert_eq!(d.exe, "C:\\App\\a.exe");
        assert_eq!(d.tip, "微信");
        assert_eq!(d.guid, Some([7u8; 16]));
    }

    #[test]
    fn rejects_shell_buttons_and_short_buffers() {
        let raw = traydata_bytes(0x1234, 1, 0x123, 0, "", "显示桌面"); // callback < WM_USER
        assert!(parse_traydata(&raw, &tray_layout::X64).is_none());
        let mut raw = traydata_bytes(0x1234, 1, 0x8001, 0, "", "");
        raw[tray_layout::X64.off_hwnd..tray_layout::X64.off_hwnd + 8].fill(0);
        assert!(parse_traydata(&raw, &tray_layout::X64).is_none(), "hWnd=0 应拒绝");
        assert!(parse_traydata(&raw[..100], &tray_layout::X64).is_none(), "短缓冲应拒绝");
    }

    #[test]
    fn only_explorer_taskbar_is_read() {
        assert!(is_explorer_exe(r"C:\Windows\explorer.exe"));
        assert!(is_explorer_exe(r"C:\Windows\EXPLORER.EXE"));
        assert!(!is_explorer_exe(r"C:\Tools\retrobar.exe"));
        assert!(!is_explorer_exe(""));
    }
}

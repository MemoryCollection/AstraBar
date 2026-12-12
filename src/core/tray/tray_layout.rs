//! @file       tray_layout.rs
//! @role       跨进程托盘结构的位数/布局假设集中管理
//! @functions
//!   - TrayLayout                    一套 TBBUTTON / TRAYDATA 布局假设（附适用版本）
//!   - TrayLayout::X64               Win10 1903+ / Win11 x64、ARM64 explorer.exe（真机验证）
//!   - for_process(pid)              用 IsWow64Process 探测目标 Explorer 位数并选布局
//! @depends    windows-rs
//! @state      原先 TBBUTTON/TRAYDATA 的偏移散在 tray_enum / tray_registry 两处且无版本说明；
//!             现在集中到一份假设表 + 运行时位数探测。32 位 Explorer（WOW64/32 位系统）
//!             布局按结构定义可推导但未真机验证，探测到后明确返回 None 降级，
//!             与 tray_enum 既有的「x86 布局未覆盖」策略一致。

use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    IsWow64Process, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// 一套跨进程托盘结构布局假设。
///
/// 所有偏移都以字节计、相对各结构起点。假设依据：
/// - TBBUTTON（winuser.h）：x64 下 `iBitmap(4) idCommand(4) fsState(1) fsStyle(1)
///   bReserved[6] dwData(8@+16) iString(8)`，共 32 字节。
/// - TRAYDATA（Explorer 未公开结构，按 Orbit-C# TrayKeys / 真机探针反推）：
///   `hWnd(8) uID(4) uCallbackMessage(4) dummy(4) uVersion(4) ... szExe(48 起 260 chars)
///   szTip(568 起 128 chars) guidItem(1092)`，共 1112 字节。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrayLayout {
    /// TB_GETBUTTON 写回的 TBBUTTON 大小（远程缓冲申请与本地读取共用）。
    pub tbbutton_size: usize,
    /// TBBUTTON.dwData 相对结构起点的偏移（指向 Explorer 侧 TRAYDATA）。
    pub tbbutton_dwdata: usize,
    /// TRAYDATA 缓冲大小。
    pub traydata_size: usize,
    pub off_hwnd: usize,
    pub off_uid: usize,
    pub off_callback: usize,
    pub off_version: usize,
    pub off_exe: usize,
    pub off_tip: usize,
    pub off_guid: usize,
    pub exe_chars: usize,
    pub tip_chars: usize,
}

/// x64 / ARM64 explorer.exe。
/// 适用：Win10 1903+ 与 Win11（真机 Win11 x64 验证过全部偏移）。
pub const X64: TrayLayout = TrayLayout {
    tbbutton_size: 32,
    tbbutton_dwdata: 16,
    traydata_size: 1112,
    off_hwnd: 0,
    off_uid: 8,
    off_callback: 12,
    off_version: 20,
    off_exe: 48,
    off_tip: 568,
    off_guid: 1092,
    exe_chars: 260,
    tip_chars: 128,
};

/// 探测目标进程位数并选择布局。
///
/// 返回 None = 布局未验证，调用方必须明确降级（不硬猜偏移读内存）：
/// - 目标是 32 位（WOW64）Explorer：x86 布局未真机验证；
/// - 宿主自身是 32 位进程：x64 工具栏布局读不了；
/// - OpenProcess / IsWow64Process 失败：环境异常。
pub fn for_process(pid: u32) -> Option<&'static TrayLayout> {
    if pid == 0 || std::mem::size_of::<usize>() != 8 {
        return None;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        struct Guard(HANDLE);
        impl Drop for Guard {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
        let _guard = Guard(process);
        let mut wow64 = BOOL(0);
        IsWow64Process(process, &mut wow64).ok()?;
        if wow64.as_bool() {
            None // 32 位 Explorer：布局未验证，明确降级
        } else {
            Some(&X64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x64_layout_offsets_are_inside_buffer() {
        // 每个偏移 + 读取长度必须落在 TRAYDATA_SIZE 内，防止越界读。
        let l = X64;
        let size = l.traydata_size;
        let check = |off: usize, len: usize, what: &str| {
            assert!(off + len <= size, "{what} 偏移 {off}+{len} 越界 (size {size})");
        };
        check(l.off_hwnd, 8, "hwnd");
        check(l.off_uid, 4, "uid");
        check(l.off_callback, 4, "callback");
        check(l.off_version, 4, "version");
        check(l.off_exe, l.exe_chars * 2, "exe");
        check(l.off_tip, l.tip_chars * 2, "tip");
        check(l.off_guid, 16, "guid");
        check(l.tbbutton_dwdata, 8, "tbbutton.dwData");
        assert!(l.tbbutton_dwdata + 8 <= l.tbbutton_size);
    }

    #[test]
    fn zero_pid_rejects() {
        assert!(for_process(0).is_none());
    }
}

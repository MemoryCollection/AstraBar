//! 系统剪贴板写入（纯 Win32，UI 无关）。
//! 子程序在 WebView 里调 navigator.clipboard 会因用户手势上下文或权限被静默拒绝，
//! 因此统一从这里直接写 CF_UNICODETEXT。

use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

/// 把纯文本写进系统剪贴板；失败时返回可读原因。
pub fn set_text(text: &str) -> Result<(), String> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return Err("无法打开系统剪贴板".into());
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else {
            let _ = CloseClipboard();
            return Err("分配剪贴板内存失败".into());
        };
        if handle.0.is_null() {
            let _ = CloseClipboard();
            return Err("剪贴板内存句柄无效".into());
        }
        let ptr = GlobalLock(handle);
        if ptr.is_null() {
            let _ = CloseClipboard();
            return Err("锁定剪贴板内存失败".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
        let _ = GlobalUnlock(handle);
        // CF_UNICODETEXT = 13；SetClipboardData 接管句柄后不能再释放。
        let result = SetClipboardData(13u32, Some(std::mem::transmute(handle)));
        let _ = CloseClipboard();
        result.map(|_| ()).map_err(|e| format!("写入剪贴板失败：{e}"))
    }
}

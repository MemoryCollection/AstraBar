//! @file       autostart.rs
//! @role      开机自启：HKCU Run 注册表项的写入/删除/查询
//! @functions
//!   - enable() -> Result<(), String>        写当前 exe 绝对路径到 HKCU Run
//!   - disable() -> Result<(), String>       删除 HKCU Run 项（不存在视为成功）
//!   - is_enabled() -> bool                  项存在且指向当前 exe
//!   - exe_command() -> String               (private) 带引号的 exe 路径
//! @depends    windows-rs Win32_System_Registry
//! @state      用户级自启，不需管理员权限；路径比对忽略大小写

use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE, REG_SZ,
};

/// 注册表值名。
const VALUE_NAME: &str = "LuminaBar";
/// Run 键路径。
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// 当前 exe 的绝对路径，带引号（含空格路径也正确）。
fn exe_command() -> String {
    let path = std::env::current_exe()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    format!("\"{path}\"")
}

/// 打开 Run 键；失败返回错误信息。
unsafe fn open_run(write: bool) -> Result<HKEY, String> {
    let mut key = HKEY::default();
    let desired = if write { KEY_SET_VALUE } else { KEY_READ | KEY_QUERY_VALUE };
    let wide: Vec<u16> = RUN_KEY.encode_utf16().chain(std::iter::once(0)).collect();
    let code = RegOpenKeyExW(
        HKEY_CURRENT_USER,
        PCWSTR(wide.as_ptr()),
        None,
        desired,
        &mut key,
    );
    if code.is_err() {
        return Err(format!("打开 Run 键失败: {code:?}"));
    }
    Ok(key)
}

/// 启用开机自启：写当前 exe 路径。
pub fn enable() -> Result<(), String> {
    unsafe {
        let key = open_run(true)?;
        let value = exe_command();
        let wide: Vec<u16> = VALUE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = value.encode_utf16().collect::<Vec<_>>();
        let raw: &[u8] = std::slice::from_raw_parts(
            bytes.as_ptr() as *const u8,
            bytes.len() * std::mem::size_of::<u16>(),
        );
        let code = RegSetValueExW(key, PCWSTR(wide.as_ptr()), None, REG_SZ, Some(raw));
        let _ = RegCloseKey(key);
        if code.is_err() {
            return Err(format!("写 Run 项失败: {code:?}"));
        }
    }
    Ok(())
}

/// 关闭开机自启：删 Run 项；项不存在也视为成功。
pub fn disable() -> Result<(), String> {
    unsafe {
        let key = open_run(true)?;
        let wide: Vec<u16> = VALUE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
        let code = RegDeleteValueW(key, PCWSTR(wide.as_ptr()));
        let _ = RegCloseKey(key);
        // ERROR_FILE_NOT_FOUND (2) 视为已关闭
        if code.is_err() && code.0 != 2 {
            return Err(format!("删 Run 项失败: {code:?}"));
        }
    }
    Ok(())
}

/// 查询 Run 项是否指向当前 exe。
pub fn is_enabled() -> bool {
    unsafe {
        let key = match open_run(false) {
            Ok(k) => k,
            Err(_) => return false,
        };
        let wide: Vec<u16> = VALUE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
        let mut len: u32 = 0;
        let code = RegQueryValueExW(
            key,
            PCWSTR(wide.as_ptr()),
            None,
            None,
            None,
            Some(&mut len),
        );
        let _ = RegCloseKey(key);
        if code.is_err() || len == 0 {
            return false;
        }
        let mut buf = vec![0u16; len as usize / 2 + 1];
        let key = match open_run(false) {
            Ok(k) => k,
            Err(_) => return false,
        };
        let code = RegQueryValueExW(
            key,
            PCWSTR(wide.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut len),
        );
        let _ = RegCloseKey(key);
        if code.is_err() {
            return false;
        }
        let current = exe_command();
        let stored = String::from_utf16_lossy(&buf[..(len as usize / 2).min(buf.len())]);
        stored.trim_matches('"').eq_ignore_ascii_case(current.trim_matches('"'))
    }
}

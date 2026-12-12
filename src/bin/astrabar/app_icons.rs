//! 程序图标解析：exe 资源 → 包应用 AUMID → 窗口自设图标。
//!
//! 为什么要三级：系统应用（UWP/Store、ApplicationFrameHost、TextInputHost 这类
//! `WindowsApps` / `SystemApps` 下的宿主 exe）**本身没有图标资源**，`SHGetFileInfoW`
//! 只会返回一个「白底蓝窗」的通用图标——看着就是「没有图标」。这些应用真正的图标
//! 挂在包清单里，必须按 AUMID 走 `shell:AppsFolder\<aumid>` 取。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::Once;

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, PROPERTYKEY};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHGetImageList, SHParseDisplayName, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGFI_PIDL, SHGFI_SYSICONINDEX, SHGFI_FLAGS, SHIL_EXTRALARGE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, SendMessageTimeoutW, HICON, SMTO_ABORTIFHUNG, WM_GETICON,
};

use crate::render::IconBitmap;

/// `PKEY_AppUserModel_ID`（9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3, 5）。
/// 常量在 `Win32_Storage_EnhancedStorage` 里，为一个 PKEY 不值得多开 feature。
const PKEY_APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
    pid: 5,
};

/// SHGetFileInfoW / SHParseDisplayName 都要求线程进过 COM。Dock 的 UI 线程未必初始化过；
/// 已经初始化（返回 S_FALSE 或 RPC_E_CHANGED_MODE）时直接忽略错误即可。
fn ensure_com() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    });
}

/// 解析一格程序图标的完整链路。
pub fn resolve(pid: u32, exe: &Path, hwnds: &[HWND]) -> Option<IconBitmap> {
    let generic = is_iconless_host(exe);
    // 宿主 exe 的通用图标没有意义，先按 AUMID 要真图标。
    if generic {
        if let Some(icon) = aumid_icon(pid, hwnds) {
            return Some(icon);
        }
    }
    if !exe.as_os_str().is_empty() {
        if let Some(icon) = icon_for_path(exe) {
            return Some(icon);
        }
    }
    if !generic {
        if let Some(icon) = aumid_icon(pid, hwnds) {
            return Some(icon);
        }
    }
    hwnds
        .iter()
        .find_map(|h| window_icon(*h))
        .and_then(IconBitmap::from_hicon)
}

/// 这些路径下的进程基本只有通用图标资源：包应用本体、系统应用宿主。
/// 命中只表示「优先按 AUMID 取」，AUMID 取不到仍会退回 exe 图标，所以宁可放宽。
fn is_iconless_host(exe: &Path) -> bool {
    let s = exe.to_string_lossy().to_lowercase();
    s.contains("\\windowsapps\\")
        || s.contains("\\windows\\systemapps\\")
        // 设置是 SystemSettings.exe，装在 ImmersiveControlPanel 而不是 SystemApps。
        || s.contains("\\immersivecontrolpanel\\")
        || s.ends_with("\\applicationframehost.exe")
        || s.ends_with("\\textinputhost.exe")
        || s.ends_with("\\shellexperiencehost.exe")
}

fn aumid_icon(pid: u32, hwnds: &[HWND]) -> Option<IconBitmap> {
    let aumid = if pid != 0 {
        aumid_of_pid(pid)
    } else {
        None
    }
    .or_else(|| hwnds.iter().find_map(|h| aumid_of_window(*h)))?;
    icon_for_aumid(&aumid)
}

/// 进程的 AUMID：包应用一定拿得到，普通 Win32 程序大多是空。
fn aumid_of_pid(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut len = 0u32;
        let _ = GetApplicationUserModelId(handle, &mut len, None);
        if len == 0 {
            let _ = CloseHandle(handle);
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        let rc = GetApplicationUserModelId(handle, &mut len, Some(PWSTR(buf.as_mut_ptr())));
        let _ = CloseHandle(handle);
        rc.ok().ok()?;
        // len 含结尾 0
        let n = (len as usize).saturating_sub(1);
        let s = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
        (!s.is_empty()).then_some(s)
    }
}

/// 窗口上显式设置的 AUMID（被 ApplicationFrameHost 承载的老式 UWP、Chromium 系都会设）。
fn aumid_of_window(hwnd: HWND) -> Option<String> {
    ensure_com();
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        let value = store.GetValue(&PKEY_APP_USER_MODEL_ID).ok()?;
        let raw = PropVariantToStringAlloc(&value).ok()?;
        let text = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
        text.filter(|t| !t.is_empty())
    }
}

/// `shell:AppsFolder\<aumid>` 的图标。解析成 PIDL 后再问 shell 的系统图标表，
/// `SHGetFileInfoW` 直接吃解析名是不认的（实测返回 0）。
fn icon_for_aumid(aumid: &str) -> Option<IconBitmap> {
    ensure_com();
    let name: Vec<u16> = format!("shell:AppsFolder\\{aumid}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut pidl, 0, None) }.ok()?;
    if pidl.is_null() {
        return None;
    }
    let hicon = pidl_icon(pidl);
    unsafe { CoTaskMemFree(Some(pidl as *const core::ffi::c_void)) };
    let hicon = hicon?;
    let bitmap = IconBitmap::from_hicon(hicon);
    let _ = unsafe { DestroyIcon(hicon) };
    bitmap
}

fn pidl_icon(pidl: *const ITEMIDLIST) -> Option<HICON> {
    let mut info = SHFILEINFOW::default();
    unsafe {
        SHGetFileInfoW(
            PCWSTR(pidl as *const u16),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_SYSICONINDEX,
        )
    };
    if let Some(h) = image_from_index(info.iIcon) {
        return Some(h);
    }
    let mut big = SHFILEINFOW::default();
    let r = unsafe {
        SHGetFileInfoW(
            PCWSTR(pidl as *const u16),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut big),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    (r != 0 && !big.hIcon.0.is_null()).then_some(big.hIcon)
}

/// 任意路径（exe / .lnk）的系统图标，开始菜单固定项、服务格共用。
pub fn icon_for_path(path: &Path) -> Option<IconBitmap> {
    let hicon = image_list_icon(path).or_else(|| large_icon(path))?;
    let bitmap = IconBitmap::from_hicon(hicon);
    let _ = unsafe { DestroyIcon(hicon) };
    bitmap
}

fn shell_info(path: &Path, flags: SHGFI_FLAGS) -> Option<SHFILEINFOW> {
    let wide: Vec<u16> = OsStr::new(path.as_os_str())
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut info = SHFILEINFOW::default();
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    (result != 0).then_some(info)
}

/// 48px 系统图标：Dock 里图标画在 38px 上下，48 的源刚好不糊也不占内存（约 9KB/个）。
fn image_list_icon(path: &Path) -> Option<HICON> {
    let info = shell_info(path, SHGFI_SYSICONINDEX)?;
    image_from_index(info.iIcon)
}

fn image_from_index(index: i32) -> Option<HICON> {
    let list: IImageList = unsafe { SHGetImageList(SHIL_EXTRALARGE as i32).ok()? };
    let hicon = unsafe { list.GetIcon(index, ILD_TRANSPARENT.0).ok()? };
    (!hicon.0.is_null()).then_some(hicon)
}

fn large_icon(path: &Path) -> Option<HICON> {
    let info = shell_info(path, SHGFI_ICON | SHGFI_LARGEICON)?;
    (!info.hIcon.0.is_null()).then_some(info.hIcon)
}

/// 兜底：有些程序只给窗口设了图标，exe 里没有资源（且没有 AUMID）。
fn window_icon(hwnd: HWND) -> Option<HICON> {
    const ICON_BIG: usize = 1;
    let mut result = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            windows::Win32::Foundation::WPARAM(ICON_BIG),
            windows::Win32::Foundation::LPARAM(0),
            SMTO_ABORTIFHUNG,
            120,
            Some(&mut result),
        )
    };
    if ok.0 == 0 || result == 0 {
        return None;
    }
    let hicon = HICON(result as *mut core::ffi::c_void);
    (!hicon.0.is_null()).then_some(hicon)
}

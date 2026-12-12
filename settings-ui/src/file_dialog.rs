//! Win32 文件选择对话框 + .lnk 目标解析。
//! 供 Dock 图标替换（选 .ico）与开始菜单固定应用（选 .exe/.lnk）共用。
//! 阻塞式对话框在主 UI 线程调用；COM 只在解析 lnk 时初始化并立即释放。

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, COINIT_APARTMENTTHREADED,
    CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OPENFILENAMEW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_NOCHANGEDIR,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 弹出文件选择对话框。filter 形如 &[("图标文件", "*.ico"), ("所有文件", "*.*")]。
/// 返回所选文件的路径（用户取消返回 None）。
pub fn pick_file(title: &str, filter: &[(&str, &str)]) -> Option<PathBuf> {
    // 构造 "图标文件\0*.ico\0所有文件\0*.*\0\0" 形式的双 NUL 结尾过滤器。
    let mut filter_w: Vec<u16> = Vec::new();
    for (name, pattern) in filter {
        filter_w.extend(name.encode_utf16());
        filter_w.push(0);
        filter_w.extend(pattern.encode_utf16());
        filter_w.push(0);
    }
    filter_w.push(0);

    let title_w = to_wide(title);
    let mut file_buf = vec![0u16; 1024]; // 足够长的全路径缓冲。
    let mut ofn = OPENFILENAMEW::default();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = HWND(std::ptr::null_mut());
    ofn.lpstrFilter = PCWSTR(filter_w.as_ptr());
    ofn.lpstrFile = PWSTR(file_buf.as_mut_ptr());
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = PCWSTR(title_w.as_ptr());
    ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) }.as_bool();
    if !ok {
        return None;
    }
    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    if end == 0 {
        return None;
    }
    let os = OsString::from_wide(&file_buf[..end]);
    Some(PathBuf::from(os))
}

/// 弹出文件夹选择框（微信数据目录 / 安装目录用）。用户取消返回 None。
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
        BROWSEINFOW,
    };

    let title_w = to_wide(title);
    let mut display = vec![0u16; 260];
    let mut browse = BROWSEINFOW::default();
    browse.pszDisplayName = PWSTR(display.as_mut_ptr());
    browse.lpszTitle = PCWSTR(title_w.as_ptr());
    browse.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;

    let pidl = unsafe { SHBrowseForFolderW(&browse) };
    if pidl.is_null() {
        return None;
    }
    let mut path = [0u16; 260];
    let ok = unsafe { SHGetPathFromIDListW(pidl, &mut path) };
    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(pidl as *const core::ffi::c_void)) };
    if !ok.as_bool() {
        return None;
    }
    let len = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&path[..len])))
}

/// 把 .lnk 快捷方式解析成目标 exe 路径。非 lnk 或解析失败时返回原路径。
/// 这样开始菜单固定项保存的是真实 exe，启动稳定且不依赖快捷方式位置。
pub fn resolve_lnk(path: &Path) -> PathBuf {
    if !path.extension().and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
    {
        return path.to_path_buf();
    }
    // COM 需在单线程套间；这里同步做，调用完立即 CoUninitialize。
    let inited = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let result = (|| -> windows::core::Result<PathBuf> {
        let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? };
        let wide = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect::<Vec<_>>();
        let persist: IPersistFile = link.cast()?;
        unsafe { persist.Load(PCWSTR(wide.as_ptr()), STGM_READ)? };
        // 这个 windows 版本用调用方缓冲区；SLGP_RAWPATH = 0x4 拿原始目标路径。
        let mut buf = [0u16; 1024];
        unsafe { link.GetPath(&mut buf, std::ptr::null_mut(), 0x4)? };
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if len == 0 {
            return Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_FAIL,
            ));
        }
        Ok(PathBuf::from(OsString::from_wide(&buf[..len])))
    })();
    if inited {
        unsafe { CoUninitialize() };
    }
    match result {
        Ok(p) if p.exists() => p,
        _ => path.to_path_buf(),
    }
}

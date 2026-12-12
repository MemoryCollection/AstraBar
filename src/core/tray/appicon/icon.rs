use super::*;

/// 从窗口抓图标：WM_GETICON(大/小) → 类图标 → exe 图标。
pub fn icon_from_hwnd(hwnd: usize, size: u32) -> Result<IconPixels, String> {
    unsafe {
        let h = windows::Win32::Foundation::HWND(hwnd as *mut core::ffi::c_void);
        for which in [ICON_BIG, ICON_SMALL] {
            let mut result: usize = 0;
            let _ = SendMessageTimeoutW(
                h,
                WM_GETICON,
                WPARAM(which as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                250,
                Some(&mut result),
            );
            if result != 0 {
                if let Ok(px) = rasterize_icon(result as isize, size) {
                    return Ok(px);
                }
            }
        }
        for index in [GCLP_HICON, GCLP_HICONSM] {
            let icon = GetClassLongPtrW(h, index);
            if icon != 0 {
                if let Ok(px) = rasterize_icon(icon as isize, size) {
                    return Ok(px);
                }
            }
        }
    }
    Err("窗口没有可用图标".into())
}

/// 从 exe 路径取 Shell 大图标并转成 RGBA（必须 DestroyIcon）。
pub fn icon_from_exe(path: &str, size: u32) -> Result<IconPixels, String> {
    let wide = wide(path);
    let mut info = SHFILEINFOW::default();
    let flags = SHGFI_ICON | SHGFI_LARGEICON;
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if ok == 0 || info.hIcon.0.is_null() {
        return Err(format!("取图标失败: {path}"));
    }
    let pixels = unsafe { rasterize_icon(info.hIcon.0 as isize, size) };
    unsafe { let _ = DestroyIcon(HICON(info.hIcon.0 as *mut core::ffi::c_void)); }
    pixels
}

/// 读出 exe 图标组里**原生存在**的边长（升序去重），取不到返回空。
///
/// `PrivateExtractIconsW` 只负责「最接近 size」，要 80 而 exe 只有 64 时它会把 64
/// **拉**成 80——拉出来的比「取 128 再缩小」糊得多（实测小米互联：80 那张圆点边缘发虚，
/// 128 那张锐利）。所以先问清楚有哪些原生尺寸，再挑「不小于目标的最小者」交给系统。
pub fn icon_native_sizes(path: &str) -> Vec<u32> {
    let mut sizes: Vec<u32> = Vec::new();
    if path.is_empty() {
        return sizes;
    }
    let src = wide(path);
    let mut name = [0u16; 260];
    let n = src.len().min(259);
    name[..n].copy_from_slice(&src[..n]);
    unsafe {
        // 只当数据文件映射，不加载 dll、不跑 DllMain。
        let hmod = match LoadLibraryExW(
            PCWSTR(name.as_ptr()),
            None,
            LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE,
        ) {
            Ok(h) => h,
            Err(_) => return sizes,
        };
        let _ = EnumResourceNamesW(
            Some(hmod),
            RESOURCE_TYPE_ICON_GROUP,
            Some(enum_icon_group_cb),
            &mut sizes as *mut Vec<u32> as isize,
        );
        let _ = FreeLibrary(hmod);
    }
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

/// RT_GROUP_ICON = 14，用 MAKEINTRESOURCE 形式包成 PCWSTR（低 16 位是 id）。
pub const RESOURCE_TYPE_ICON_GROUP: PCWSTR = PCWSTR(14 as *const u16);

/// 枚举回调——把每个图标组（GRPICONDIR）里记录的宽度收进 `lparam` 指向的 Vec。
pub unsafe extern "system" fn enum_icon_group_cb(
    hmod: HMODULE,
    _typ: PCWSTR,
    name: PCWSTR,
    lparam: isize,
) -> BOOL {
    let out = unsafe { &mut *(lparam as *mut Vec<u32>) };
    let res = unsafe { FindResourceW(Some(hmod), name, RESOURCE_TYPE_ICON_GROUP) };
    if res.is_invalid() {
        return true.into();
    }
    let Ok(handle) = (unsafe { LoadResource(Some(hmod), res) }) else {
        return true.into();
    };
    let len = unsafe { SizeofResource(Some(hmod), res) } as usize;
    let ptr = unsafe { LockResource(handle) } as *const u8;
    // GRPICONDIR: reserved(2) type(2) count(2)，随后每项 14 字节，首两字节是宽高。
    if ptr.is_null() || len < 6 {
        return true.into();
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    for i in 0..count {
        let off = 6 + i * 14;
        if off + 2 > bytes.len() {
            break;
        }
        // 0 表示 256（GRPICONDIR 用单字节存尺寸）。
        out.push(if bytes[off] == 0 { 256 } else { bytes[off] as u32 });
    }
    true.into()
}

/// 按目标尺寸挑要交给系统的**原生**边长——不小于目标的最小者；都比目标小就取最大者。
pub fn bake_size(native: &[u32], size: u32) -> u32 {
    match native.iter().copied().filter(|&s| s >= size).min() {
        Some(s) => s,
        None => native.iter().copied().max().unwrap_or(size),
    }
}

/// 系统外壳自绘的托盘图标（音量/网络/输入法等）按 PID 反查会落到 explorer/sihost
/// 这些进程上；拿它们的 exe 图标替换会显示成文件夹图标。这类图标本身由外壳按
/// 显示尺寸绘制，清晰度没问题，应保留托盘推送的像素。
pub fn is_shell_host_exe(path: &str) -> bool {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    name.eq_ignore_ascii_case("explorer.exe")
        || name.eq_ignore_ascii_case("sihost.exe")
        || name.eq_ignore_ascii_case("searchhost.exe")
        || name.eq_ignore_ascii_case("startmenuexperiencehost.exe")
        || name.eq_ignore_ascii_case("shellexperiencehost.exe")
        || name.eq_ignore_ascii_case("applicationframehost.exe")
        || name.eq_ignore_ascii_case("ctfmon.exe")
        || name.eq_ignore_ascii_case("textinputhost.exe")
        || name.eq_ignore_ascii_case("taskmgr.exe")
        || name.eq_ignore_ascii_case("systemsettings.exe")
        || name.eq_ignore_ascii_case("dwm.exe")
        || name.eq_ignore_ascii_case("svchost.exe")
        || name.eq_ignore_ascii_case("rundll32.exe")
}

/// 按目标尺寸从 exe 资源里提取图标。
/// `PrivateExtractIconsW` 会让系统挑图标组里**最接近 size 的那张**（256/128/64/48…），
/// 只有实在没有大图时才由系统缩放，是「Dock 放大不糊」的关键；
/// `SHGetFileInfoW` + `SHGFI_LARGEICON` 只能给 32×32，放大会直接变糊。
/// 资源里取不到（比如图标在附属 dll/无图标）时退回 Shell 大图标，至少不比现状差。
///
/// 先查原生尺寸，要一张**不小于目标**的图，
/// 缩小交给渲染层做——缩永远比拉清楚。
pub fn icon_from_exe_hd(path: &str, size: u32) -> Result<IconPixels, String> {
    if path.is_empty() {
        return Err("exe 路径为空".into());
    }
    let native = icon_native_sizes(path);
    let bake = bake_size(&native, size);
    // windows-rs 的封装要求路径是定长 [u16; 260]（MAX_PATH 版本），超长路径按 259 截断。
    let src = wide(path);
    let mut name = [0u16; 260];
    let n = src.len().min(259);
    name[..n].copy_from_slice(&src[..n]);
    let mut icons = [HICON::default(); 1];
    let got = unsafe { PrivateExtractIconsW(&name, 0, bake as i32, bake as i32, Some(&mut icons), None, 0) };
    let hicon = icons[0];
    if got != 0 && !hicon.0.is_null() {
        // 源图按原生尺寸取（保住细节），但栅格化直接落到调用方要的显示尺寸：
        // 256×256 的 RGBA 是 256KB，40×40 只有 6KB；Dock 每个图标都缓存一份，
        // 按 size 落地才能把「读高清图标」的内存增量压到每格几 KB。
        let px = unsafe { rasterize_icon(hicon.0 as isize, size) };
        unsafe { let _ = DestroyIcon(hicon); }
        if let Ok(px) = px {
            if !px.is_empty() {
                return Ok(px);
            }
        }
    }
    icon_from_exe(path, size)
}

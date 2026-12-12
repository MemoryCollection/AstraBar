use super::*;

/// GDI+ 全局初始化；必须在任何 Canvas 之前调用。
pub fn gdiplus_startup() -> RenderResult<usize> {
    let input = GdiplusStartupInput {
        GdiplusVersion: 1,
        DebugEventCallback: 0,
        SuppressBackgroundThread: Default::default(),
        SuppressExternalCodecs: Default::default(),
    };
    let mut token = 0usize;
    let status = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
    if !status_ok(status) {
        return Err("GdiplusStartup failed".into());
    }
    Ok(token)
}

pub fn gdiplus_shutdown(token: usize) {
    unsafe {
        windows::Win32::Graphics::GdiPlus::GdiplusShutdown(token);
    }
}

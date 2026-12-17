use super::*;

/// IconPixels 的 rgba 是逻辑 [R,G,B,A]；GDI+ 的 PixelFormat32bppARGB 在小端
/// 内存里实际是 [B,G,R,A]（DWORD 0xAARRGGBB）。直接把 RGBA 塞给 scan0 会让
/// R/B 对调：微信绿 #07C160 被画成 #60C107（黄绿），和托盘图标渲染路径对不上。
pub fn rgba_to_scan0(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for c in rgba.chunks_exact(4) {
        out.extend_from_slice(&[c[2], c[1], c[0], c[3]]);
    }
    out
}

/// 托盘/高清图标转 GDI+ 位图；转换后的 scan0 必须一直活着，GDI+ 不复制它。
pub struct IconBitmap {
    pub bitmap: *mut GpBitmap,
    /// GdipCreateBitmapFromScan0 只借用 scan0，位图存活期间不能释放。
    pub _scan0: Vec<u8>,
    width: i32,
    height: i32,
}

impl IconBitmap {
    /// 只借用像素做格式转换（rgba→scan0 必须新分配一份，BRA→BGRA 序不同）；
    /// 收 &IconPixels 让 Arc 共享的像素无需克隆即可建位图。
    pub fn new(pixels: &IconPixels) -> Option<Self> {
        if pixels.is_empty() {
            return None;
        }
        let scan0 = rgba_to_scan0(&pixels.rgba);
        let mut bitmap: *mut GpBitmap = std::ptr::null_mut();
        let status = unsafe {
            GdipCreateBitmapFromScan0(
                pixels.width as i32,
                pixels.height as i32,
                (pixels.width * 4) as i32,
                PIXEL_FORMAT_32BPP_ARGB,
                Some(scan0.as_ptr()),
                &mut bitmap,
            )
        };
        if !status_ok(status) || bitmap.is_null() {
            return None;
        }
        Some(Self {
            bitmap,
            _scan0: scan0,
            width: pixels.width as i32,
            height: pixels.height as i32,
        })
    }

    /// 程序图标：HICON → 像素 → GDI+ 位图。
    ///
    /// 不用 `GdipCreateBitmapFromHICON`：它对部分 32bpp alpha 图标会丢 alpha 通道
    /// （Firefox / MiScreenShare 实测透明像素变不透明黑或杂色，Dock 上是图标外一圈
    /// 黑底）。改走 DrawIconEx 栅格化——与托盘图标同一套像素路径，alpha 始终正确。
    /// 按 HICON 原生尺寸落地，不缩放，Dock 放大时仍有余量。
    pub fn from_hicon(hicon: HICON) -> Option<Self> {
        if hicon.0.is_null() {
            return None;
        }
        let handle = hicon.0 as isize;
        let native = unsafe { astrabar::core::tray::tray_icon::icon_native_size(handle) }
            .unwrap_or(48)
            .clamp(16, 256);
        let pixels = unsafe { astrabar::core::tray::tray_icon::rasterize_icon(handle, native) }
            .ok()
            .filter(|p| !p.is_empty())?;
        IconBitmap::new(&pixels)
    }

    /// 缓存副本：复制一份 scan0 重新建位图。
    ///
    /// 不能用 `GdipCloneImage`：对外部 scan0 建的位图，GDI+ 克隆只共享原像素指针
    /// （实测：释放原图后把原 scan0 清零，克隆读出来也是 0）。原 `IconBitmap`
    /// 一释放，克隆就悬垂到已释放内存，图标会花掉甚至显示成别的程序图标。
    pub fn try_clone(&self) -> Option<Self> {
        let scan0 = self._scan0.clone();
        let mut bitmap: *mut GpBitmap = std::ptr::null_mut();
        let status = unsafe {
            GdipCreateBitmapFromScan0(
                self.width,
                self.height,
                self.width * 4,
                PIXEL_FORMAT_32BPP_ARGB,
                Some(scan0.as_ptr()),
                &mut bitmap,
            )
        };
        if !status_ok(status) || bitmap.is_null() {
            return None;
        }
        Some(Self {
            bitmap,
            _scan0: scan0,
            width: self.width,
            height: self.height,
        })
    }
}

impl Drop for IconBitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = GdipDisposeImage(self.bitmap as *mut GpImage);
        }
    }
}

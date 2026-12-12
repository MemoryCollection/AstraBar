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
        Some(Self { bitmap, _scan0: scan0 })
    }

    /// 程序图标：直接从系统 HICON 建位图，省掉自己解位深的活儿。
    /// 调用方负责 DestroyIcon（这里只借用）。
    pub fn from_hicon(hicon: HICON) -> Option<Self> {
        if hicon.0.is_null() {
            return None;
        }
        let mut bitmap: *mut GpBitmap = std::ptr::null_mut();
        let status = unsafe { GdipCreateBitmapFromHICON(hicon, &mut bitmap) };
        if !status_ok(status) || bitmap.is_null() {
            return None;
        }
        Some(Self { bitmap, _scan0: Vec::new() })
    }

    /// 缓存副本：GDI+ 位图不可直接 Clone，克隆一份并连同 scan0 一起持有。
    pub fn try_clone(&self) -> Option<Self> {
        let mut clone: *mut GpImage = std::ptr::null_mut();
        let status = unsafe { GdipCloneImage(self.bitmap as *mut GpImage, &mut clone) };
        if !status_ok(status) || clone.is_null() {
            return None;
        }
        Some(Self { bitmap: clone as *mut GpBitmap, _scan0: self._scan0.clone() })
    }
}

impl Drop for IconBitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = GdipDisposeImage(self.bitmap as *mut GpImage);
        }
    }
}

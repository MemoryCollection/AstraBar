//! 快照头像的位图处理：读成 RGBA（Dock 图标用）与生成 `.ico`（快捷方式用）。
//!
//! 微信头像可能是 jpg 也可能是 png，统一交给 GDI+ 解码：居中裁成正方形、
//! 高质量缩放到目标尺寸，再逐像素取出来。GDI+ 每个进程只初始化一次，
//! 主程序自己的 token 正常关闭，这里的 token 活到进程退出（不重复关闭池里的对象）。

use std::path::Path;
use std::sync::Once;

use windows::core::PCWSTR;
use windows::Win32::Graphics::GdiPlus::{
    GdipBitmapGetPixel, GdipCreateBitmapFromFile, GdipCreateBitmapFromScan0, GdipDeleteGraphics,
    GdipDisposeImage, GdipDrawImageRectRectI, GdipGetImageEncoders, GdipGetImageEncodersSize,
    GdipGetImageGraphicsContext, GdipGetImageHeight, GdipGetImageWidth, GdipSaveImageToFile,
    GdipSetInterpolationMode, GdipSetPixelOffsetMode, GdipSetSmoothingMode, GdiplusStartup,
    GdiplusStartupInput, GpBitmap, GpGraphics, GpImage, GpImageAttributes, ImageCodecInfo,
    InterpolationModeHighQualityBicubic, PixelOffsetModeHighQuality, SmoothingModeAntiAlias,
    UnitPixel,
};

const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;
const ICO_SIZE: u32 = 256;

/// 解码后的头像：rgba 是逻辑 [R,G,B,A]（和 `IconPixels` 一致）。
pub struct AvatarPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn ensure_gdiplus() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut token = 0usize;
        unsafe {
            let _ = GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        }
    });
}

fn ok(status: windows::Win32::Graphics::GdiPlus::Status) -> bool {
    status.0 == 0
}

/// 读头像并缩放到不超过 max_side 的正方形；解码失败返回 None（图标退回 exe）。
pub fn load_pixels(path: &Path, max_side: u32) -> Option<AvatarPixels> {
    ensure_gdiplus();
    let bitmap = decode_square(path, max_side.max(16))?;
    let side = max_side.max(16);
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side as i32 {
        for x in 0..side as i32 {
            let mut argb = 0u32;
            if !ok(unsafe { GdipBitmapGetPixel(bitmap, x, y, &mut argb) }) {
                unsafe {
                    let _ = GdipDisposeImage(bitmap as *mut GpImage);
                }
                return None;
            }
            rgba.extend_from_slice(&[
                ((argb >> 16) & 0xFF) as u8,
                ((argb >> 8) & 0xFF) as u8,
                (argb & 0xFF) as u8,
                ((argb >> 24) & 0xFF) as u8,
            ]);
        }
    }
    unsafe {
        let _ = GdipDisposeImage(bitmap as *mut GpImage);
    }
    if rgba.is_empty() {
        return None;
    }
    Some(AvatarPixels { width: side, height: side, rgba })
}

/// 头像转 256×256 的 PNG-in-ICO。快捷方式图标位只认 .ico/.exe/.dll。
/// 先写临时文件再替换：旧图标被资源管理器占着也不会留下半个文件。
pub fn write_ico(avatar: &Path, ico: &Path) -> Result<(), String> {
    ensure_gdiplus();
    let bitmap = decode_square(avatar, ICO_SIZE).ok_or("头像图片无法解码")?;

    let png = unsafe {
        let clsid = png_encoder_clsid().ok_or("系统缺少 PNG 编码器")?;
        let temp = ico.with_file_name(format!(
            ".avatar-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let wide: Vec<u16> = temp
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let status = GdipSaveImageToFile(
            bitmap as *mut GpImage,
            PCWSTR(wide.as_ptr()),
            &clsid,
            std::ptr::null(),
        );
        let _ = GdipDisposeImage(bitmap as *mut GpImage);
        if !ok(status) {
            return Err("保存头像临时图失败".into());
        }
        let bytes = std::fs::read(&temp).map_err(|e| e.to_string());
        let _ = std::fs::remove_file(&temp);
        bytes?
    };

    let ico_bytes = wrap_png_in_ico(&png);
    if let Some(parent) = ico.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let temp = ico.with_file_name(format!(".icon-{}.tmp", std::process::id()));
    std::fs::write(&temp, ico_bytes).map_err(|e| e.to_string())?;
    let result = std::fs::rename(&temp, ico).map_err(|e| e.to_string());
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// 居中裁正方形 + 高质量缩放到 side×side，返回 GpBitmap（调用方负责 Dispose）。
fn decode_square(path: &Path, side: u32) -> Option<*mut GpBitmap> {
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut source: *mut GpBitmap = std::ptr::null_mut();
        if !ok(GdipCreateBitmapFromFile(PCWSTR(wide.as_ptr()), &mut source)) || source.is_null() {
            return None;
        }
        let mut width = 0u32;
        let mut height = 0u32;
        let _ = GdipGetImageWidth(source as *mut GpImage, &mut width);
        let _ = GdipGetImageHeight(source as *mut GpImage, &mut height);
        if width == 0 || height == 0 {
            let _ = GdipDisposeImage(source as *mut GpImage);
            return None;
        }

        let mut target: *mut GpBitmap = std::ptr::null_mut();
        let status = GdipCreateBitmapFromScan0(
            side as i32,
            side as i32,
            (side * 4) as i32,
            PIXEL_FORMAT_32BPP_ARGB,
            None,
            &mut target,
        );
        if !ok(status) || target.is_null() {
            let _ = GdipDisposeImage(source as *mut GpImage);
            return None;
        }

        let mut graphics: *mut GpGraphics = std::ptr::null_mut();
        if !ok(GdipGetImageGraphicsContext(target as *mut GpImage, &mut graphics))
            || graphics.is_null()
        {
            let _ = GdipDisposeImage(source as *mut GpImage);
            let _ = GdipDisposeImage(target as *mut GpImage);
            return None;
        }
        let _ = GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
        let _ = GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);
        let _ = GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);

        let crop = width.min(height);
        let src_x = ((width - crop) / 2) as i32;
        let src_y = ((height - crop) / 2) as i32;
        let draw = GdipDrawImageRectRectI(
            graphics,
            source as *mut GpImage,
            0,
            0,
            side as i32,
            side as i32,
            src_x,
            src_y,
            crop as i32,
            crop as i32,
            UnitPixel,
            std::ptr::null::<GpImageAttributes>(),
            0,
            std::ptr::null_mut(),
        );
        let _ = GdipDeleteGraphics(graphics);
        let _ = GdipDisposeImage(source as *mut GpImage);
        if !ok(draw) {
            let _ = GdipDisposeImage(target as *mut GpImage);
            return None;
        }
        Some(target)
    }
}

/// 找系统 PNG 编码器的 CLSID。
unsafe fn png_encoder_clsid() -> Option<windows::core::GUID> {
    let mut count = 0u32;
    let mut size = 0u32;
    if !ok(unsafe { GdipGetImageEncodersSize(&mut count, &mut size) }) || size == 0 {
        return None;
    }
    // ImageCodecInfo 含指针，缓冲区按 8 字节对齐分配。
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let status = unsafe {
        GdipGetImageEncoders(count, size, buffer.as_mut_ptr() as *mut ImageCodecInfo)
    };
    if !ok(status) {
        return None;
    }
    let infos = unsafe {
        std::slice::from_raw_parts(buffer.as_ptr() as *const ImageCodecInfo, count as usize)
    };
    infos.iter().find_map(|info| {
        let mime = unsafe { info.MimeType.to_string() }.ok()?;
        (mime.eq_ignore_ascii_case("image/png")).then_some(info.Clsid)
    })
}

/// ICONDIR(6B) + ICONDIRENTRY(16B) + PNG 数据。
fn wrap_png_in_ico(png: &[u8]) -> Vec<u8> {
    let mut ico = Vec::with_capacity(22 + png.len());
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    ico.extend_from_slice(&1u16.to_le_bytes()); // image count
    ico.push(0); // width 0 = 256
    ico.push(0); // height 0 = 256
    ico.push(0); // 调色板颜色数
    ico.push(0); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // planes
    ico.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes()); // 数据偏移
    ico.extend_from_slice(png);
    ico
}

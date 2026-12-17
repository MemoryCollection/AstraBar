//! 图标 alpha 手工探针：对比 `rasterize_icon`（DrawIconEx 路径）与
//! `GdipCreateBitmapFromHICON` 路径对同一 HICON 的透明度处理。
//!
//! ```text
//! cargo run --example icon_probe -- <exe路径>
//! ```

use windows::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromHICON, GdipBitmapGetPixel, GdipDisposeImage, GpBitmap,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, PrivateExtractIconsW, HICON};

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| {
        eprintln!("用法: cargo run --example icon_probe -- <exe路径>");
        std::process::exit(2);
    });
    let mut name = [0u16; 260];
    let src: Vec<u16> = path.encode_utf16().collect();
    let n = src.len().min(259);
    name[..n].copy_from_slice(&src[..n]);

    unsafe {
        // GDI+ 必须先初始化，否则 GdipCreateBitmapFromHICON 返回 GdiplusNotInitialized(18)。
        let mut token = 0usize;
        let input = windows::Win32::Graphics::GdiPlus::GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let _ = windows::Win32::Graphics::GdiPlus::GdiplusStartup(
            &mut token,
            &input,
            std::ptr::null_mut(),
        );

        let mut icons = [HICON::default(); 1];
        let got = PrivateExtractIconsW(&name, 0, 48, 48, Some(&mut icons), None, 0);
        if got == 0 || icons[0].0.is_null() {
            eprintln!("PrivateExtractIconsW 失败");
            std::process::exit(1);
        }
        let hicon = icons[0];

        // 路径 1：rasterize_icon（托盘/栅格化路径，DrawIconEx + GetDIBits）
        match astrabar::core::tray::tray_icon::rasterize_icon(hicon.0 as isize, 48) {
            Ok(px) => {
                println!("rasterize_icon {}x{}", px.width, px.height);
                report_rgba("rasterize", &px.rgba, px.width, px.height);
            }
            Err(e) => println!("rasterize_icon 失败: {e}"),
        }

        // 路径 2：GdipCreateBitmapFromHICON（Dock app_icons 路径）
        let mut bitmap: *mut GpBitmap = std::ptr::null_mut();
        let status = GdipCreateBitmapFromHICON(hicon, &mut bitmap);
        if status.0 == 0 && !bitmap.is_null() {
            report_gdip("from_hicon", bitmap, 48);
            let _ = GdipDisposeImage(bitmap as *mut windows::Win32::Graphics::GdiPlus::GpImage);
        } else {
            println!("GdipCreateBitmapFromHICON 失败 status={}", status.0);
        }

        let _ = DestroyIcon(hicon);
    }
}

fn corners(size: u32) -> Vec<(u32, u32)> {
    let m = size / 10;
    vec![
        (m, m),
        (size - m, m),
        (m, size - m),
        (size - m, size - m),
        (size / 2, size / 2),
    ]
}

fn report_rgba(label: &str, rgba: &[u8], w: u32, h: u32) {
    for (x, y) in corners(w.min(h)) {
        let i = ((y * w + x) * 4) as usize;
        println!(
            "{label} ({x},{y}) rgba=({},{},{},{})",
            rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]
        );
    }
}

unsafe fn report_gdip(label: &str, bitmap: *mut GpBitmap, size: u32) {
    // 检查 GDI+ 位图像素格式
    use windows::Win32::Graphics::GdiPlus::GdipGetImagePixelFormat;
    let mut fmt = 0i32;
    let _ = GdipGetImagePixelFormat(bitmap as *mut _, &mut fmt);
    println!("{label} pixel_format=0x{fmt:08X}");

    for (x, y) in corners(size) {
        let mut color = 0u32;
        let st = GdipBitmapGetPixel(bitmap, x as i32, y as i32, &mut color);
        let a = (color >> 24) & 0xFF;
        let r = (color >> 16) & 0xFF;
        let g = (color >> 8) & 0xFF;
        let b = color & 0xFF;
        println!("{label} ({x},{y}) argb=({a:02X},{r:02X},{g:02X},{b:02X}) status={}", st.0);
    }
}

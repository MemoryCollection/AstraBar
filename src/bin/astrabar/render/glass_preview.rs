//! 手动视觉自检：离屏画一遍玻璃主题底材，确认胶囊与 Dock 的观感一致。
//!
//! 用法：`cargo test --bin astrabar -- --ignored preview_glass_theme`
//! 产物：`target/glass-theme-preview.bmp`

use super::*;
use crate::palette;

#[test]
#[ignore = "手动视觉自检：离屏渲染玻璃主题并写 BMP"]
fn preview_glass_theme() {
    let token = crate::render::gdiplus_startup().expect("gdiplus startup");
    let scale = 1.25f32;
    let canvas = Canvas::new(HWND::default(), 880, 300).expect("canvas");

    // Dock：圆角长条 + 两格悬停底板 + 图标色块。
    paint::glass_panel(
        &canvas,
        20.0,
        18.0,
        520.0,
        72.0,
        paint::GlassShape::Rounded { radius: 16.0 * scale },
        scale,
        32.0,
    );
    for i in 0..5 {
        let x = 44.0 + i as f32 * 96.0;
        paint::glass_icon_tile(&canvas, x, 22.0, 64.0, 64.0, 16.0, scale, i == 1);
        canvas.fill_rounded_rect(x + 11.0, 33.0, 42.0, 42.0, 9.0, 0xFF5B9DFF);
    }

    // 胶囊：吸顶双肩外形 + 芯片底板，和 Dock 用同一套配色。
    paint::glass_panel(
        &canvas,
        580.0,
        12.0,
        260.0,
        60.0,
        paint::GlassShape::Sticky {
            shoulder_w: 10.0 * scale,
            shoulder_h: 8.0 * scale,
            bottom_r: 16.0 * scale,
        },
        scale,
        32.0,
    );
    paint::glass_icon_tile(&canvas, 596.0, 26.0, 54.0, 30.0, 8.0, scale, true);
    canvas.fill_rounded_rect(608.0, 32.0, 18.0, 18.0, 5.0, 0xFFF5A623);

    // 普通主题对照：同一位置、同一外形，只换底材。
    canvas.fill_rounded_rect(20.0, 118.0, 520.0, 72.0, 16.0 * scale, palette::panel());
    canvas.fill_sticky_capsule(
        580.0,
        112.0,
        260.0,
        60.0,
        10.0 * scale,
        8.0 * scale,
        16.0 * scale,
        palette::panel(),
    );

    canvas.present(880, 300);
    save_bmp("target/glass-theme-preview.bmp", &canvas);

    drop(canvas);
    crate::render::drain_gdi_pool();
    crate::render::gdiplus_shutdown(token);
}

/// 拟态主题离屏自检：同一套 Dock + 胶囊外形，核对彩色底材与高光的观感。
#[test]
#[ignore = "手动视觉自检：离屏渲染拟态主题并写 BMP"]
fn preview_morphism_theme() {
    let token = crate::render::gdiplus_startup().expect("gdiplus startup");
    let scale = 1.25f32;
    let canvas = Canvas::new(HWND::default(), 880, 420).expect("canvas");

    // 上半深色、下半浅色：同一个模块的两套 palette 取值一次画完，直接对照。
    for light in [false, true] {
        palette::set_light(light);
        let oy = if light { 210.0 } else { 0.0 };
        morphism::morphism_panel(
            &canvas,
            20.0,
            oy + 18.0,
            520.0,
            72.0,
            paint::GlassShape::Rounded { radius: 16.0 * scale },
            scale,
            32.0,
        );
        for i in 0..5 {
            let x = 44.0 + i as f32 * 96.0;
            morphism::morphism_icon_tile(&canvas, x, oy + 22.0, 64.0, 64.0, 16.0, scale, i == 1);
            canvas.fill_rounded_rect(x + 11.0, oy + 33.0, 42.0, 42.0, 9.0, 0xFF5B9DFF);
        }
        morphism::morphism_panel(
            &canvas,
            580.0,
            oy + 12.0,
            260.0,
            60.0,
            paint::GlassShape::Sticky {
                shoulder_w: 10.0 * scale,
                shoulder_h: 8.0 * scale,
                bottom_r: 16.0 * scale,
            },
            scale,
            32.0,
        );
        morphism::morphism_icon_tile(&canvas, 596.0, oy + 26.0, 54.0, 30.0, 8.0, scale, true);
        canvas.fill_rounded_rect(608.0, oy + 32.0, 18.0, 18.0, 5.0, 0xFFF5A623);
    }

    canvas.present(880, 420);
    save_bmp("target/morphism-theme-preview.bmp", &canvas);

    palette::set_light(false);
    drop(canvas);
    crate::render::drain_gdi_pool();
    crate::render::gdiplus_shutdown(token);
}

/// 浅色主题离屏自检：切到浅色调色板后画 Dock + 胶囊，核对深色字与底材对比。
#[test]
#[ignore = "手动视觉自检：离屏渲染浅色主题并写 BMP"]
fn preview_light_theme() {
    let token = crate::render::gdiplus_startup().expect("gdiplus startup");
    let scale = 1.25f32;
    palette::set_light(true);
    let canvas = Canvas::new(HWND::default(), 880, 220).expect("canvas");

    paint::glass_panel(
        &canvas,
        20.0,
        18.0,
        520.0,
        72.0,
        paint::GlassShape::Rounded { radius: 16.0 * scale },
        scale,
        32.0,
    );
    for i in 0..5 {
        let x = 44.0 + i as f32 * 96.0;
        paint::glass_icon_tile(&canvas, x, 22.0, 64.0, 64.0, 16.0, scale, i == 1);
        canvas.fill_rounded_rect(x + 11.0, 33.0, 42.0, 42.0, 9.0, 0xFF5B9DFF);
    }
    paint::glass_panel(
        &canvas,
        580.0,
        12.0,
        260.0,
        60.0,
        paint::GlassShape::Sticky {
            shoulder_w: 10.0 * scale,
            shoulder_h: 8.0 * scale,
            bottom_r: 16.0 * scale,
        },
        scale,
        32.0,
    );
    paint::glass_icon_tile(&canvas, 596.0, 26.0, 54.0, 30.0, 8.0, scale, true);
    canvas.fill_rounded_rect(608.0, 32.0, 18.0, 18.0, 5.0, 0xFFF5A623);

    // 经典浅色面板 + 深色字块（文字映射已由 theme 单测覆盖，这里只核对色块）。
    canvas.fill_rounded_rect(20.0, 118.0, 520.0, 72.0, 16.0 * scale, palette::panel());
    canvas.fill_rounded_rect(40.0, 140.0, 300.0, 28.0, 6.0, palette::text());

    canvas.present(880, 220);
    save_bmp("target/light-theme-preview.bmp", &canvas);

    drop(canvas);
    crate::render::drain_gdi_pool();
    palette::set_light(false);
    crate::render::gdiplus_shutdown(token);
}

/// 预乘后的 BGRA 合成到浅灰底，透明区域不会在查看器里变成纯黑。
fn save_bmp(path: &str, canvas: &Canvas) {
    let (w, h) = (canvas.width as usize, canvas.height as usize);
    let img_size = w * 4 * h;
    let bg = [0xD2u32, 0xD4, 0xD9];
    let src = unsafe { std::slice::from_raw_parts(canvas.bits, img_size) };

    let mut out = Vec::with_capacity(54 + img_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + img_size) as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(img_size as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    for px in src.chunks_exact(4) {
        let a = px[3] as u32;
        for (i, base) in bg.iter().enumerate() {
            let v = px[i] as u32 + base * (255 - a) / 255;
            out.push(v.min(255) as u8);
        }
        out.push(255);
    }
    match std::fs::write(path, &out) {
        Ok(()) => eprintln!("preview written: {path} ({w}x{h})"),
        Err(e) => eprintln!("preview write failed: {e}"),
    }
}

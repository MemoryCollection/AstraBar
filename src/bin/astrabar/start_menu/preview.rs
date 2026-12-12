//! 手动视觉自检：把开始菜单离屏画一遍存成 BMP，用来在不打扰桌面的前提下看效果。
//!
//! 用法：`cargo test --bin astrabar -- --ignored preview_start_menu`
//! 产物：`target/start-menu-collapsed.bmp` / `target/start-menu-expanded.bmp`
//! 不参与常规测试（会建 GDI+ 上下文、读开始菜单目录），所以 `#[ignore]`。

use super::*;

#[test]
#[ignore = "手动视觉自检：离屏渲染开始菜单并写 BMP"]
fn preview_start_menu() {
    let token = crate::render::gdiplus_startup().expect("gdiplus startup");
    let scale = 1.25f32;
    let width = (MENU_W * scale).round() as i32;

    // 用系统自带 exe 当样例：图标一定取得到，数量取 5 个正好验「3+2 末行居中」。
    let sample = [
        ("记事本", r"C:\Windows\System32\notepad.exe"),
        ("画图", r"C:\Windows\System32\mspaint.exe"),
        ("计算器", r"C:\Windows\System32\calc.exe"),
        ("资源管理器", r"C:\Windows\explorer.exe"),
        ("命令行", r"C:\Windows\System32\cmd.exe"),
    ];
    let pins: Vec<StartPin> =
        sample.iter().map(|(name, path)| StartPin { name: name.to_string(), path: path.to_string(), run_as_admin: false }).collect();

    let mut win = StartMenuWindow {
        // 预览不建窗口：Canvas 只需要 DIB，present 会因空 hwnd 失败但不影响取像素。
        hwnd: HWND::default(),
        canvas: Canvas::new(HWND::default(), width, 1).expect("canvas"),
        fonts: Fonts::new(scale).expect("fonts"),
        scale,
        width,
        height: 1,
        x: 0,
        y: 0,
        pins,
        apps: Vec::new(),
        expanded: false,
        scroll: 0,
        icons: HashMap::new(),
        hits: Vec::new(),
        hover: None,
        click: None,
        visible: false,
        prev_down: false,
        placement: None,
    };

    win.rebuild_hits();
    win.draw();
    save_bmp("target/start-menu-collapsed.bmp", &win.canvas);

    // 悬停态 + 8 个固定项（4 列满 2 行）：验高亮形状和两行版面的高度。
    let full = [r"C:\Windows\System32\notepad.exe", r"C:\Windows\System32\mspaint.exe",
        r"C:\Windows\System32\calc.exe", r"C:\Windows\explorer.exe",
        r"C:\Windows\System32\cmd.exe", r"C:\Windows\System32\charmap.exe",
        r"C:\Windows\System32\title.exe", r"C:\Windows\System32\write.exe"];
    win.pins = full
        .iter()
        .enumerate()
        .map(|(i, path)| StartPin { name: format!("示例 {i}"), path: path.to_string(), run_as_admin: false })
        .collect();
    win.hover = Some(Hit::Pin(5));
    win.rebuild_hits();
    win.draw();
    save_bmp("target/start-menu-hover.bmp", &win.canvas);
    win.hover = None;

    win.expanded = true;
    win.apps = enumerate_apps();
    win.rebuild_hits();
    win.draw();
    save_bmp("target/start-menu-expanded.bmp", &win.canvas);

    // Canvas 的 Drop 会调 GdipDelete*，必须排在 GDI+ 关闭之前。
    drop(win);
    crate::render::drain_gdi_pool();
    crate::render::gdiplus_shutdown(token);
}

/// 32bpp BGRA（已经是预乘 alpha）合成到浅灰底再写成 BMP，
/// 这样圆角外的透明区域不会在查看器里变成纯黑，边界看得清。
fn save_bmp(path: &str, canvas: &Canvas) {
    let (w, h) = (canvas.width as usize, canvas.height as usize);
    let stride = w * 4;
    let img_size = stride * h;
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

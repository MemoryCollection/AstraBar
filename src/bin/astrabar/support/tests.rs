use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub fn metrics_zoom_scales_every_dimension_proportionally() {
        let base = Metrics::new(96, 1.0);
        let zoomed = Metrics::new(96, 1.5);
        assert!((zoomed.scale / base.scale - 1.5).abs() < 0.001);
        assert_eq!(zoomed.dock_height, (base.dock_height as f32 * 1.5).round() as i32);
        assert_eq!(zoomed.capsule_height, (base.capsule_height as f32 * 1.5).round() as i32);
        assert!((zoomed.slot_base / base.slot_base - 1.5).abs() < 0.001);
        assert!((zoomed.capsule_gap / base.capsule_gap - 1.5).abs() < 0.001);
        // 系统 DPI 和设置页缩放是两个独立乘数。
        let hi_dpi = Metrics::new(144, 1.0);
        assert!((hi_dpi.scale / base.scale - 1.5).abs() < 0.001);
    }

    #[test]
    pub fn fixed_dpi_maps_locked_scale_to_design_baseline() {
        assert_eq!(DESIGN_DPI, 96);
        assert_eq!(fixed_dpi(1.0), 96);
        assert_eq!(fixed_dpi(1.5), 144);
        assert_eq!(fixed_dpi(f32::NAN), 96, "非法倍率退回设计尺寸");
    }

    #[test]
    pub fn translation_chunks_respect_utf8_byte_limit() {
        let text = "你".repeat(3000);
        let chunks = translation_chunks(&text, 5000);
        assert!(chunks.len() >= 2);
        assert!(chunks.iter().all(|c| c.len() <= 5000));
        assert_eq!(chunks.concat(), text);
    }

    pub fn dock_tray(pid: u32, exe: &str) -> DockApp {
        let key = if pid != 0 { format!("pid:{pid}") } else { "h:1:0".into() };
        DockApp::new(key, pid, "stable".into(), 1, 0, String::new(), exe.into(), Default::default(), false)
    }

    #[test]
    pub fn dock_dedupe_collects_only_tray_registered_pids() {
        // 微信多开：只有 100 注册了托盘图标，运行区只跳过 100，200 必须保留。
        let tray = vec![dock_tray(100, "C:\\WeChat.exe")];
        assert_eq!(tray_occupied_pids(&tray), HashSet::from([100]));

        // 两个实例都有托盘图标时两个 PID 都被跳过。
        let tray2 = vec![dock_tray(100, "C:\\WeChat.exe"), dock_tray(200, "C:\\WeChat.exe")];
        assert_eq!(tray_occupied_pids(&tray2), HashSet::from([100, 200]));
    }

    #[test]
    fn icon_clone_keeps_pixels_after_original_dropped() {
        // 回归：GdipCloneImage 对 scan0 外部位图只共享原像素指针，原图释放后
        // 克隆会读到被回收复用的内存（图标花掉/显示成别的程序图标）。
        let _ = crate::render::gdiplus_startup();
        let pixels = astrabar::core::tray::IconPixels {
            width: 2,
            height: 2,
            rgba: vec![0xFF, 0x00, 0x00, 0xFF].repeat(4),
        };
        let original = crate::render::IconBitmap::new(&pixels).expect("create icon");
        let clone = original.try_clone().expect("clone icon");
        drop(original);
        // 用同尺寸缓冲冲刷堆，逼旧实现悬垂的 scan0 被覆盖。
        let mut churn: Vec<Vec<u8>> = (0..64).map(|_| vec![0xAA; 16]).collect();
        churn[0][0] = 0xBB;
        let mut argb = 0u32;
        let st = unsafe {
            windows::Win32::Graphics::GdiPlus::GdipBitmapGetPixel(clone.bitmap, 0, 0, &mut argb)
        };
        assert_eq!(st.0, 0);
        assert_eq!(argb, 0xFFFF_0000, "克隆位图必须保留自己的红色像素");
        drop(churn);
    }

    #[test]
    pub fn dock_dedupe_ignores_unknown_tray_pid() {
        // pid 未知不能按 exe 猜，否则会误伤多开中没注册托盘图标的实例。
        let tray = vec![dock_tray(0, "C:\\WeChat.exe"), dock_tray(200, "C:\\WeChat.exe")];
        assert_eq!(tray_occupied_pids(&tray), HashSet::from([200]));
    }

}

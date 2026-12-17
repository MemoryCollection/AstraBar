use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub fn notice_builder_keeps_lines_and_id() {
        let n = Notice::new("w:1", NoticeIcon::Warning, 0xFFF5D08A, "道路结冰黄色预警")
            .line("预计凌晨至上午出现小雪")
            .line("部分路面结冰，注意交通安全")
            .footer("点击查看天气详情");
        assert_eq!(n.id, "w:1");
        assert_eq!(n.lines.len(), 2);
        assert_eq!(n.footer, "点击查看天气详情");
    }

    #[test]
    pub fn alpha_scales_only_high_byte() {
        assert_eq!(with_alpha(0xFFF5D08A, 1.0), 0xFFF5D08A);
        assert_eq!(with_alpha(0xFFF5D08A, 0.0), 0x00F5D08A);
    }

    #[test]
    pub fn approx_wrap_respects_width_and_row_cap() {
        // 每行 4 字，9 个字 → 3 行；MAX_BODY_ROWS=5 以内不截断。
        let lines = vec!["一二三四五六七八九".to_string()];
        let rows = wrap_rows_approx(&lines, 56.0, 14.0);
        assert_eq!(rows, vec!["一二三四", "五六七八", "九"]);

        // 超过行数上限时截断，避免横幅吃掉整屏。
        let long = vec!["一二三四五六七八九一二三四五六七八九一二三四五六七八九".to_string()];
        let rows = wrap_rows_approx(&long, 56.0, 14.0);
        assert_eq!(rows.len(), MAX_BODY_ROWS);
    }

    #[test]
    pub fn kinsoku_keeps_closing_punctuation_off_line_start() {
        // 真实场景：正文被断成「…有3」+「、4级偏北」，顿号不能顶在行首。
        let mut rows = vec!["朝阳区有3".to_string(), "、4级偏北".to_string()];
        fix_kinsoku(&mut rows);
        assert_eq!(rows, vec!["朝阳区有3、".to_string(), "4级偏北".to_string()]);

        // 多种闭标点都不许挂行首。
        for mark in ['。', '，', '！', '）', '」', '：'] {
            let mut r = vec!["上一行".to_string(), format!("{mark}下一行")];
            fix_kinsoku(&mut r);
            assert!(!r[1].starts_with(mark), "标点 {mark} 仍挂在行首");
            assert!(r[0].ends_with(mark), "标点 {mark} 未跟到上一行末");
        }
    }

    #[test]
    pub fn kinsoku_pushes_opening_bracket_to_next_line() {
        // 行尾的开括号不能留在行尾，应挪到下一行开头。
        let mut rows = vec!["预计（".to_string(), "偏北风".to_string()];
        fix_kinsoku(&mut rows);
        assert_eq!(rows, vec!["预计".to_string(), "（偏北风".to_string()]);
    }

    #[test]
    pub fn approx_wrap_applies_kinsoku_too() {
        // 估算折行每条 4 字：第 5 字是顿号，不能单独成为下一行行首。
        let lines = vec!["一二三四、五六七八".to_string()];
        let rows = wrap_rows_approx(&lines, 56.0, 14.0);
        assert!(!rows.iter().any(|r| r.starts_with('、')), "估算折行把顿号留在了行首");
    }

    #[test]
    pub fn approx_title_fit_truncates_with_ellipsis() {
        // 14px 字号、280px 宽 → 最多 20 个字，留 1 个字位给省略号。
        let fitted = fit_title_approx("日程提醒 · 北京 test 文化传媒有限公司", 280.0, 14.0);
        assert!(fitted.ends_with('…'));
        assert!(fitted.chars().count() <= 20);

        let short = fit_title_approx("日程提醒", 280.0, 14.0);
        assert_eq!(short, "日程提醒");
    }

    #[test]
    pub fn calendar_notice_uses_wrappable_body_lines() {
        // 标题固定短标签，长日程名放正文交给 wrap_rows 折行，不会盖住时间行。
        let n = Notice::new("cal:1", NoticeIcon::Info, 0xFF4C8DFF, "日程提醒")
            .line("北京 test 文化传媒有限公司")
            .line("2026-12-16 10:00");
        assert_eq!(n.title, "日程提醒");
        assert_eq!(n.lines.len(), 2);
    }

    /// 手动视觉自检：离屏渲染三张不同长度的通知，核对标题截断与卡片高度。
    /// 用法：`cargo test --bin astrabar -- --ignored preview_banner_layout`
    #[test]
    #[ignore = "手动视觉自检：离屏渲染横幅并写 BMP"]
    pub fn preview_banner_layout() {
        let token = crate::render::gdiplus_startup().expect("gdiplus startup");
        let mut stack = BannerStack::new(HWND::default(), 120);

        let calendar = Notice::new("cal:1", NoticeIcon::Info, 0xFF4C8DFF, "日程提醒")
            .line("北尔莱源玖川文化传媒有限公司")
            .line("2026-12-16 10:00")
            .source("日历应用")
            .action(NoticeAction::Calendar);
        let weather = Notice::new("w:1", NoticeIcon::Warning, 0xFFF5D08A, "道路结冰黄色预警")
            .line("预计凌晨至上午出现小雪，部分路面结冰")
            .source("天气预警")
            .action(NoticeAction::Weather);
        let mail = Notice::new("m:1", NoticeIcon::Mail, 0xFF4CAF88, "验证码 482916")
            .line("您的注册验证码是 482916，10 分钟内有效")
            .source("邮件应用")
            .action(NoticeAction::Mail { account_id: "a".into(), uid: 1 });
        let long_title = Notice::new(
            "x:1",
            NoticeIcon::Info,
            0xFF8C7AE6,
            "这是一条特别特别特别特别特别特别特别特别长的标题用来验证单行截断",
        )
        .line("标题应被截断为一行并补省略号，正文保持可读")
        .source("系统提示");
        for notice in [calendar, weather, mail, long_title] {
            assert!(stack.push(notice));
        }
        // 跳过滑入动画，直接取稳定态。
        let settled = Instant::now() - SLIDE_IN - std::time::Duration::from_millis(50);
        for item in &mut stack.items {
            item.born = settled;
        }
        stack.draw();

        let canvas = stack.canvas.as_ref().expect("canvas");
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
        out.extend_from_slice(&[0u8; 24]);
        for px in src.chunks_exact(4) {
            let a = px[3] as u32;
            for (i, base) in bg.iter().enumerate() {
                let v = px[i] as u32 + base * (255 - a) / 255;
                out.push(v.min(255) as u8);
            }
            out.push(255);
        }
        std::fs::write("target/banner-preview.bmp", out).expect("write bmp");

        drop(stack);
        crate::render::drain_gdi_pool();
        crate::render::drain_font_cache();
        crate::render::gdiplus_shutdown(token);
    }

    /// 手动视觉自检：离屏渲染拟态主题横幅，核对彩色底材与高光观感。
    /// 用法：`cargo test --bin astrabar -- --ignored preview_banner_morphism`
    #[test]
    #[ignore = "手动视觉自检：离屏渲染拟态横幅并写 BMP"]
    pub fn preview_banner_morphism() {
        let token = crate::render::gdiplus_startup().expect("gdiplus startup");
        let mut stack = BannerStack::new(HWND::default(), 120);
        stack.ui_theme = crate::settings::UiTheme::Morphism;
        stack.push(
            Notice::new("mail:1", NoticeIcon::Mail, 0xFF4C8DFF, "新消息")
                .line("您收到一封重要邮件，请尽快处理。")
                .source("邮件应用"),
        );
        // 跳过滑入动画，停在停留期取稳定态（超过 HOLD 会淡出成空白）。
        let settled = Instant::now() - SLIDE_IN - Duration::from_millis(50);
        for item in &mut stack.items {
            item.born = settled;
        }
        stack.draw();

        let canvas = stack.canvas.as_ref().expect("canvas");
        let (w, h) = (canvas.width as usize, canvas.height as usize);
        let img_size = w * 4 * h;
        let src = unsafe { std::slice::from_raw_parts(canvas.bits, img_size) };
        let bg = [0xD2u32, 0xD4, 0xD9];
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
        out.extend_from_slice(&[0u8; 24]);
        for px in src.chunks_exact(4) {
            let a = px[3] as u32;
            for (i, base) in bg.iter().enumerate() {
                out.push((px[i] as u32 + base * (255 - a) / 255).min(255) as u8);
            }
            out.push(255);
        }
        std::fs::write("target/banner-morphism-preview.bmp", out).expect("write bmp");

        drop(stack);
        crate::render::drain_gdi_pool();
        crate::render::drain_font_cache();
        crate::render::gdiplus_shutdown(token);
    }

    #[test]
    pub fn notice_action_defaults_to_none_and_builder_sets_it() {
        let n = Notice::new("x", NoticeIcon::Info, 0, "t");
        assert_eq!(n.action, NoticeAction::None);
        let n = n.action(NoticeAction::Weather);
        assert_eq!(n.action, NoticeAction::Weather);
    }

    #[test]
    pub fn close_hit_matches_center_and_hover_switch() {
        let mut stack = BannerStack::new(HWND::default(), 96);
        assert!(stack.push(
            Notice::new("h:1", NoticeIcon::Info, 0, "t").line("body")
        ));
        let (cx, cy) = stack.close_center(0);
        // 中心命中，边缘外不命中（纯查询无副作用）。
        assert_eq!(stack.close_at(cx as i32, cy as i32), Some(0));
        assert_eq!(stack.close_at(cx as i32 + 100, cy as i32), None);
        assert!(stack.items[0].closing_at.is_none(), "close_at 不应触发关闭");

        // hover 状态可切换，点击后才真正进入关闭。
        stack.hover_close = stack.close_at(cx as i32, cy as i32);
        assert_eq!(stack.hover_close, Some(0));
        assert!(stack.hit_close(cx as i32, cy as i32));
        assert!(stack.items[0].closing_at.is_some());
        assert_eq!(stack.hover_close, None, "关闭后清除 hover 态");
    }

    #[test]
    pub fn source_builder_sets_origin_and_cta_hit_is_pure() {
        let n = Notice::new("s:1", NoticeIcon::Mail, 0, "邮件")
            .source("邮件应用")
            .action(NoticeAction::Mail { account_id: "a".into(), uid: 1 });
        assert_eq!(n.source, "邮件应用");

        let mut stack = BannerStack::new(HWND::default(), 96);
        assert!(stack.push(n));
        let (cx, cy) = stack.cta_center(0);
        // CTA 中心命中；远处不命中；纯查询不产生跳转。
        assert_eq!(stack.cta_at(cx as i32, cy as i32), Some(0));
        assert_eq!(stack.cta_at(cx as i32 + 300, cy as i32), None);
        assert!(stack.pending_click.is_none(), "cta_at 不应触发跳转");

        // hover 态可切换，不影响关闭 hover。
        stack.hover_cta = stack.cta_at(cx as i32, cy as i32);
        assert_eq!(stack.hover_cta, Some(0));
        assert_eq!(stack.hover_close, None);
    }

    #[test]
    pub fn float_layer_geometry_follows_tokens() {
        // 圆角与动效都必须取自令牌，改档位时测试自动跟随，防止回退成裸数字。
        assert_eq!(DESIGN_RADIUS, crate::radius::R_FLOAT);
        assert_eq!(DESIGN_ICON_RADIUS, crate::radius::R_NOTICE_ICON);
        assert_eq!(SLIDE_IN, Duration::from_millis(crate::motion::ENTER_MS as u64));
        assert_eq!(SLIDE_OUT, Duration::from_millis(crate::motion::EXIT_MS as u64));
        assert_eq!(DISMISS_OUT, Duration::from_millis(crate::motion::EXIT_MS as u64));
    }

    #[test]
    pub fn fixed_dpi_keeps_design_size_when_follow_is_off() {
        // 关闭跟随时的基准必须落在 96 DPI，否则启动仍会被系统缩放带偏。
        assert_eq!(crate::model::DESIGN_DPI, 96);
        let stack = BannerStack::new(HWND::default(), crate::model::DESIGN_DPI);
        assert!((stack.scale - 1.0).abs() < 0.001);
        let (w, h, margin) = BannerStack::geometry(1.0);
        assert_eq!((stack.canvas_w, stack.canvas_h, stack.bottom_margin), (w, h, margin));
    }

    #[test]
    pub fn rescale_rebuilds_banner_geometry_for_dpi_switch() {
        let mut stack = BannerStack::new(HWND::default(), 96);
        assert!(stack.push(
            Notice::new("dpi:1", NoticeIcon::Info, 0, "t").line("body").footer("f")
        ));
        let w0 = stack.canvas_w;
        let h0 = stack.canvas_h;
        let card_h0 = stack.items[0].card_h;
        let margin0 = stack.bottom_margin;

        stack.rescale(144);
        assert!((stack.scale - 1.5).abs() < 0.001);
        assert_eq!(stack.canvas_w, (w0 as f32 * 1.5).round() as i32);
        assert_eq!(stack.canvas_h, (h0 as f32 * 1.5).round() as i32);
        assert_eq!(stack.bottom_margin, (margin0 as f32 * 1.5).round() as i32);
        assert!((stack.items[0].card_h - card_h0 * 1.5).abs() < 0.01);
        assert_eq!(stack.items[0].notice.id, "dpi:1", "缩放不应丢掉在展示的通知");

        // 同 DPI 重复调用是空操作，不重建画布。
        stack.rescale(144);
        assert_eq!(stack.canvas_w, (w0 as f32 * 1.5).round() as i32);
    }

    #[test]
    pub fn shadow_padding_keeps_card_inside_canvas() {
        let mut stack = BannerStack::new(HWND::default(), 96);
        assert!(stack.push(
            Notice::new("geo:1", NoticeIcon::Info, 0, "t").line("body").footer("f")
        ));
        let card_x = stack.card_x(0.0);
        let pad = DESIGN_SHADOW_PAD;
        // 左右都留出阴影空间；底部卡片的底边也离画布底至少 pad。
        assert!((card_x - pad).abs() < 0.01);
        assert!(card_x + DESIGN_CARD_W + pad <= stack.canvas_w as f32 + 0.01);
        let bottom = stack.card_top(0) + stack.items[0].card_h;
        assert!(bottom <= stack.canvas_h as f32 - pad + 0.01);
    }
}

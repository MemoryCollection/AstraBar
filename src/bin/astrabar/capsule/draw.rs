use super::*;

impl CapsuleWindow {
    /// 首行内容测量：时间 / 日期 / 天气 / 未读。实测文字宽度，绘制、命中和定宽共用。
    pub fn row_pieces(&self, shared: &Shared) -> Vec<CapsuleRowItem> {
        let m = self.metrics;
        let fonts = &self.fonts;
        let temp = shared.weather_snapshot.temp.trim().trim_end_matches('°');
        let weather_text = if temp.is_empty() {
            shared.weather.clone()
        } else {
            format!("{temp}°")
        };
        // 未读数由独立监听进程推送；主程序不再持有邮件快照。
        // 无未读时只留图标不显示 0，和剪贴板芯片保持一致。
        let unread = shared.mail_unread;
        let mail_text = if unread > 0 { unread.to_string() } else { String::new() };

        // (文案, 字体, 颜色, 所属模块, 命中最义, 可交互, 图标, 图标底色)
        let mut pieces: Vec<(
            String,
            *mut GpFont,
            u32,
            Option<CapsuleModule>,
            RowAction,
            bool,
            Option<ChipIcon>,
            u32,
        )> = vec![
            // 顺序：月日 星期 → 时间。日期点击唤日历，时间暂留（只给 hover 反馈）。
            (
                shared.date.clone(),
                fonts.clock,
                palette::text(),
                None,
                RowAction::OpenCalendar,
                true,
                None,
                0,
            ),
            (
                shared.clock.clone(),
                fonts.clock,
                palette::text(),
                None,
                RowAction::None,
                true,
                None,
                0,
            ),
        ];
        if self.modules.contains(&CapsuleModule::Weather) {
            pieces.push((
                weather_text,
                fonts.body,
                palette::text(),
                Some(CapsuleModule::Weather),
                RowAction::Module(CapsuleModule::Weather),
                true,
                Some(ChipIcon::Sun),
                palette::chip_weather(),
            ));
        }
        // 邮箱芯片常驻：只要模块开启，收起态也显示图标（无未读时不带数字）。
        let mail_visible = self.modules.contains(&CapsuleModule::Mail);
        if mail_visible {
            pieces.push((
                mail_text,
                fonts.body,
                palette::text(),
                Some(CapsuleModule::Mail),
                RowAction::Module(CapsuleModule::Mail),
                true,
                Some(ChipIcon::Mail),
                palette::chip_mail(),
            ));
        }
        // 剪贴板入口只放图标（无未读数字），避免收起态被第三块文案撑宽。
        if self.modules.contains(&CapsuleModule::Clipboard) {
            pieces.push((
                String::new(),
                fonts.body,
                palette::text(),
                Some(CapsuleModule::Clipboard),
                RowAction::Module(CapsuleModule::Clipboard),
                true,
                Some(ChipIcon::Clipboard),
                palette::chip_clipboard(),
            ));
        }

        let icon_size = DESIGN_CHIP_ICON * m.scale;
        let icon_gap = 6.0 * m.scale;
        // 实测墨迹：时钟/日期/芯片文字字号不同，只有按墨迹中心线对齐才整齐。
        let measured: Vec<(f32, f32, f32)> = pieces
            .iter()
            .map(|(text, font, _, _, _, _, _, _)| {
                self.canvas.measure_text_bounds(text, *font, fonts.top_format)
            })
            .collect();
        let mut out = Vec::with_capacity(pieces.len());
        for (
            (text, font, color, module, action, interactive, icon, chip_color),
            (ink_w, ink_y, ink_h),
        ) in pieces.into_iter().zip(measured)
        {
            let text_w = ink_w.ceil() + 2.0;
            let width = if icon.is_some() {
                icon_size + icon_gap + text_w + 4.0 * m.scale
            } else {
                text_w
            };
            // 日期与时间各自可点，间距与模块一致（不再挤成一组）。
            let gap_after = m.capsule_gap;
            out.push(CapsuleRowItem {
                text,
                font,
                color,
                module,
                action,
                interactive,
                icon,
                chip_color,
                text_w,
                gap_after,
                x: 0.0,
                ink_y,
                ink_h,
                y: 0.0,
                w: width,
                h: ink_h,
            });
        }
        out
    }

    pub fn row_total(items: &[CapsuleRowItem], _m: Metrics) -> f32 {
        items.iter().map(|item| item.w).sum::<f32>()
            + items
                .iter()
                .take(items.len().saturating_sub(1))
                .map(|item| item.gap_after)
                .sum::<f32>()
    }

    /// 首行左右安全边距：吸顶外形两肩内凹，内容必须再往里退一个肩宽，
    /// 否则文字会贴到（甚至伸出）凹肩的主体边界，看着像没留白。
    pub fn row_side_pad(&self) -> f32 {
        let pad = self.metrics.px(12.0) as f32;
        match self.style {
            settings::CapsuleStyle::Sticky => pad + self.metrics.capsule_shoulder_w,
            settings::CapsuleStyle::Capsule => pad,
        }
    }

    /// 收起态按首行实际内容定宽，左右各留固定内边距；上下限防止过窄或拉成横条。
    pub fn measure_collapsed_width(&self, shared: &Shared) -> f32 {
        let items = self.row_pieces(shared);
        let total = Self::row_total(&items, self.metrics);
        let pad = self.row_side_pad();
        (total + pad * 2.0)
            .clamp(
                self.metrics.capsule_min_width as f32,
                self.metrics.capsule_max_width as f32,
            )
            .round()
    }

    /// 初始化、DPI 变化或模块热加载时直接采用新宽度，不走动画。
    pub fn snap_collapsed_width(&mut self, shared: &Shared) {
        let w = self.measure_collapsed_width(shared);
        self.collapsed_width = w;
        self.current_width = w;
        self.target_width = w;
        self.from_width = w;
        self.place();
    }

    /// 时钟、天气或未读数变化时更新收起态宽度；展开时只记住，收起动画用它当终点。
    pub fn refresh_collapsed_width(&mut self, shared: &Shared) -> bool {
        let w = self.measure_collapsed_width(shared);
        if (w - self.collapsed_width).abs() < 0.5 {
            return false;
        }
        self.collapsed_width = w;
        if !self.expanded {
            self.current_width = w;
            self.target_width = w;
            self.from_width = w;
            self.place();
        }
        true
    }

    /// 把已测量好的首行内容在当前窗口宽度里居中，绘制与命中共用这份几何。
    pub fn row_items(&self, shared: &Shared) -> Vec<CapsuleRowItem> {
        let m = self.metrics;
        let mut items = self.row_pieces(shared);
        let total = Self::row_total(&items, m);
        let side_pad = self.row_side_pad();
        let mut x = ((self.current_width - total) / 2.0).max(side_pad);
        // 时钟、日期和模块芯片按实测墨迹中心线对齐，而不是按固定行框居中。
        let center_y = m.capsule_height as f32 / 2.0;
        for item in &mut items {
            item.x = x;
            item.y = center_y - (item.ink_y + item.ink_h / 2.0);
            x += item.w + item.gap_after;
        }
        items
    }

    pub fn draw(&mut self, shared: &Shared) {
        astrabar::perf_scope!("capsule.draw");
        let m = self.metrics;
        let w = self.current_width;
        let h = self.current_height;
        self.canvas.clear();
        if shared.ui_theme == settings::UiTheme::Glass || shared.ui_theme == settings::UiTheme::Morphism {
            // 玻璃与拟态共用同一套外形参数，只换底材与描边。
            let shape = match self.style {
                settings::CapsuleStyle::Sticky => render::paint::GlassShape::Sticky {
                    shoulder_w: m.capsule_shoulder_w,
                    shoulder_h: m.capsule_shoulder_h,
                    bottom_r: m.capsule_radius,
                },
                settings::CapsuleStyle::Capsule => {
                    render::paint::GlassShape::Rounded { radius: m.capsule_radius }
                }
            };
            if shared.ui_theme == settings::UiTheme::Morphism {
                if h > m.capsule_height as f32 + 0.5 {
                    // 展开态（含展开/收起动画）：底材提到 FF，不让下层内容透到正文后面。
                    render::morphism::morphism_panel_solid(
                        &self.canvas,
                        0.0,
                        0.0,
                        w,
                        h,
                        shape,
                        m.scale,
                        m.capsule_height as f32 * 0.8,
                    );
                } else {
                    render::morphism::morphism_panel(
                        &self.canvas,
                        0.0,
                        0.0,
                        w,
                        h,
                        shape,
                        m.scale,
                        m.capsule_height as f32 * 0.8,
                    );
                }
            } else if h > m.capsule_height as f32 + 0.5 {
                // 展开态（含展开/收起动画）：底材提到 FF，不让下层内容透到正文后面。
                render::paint::glass_panel_solid(
                    &self.canvas,
                    0.0,
                    0.0,
                    w,
                    h,
                    shape,
                    m.scale,
                    m.capsule_height as f32 * 0.8,
                );
            } else {
                render::paint::glass_panel(
                    &self.canvas,
                    0.0,
                    0.0,
                    w,
                    h,
                    shape,
                    m.scale,
                    m.capsule_height as f32 * 0.8,
                );
            }
        } else {
            match self.style {
                // 吸顶：贴住屏幕顶边，两肩内凹，底部大圆角（参考 Fuyu 收起态）。
                settings::CapsuleStyle::Sticky => self.canvas.fill_sticky_capsule(
                    0.0,
                    0.0,
                    w,
                    h,
                    m.capsule_shoulder_w,
                    m.capsule_shoulder_h,
                    m.capsule_radius,
                    palette::panel(),
                ),
                // 普通胶囊：四角统一圆角，窗口本身距顶边 6 设计像素。
                settings::CapsuleStyle::Capsule => self.canvas.fill_rounded_rect(
                    0.0,
                    0.0,
                    w,
                    h,
                    m.capsule_radius,
                    palette::panel(),
                ),
            }
        }

        let row = self.row_items(shared);
        let center_y = m.capsule_height as f32 / 2.0;
        if let Some(first) = row.iter().find(|item| item.module.is_some()) {
            // 日期/时间与模块之间一条细分隔线；模块自己用图标+数字表示，不再加展开箭头。
            let sx = first.x - m.capsule_gap / 2.0;
            let sep_h = 20.0 * m.scale;
            self.canvas.fill_rect(
                sx,
                center_y - sep_h / 2.0,
                m.scale.max(1.0),
                sep_h,
                palette::separator(),
            );
        }
        for (index, item) in row.into_iter().enumerate() {
            let hovered = (item.module.is_some() && self.hover_module == item.module)
                || (item.action == RowAction::OpenCalendar && self.hover_index == Some(index));
            if hovered {
                let chip_h = 24.0 * m.scale;
                let chip_x = item.x - 4.0 * m.scale;
                let chip_y = center_y - chip_h / 2.0;
                let chip_w = item.w + 8.0 * m.scale;
                if shared.ui_theme == settings::UiTheme::Morphism {
                    render::morphism::morphism_icon_tile(
                        &self.canvas,
                        chip_x,
                        chip_y,
                        chip_w,
                        chip_h,
                        crate::radius::R_MD * m.scale,
                        m.scale,
                        true,
                    );
                } else if shared.ui_theme == settings::UiTheme::Glass {
                    render::paint::glass_icon_tile(
                        &self.canvas,
                        chip_x,
                        chip_y,
                        chip_w,
                        chip_h,
                        crate::radius::R_MD * m.scale,
                        m.scale,
                        true,
                    );
                } else {
                    self.canvas.fill_rounded_rect(
                        chip_x,
                        chip_y,
                        chip_w,
                        chip_h,
                        crate::radius::R_MD * m.scale,
                        palette::slot_hover(),
                    );
                }
            }
            let (text_x, text_w) = if let Some(icon) = item.icon {
                let size = DESIGN_CHIP_ICON * m.scale;
                let ix = item.x;
                // 图标中心与文字墨迹中心共用胶囊物理中心线。
                let iy = center_y - size / 2.0;
                self.canvas.fill_rounded_rect(
                    ix,
                    iy,
                    size,
                    size,
                    crate::radius::R_SM * m.scale,
                    item.chip_color,
                );
                draw_chip_icon(&self.canvas, icon, ix, iy, size, m.scale);
                (ix + size + 6.0 * m.scale, item.text_w)
            } else {
                (item.x, item.w)
            };
            self.canvas.draw_text(
                &item.text,
                text_x,
                item.y,
                text_w,
                item.h,
                item.font,
                self.fonts.top_format,
                item.color,
            );
        }

        // 展开态：当前模块自己的详情直接画进胶囊，不放切换标签。
        if h > m.capsule_height as f32 + m.px(8.0) as f32 {
            let y0 = m.capsule_height as f32;
            match self.active {
                CapsuleModule::Weather => weather::draw_expanded(
                    &self.canvas,
                    &self.expanded_fonts,
                    self.expanded_scale(),
                    w,
                    weather::expanded_height(self.expanded_scale()) as f32,
                    y0,
                    &shared.weather_snapshot,
                    &shared.date,
                    shared.weather_scroll,
                    shared.weather_warn_expanded,
                ),
                // 邮箱芯片点击直接拉起独立 mail-app，胶囊不再画邮箱展开面板。
                CapsuleModule::Mail => {}
                CapsuleModule::Clipboard => {
                    let history = shared.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                    let translated = shared
                        .clipboard_selected
                        .and_then(|i| history.entries.get(i))
                        .and_then(|entry| {
                            shared.clipboard_translation.as_ref()
                                .filter(|(key, _)| key == &entry.text)
                                .map(|(_, text)| text.as_str())
                        });
                    clipboard::draw_panel(
                        &self.canvas,
                        &self.expanded_fonts,
                        self.expanded_scale(),
                        w,
                        h - y0,
                        y0,
                        &history,
                        shared.clipboard_selected,
                        translated,
                        shared.clipboard_translating,
                        if shared.clipboard_notice_until > Instant::now() { &shared.clipboard_notice } else { "" },
                        shared.clipboard_scroll,
                    );
                }
            }
        }
        self.canvas.present(w.round() as i32, h.round() as i32);
    }

    pub fn toggle(&mut self) {
        if self.expanded {
            self.collapse();
        } else {
            self.expand();
        }
    }

    pub fn expand(&mut self) {
        if self.expanded {
            return;
        }
        self.expanded = true;
        self.hover_module = None;
        self.hover_index = None;
        let (w, h) = self.expanded_size();
        self.target_width = w as f32;
        self.target_height = h as f32;
        // 记下展开瞬间的前台窗口；用户点到别处就按失焦收起。
        self.focus_hwnd = Some(unsafe { GetForegroundWindow() });
        self.begin_anim();
    }

    pub fn collapse(&mut self) {
        if !self.expanded {
            return;
        }
        self.expanded = false;
        self.focus_hwnd = None;
        self.target_width = self.collapsed_width;
        self.target_height = self.metrics.capsule_height as f32;
        self.begin_anim();
    }

    /// 200ms 轮询：展开期间切走前台或在胶囊外按下鼠标，都恢复胶囊态。
    /// 胶囊是 NOACTIVATE 浮层，本身不会收到 WM_KILLFOCUS；而且点击同一应用内部
    /// 不会改变前台窗口，所以还要单独看「胶囊外的按键」。
    pub fn check_focus_loss(&mut self) -> bool {
        if !self.expanded {
            return false;
        }
        let focus_changed = self
            .focus_hwnd
            .map(|base| unsafe { GetForegroundWindow() } != base)
            .unwrap_or(false);
        let w = self.current_width.round() as i32;
        let h = self.current_height.round() as i32;
        let x = self.center_x - w / 2;
        let y = self.capsule_top();
        let (sx, sy) = cursor_screen();
        let outside = sx < x || sx > x + w || sy < y || sy > y + h;
        let mouse_down = unsafe { GetAsyncKeyState(0x01) as u16 & 0x8000 != 0 }
            || unsafe { GetAsyncKeyState(0x02) as u16 & 0x8000 != 0 };
        if !focus_changed && !(outside && mouse_down) {
            return false;
        }
        self.collapse();
        true
    }

    /// 记录本次动画起点：从当前中间值出发，连续切换模块也不会跳变。
    pub fn begin_anim(&mut self) {
        self.from_width = self.current_width;
        self.from_height = self.current_height;
        self.anim.restart();
    }

    /// 宽高按固定时长缓动插值，每帧重新居中；返回 true 表示还在动画。
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        let t = self.anim.progress(now);
        let e = ease_out_cubic(t);
        self.current_width = lerp(self.from_width, self.target_width, e);
        self.current_height = lerp(self.from_height, self.target_height, e);
        self.place();
        // t 钳到 [0,1] 后 e==1 即到终点。
        t < 1.0
    }
}

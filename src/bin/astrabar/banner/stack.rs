use super::*;

/// 逐帧阶段的定时器间隔（60fps）。
const FRAME_MS: u32 = 16;

/// 右下角堆叠的通知中心。一个分层窗口 + 一块画布，全模块共用。
pub struct BannerStack {
    pub hwnd: HWND,
    pub scale: f32,
    pub canvas_w: i32,
    pub canvas_h: i32,
    pub fonts: Option<Fonts>,
    pub canvas: Option<Canvas>,
    pub items: Vec<NoticeItem>,
    /// 已弹过的 id；进程内去重，避免同一预警每 10 分钟重复打扰。
    pub seen: HashSet<String>,
    /// 点击卡片主体后待主程序执行的跳转，由 take_click 取走。
    pub pending_click: Option<NoticeAction>,
    /// 右下角留白：默认避开 64px Dock，Dock 整体缩放后由主程序同步成新的高度。
    pub bottom_margin: i32,
}

impl BannerStack {
    pub fn new(hwnd: HWND, dpi: u32) -> Self {
        let scale = (dpi.max(48) as f32) / 96.0;
        let canvas_w = (DESIGN_CARD_W * scale).round() as i32;
        // 按最坏情况（每张卡正文都占满 MAX_BODY_ROWS 行）一次分配，开合/增减不重建 DIB。
        let max_card_h = DESIGN_CARD_H
            + (MAX_BODY_ROWS.saturating_sub(2)) as f32 * DESIGN_BODY_LINE;
        let canvas_h = (max_card_h * scale * MAX_STACK as f32
            + DESIGN_CARD_GAP * scale * (MAX_STACK - 1) as f32)
            .round() as i32;
        Self {
            hwnd,
            scale,
            canvas_w,
            canvas_h,
            fonts: None,
            canvas: None,
            items: Vec::new(),
            seen: HashSet::new(),
            pending_click: None,
            bottom_margin: (DESIGN_BOTTOM_MARGIN * scale).round() as i32,
        }
    }

    /// 画布按需分配：没有通知时不占 DIB，第一条投递时才建，之后一路复用。
    pub fn ensure_canvas(&mut self) {
        if self.canvas.is_some() {
            return;
        }
        match (Fonts::new(self.scale), Canvas::new(self.hwnd, self.canvas_w, self.canvas_h)) {
            (Ok(fonts), Ok(canvas)) => {
                self.fonts = Some(fonts);
                self.canvas = Some(canvas);
            }
            (fonts, canvas) => {
                // 任一失败都不保留半成品；下次投递再试。
                drop(fonts);
                drop(canvas);
                eprintln!("banner canvas init failed");
            }
        }
    }

    /// Dock 缩放后同步横幅底部留白，避免卡片压在变高的 Dock 上。
    pub fn set_bottom_margin(&mut self, margin: i32) {
        self.bottom_margin = margin.max(0);
    }

    /// 主屏右下角定位。x/y 由调用方给的显示器矩形决定，多屏时只占当前屏。
    pub fn place(&self, monitor: &Monitor) {
        let w = self.canvas_w;
        let h = self.canvas_h;
        let x = monitor.right - w - (DESIGN_RIGHT_MARGIN * self.scale).round() as i32;
        let y = monitor.bottom - h - self.bottom_margin;
        place_overlay(self.hwnd, x, y, w, h);
    }

    /// 正文可用宽度：图标 + 左右内边距 + 关闭按钮都让开。
    pub fn body_width(&self) -> f32 {
        let s = self.scale;
        DESIGN_CARD_W * s - DESIGN_ICON * s - DESIGN_PAD * s * 3.0 - 14.0 * s - DESIGN_CLOSE * s
    }

    /// 按正文宽度把通知折行；折行结果决定卡片高度。measure 失败时退化为按字符数估算。
    pub fn layout(&self, notice: &Notice) -> (Vec<String>, f32) {
        let width = self.body_width();
        let s = self.scale;
        let rows = match (self.canvas.as_ref(), self.fonts.as_ref()) {
            (Some(canvas), Some(fonts)) => wrap_rows(canvas, fonts, &notice.lines, width),
            _ => wrap_rows_approx(&notice.lines, width, 14.0 * s),
        };
        // 原卡片高度恰好容纳两行正文 + 页脚；多出来的行数累加行高。
        let extra = rows.len().saturating_sub(2) as f32 * DESIGN_BODY_LINE * s;
        let card_h = DESIGN_CARD_H * s + extra;
        (rows, card_h)
    }

    /// 第 i 张卡片的顶边 y（i=0 在画布底部）。绘制与命中共用同一几何。
    pub fn card_top(&self, i: usize) -> f32 {
        let gap = DESIGN_CARD_GAP * self.scale;
        let mut top = self.canvas_h as f32 - self.items[i].card_h;
        for item in self.items.iter().take(i) {
            top -= item.card_h + gap;
        }
        top
    }

    /// 投递一条通知。返回 false 表示被去重丢弃（同 id 已弹过）。
    pub fn push(&mut self, notice: Notice) -> bool {
        if notice.id.is_empty() || !self.seen.insert(notice.id.clone()) {
            return false;
        }
        self.ensure_canvas();
        let (body_rows, card_h) = self.layout(&notice);
        // 正文短的排在底部：新通知出现时不挪动旧通知的视觉位置。
        self.items.push(NoticeItem {
            notice,
            born: Instant::now(),
            closing_at: None,
            body_rows,
            card_h,
        });
        if self.items.len() > MAX_STACK {
            self.items.remove(0);
        }
        let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
        true
    }

    /// 取走点击卡片后待执行的跳转动作（只取一次，避免重复触发）。
    pub fn take_click(&mut self) -> Option<NoticeAction> {
        self.pending_click.take()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 横幅窗口自己的消息处理；返回 Some 表示已消费。
    pub fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_TIMER => {
                if wparam.0 == BANNER_TIMER_ID {
                    if !self.tick() {
                        let _ = unsafe { KillTimer(Some(hwnd), BANNER_TIMER_ID) };
                    }
                    return Some(LRESULT(0));
                }
                None
            }
            WM_LBUTTONDOWN => {
                // 点右上角 × 关掉对应卡片；点主体则记下跳转动作交给主程序。
                let raw = lparam.0 as i32;
                let (sx, sy) = (raw & 0xFFFF, (raw >> 16) & 0xFFFF);
                if self.hit_close(sx, sy) {
                    let _ = unsafe { SetTimer(Some(hwnd), BANNER_TIMER_ID, 16, None) };
                } else if let Some(action) = self.hit_card(sx, sy) {
                    if action != NoticeAction::None {
                        self.pending_click = Some(action);
                    }
                }
                Some(LRESULT(0))
            }
            WM_NCHITTEST => {
                let raw = lparam.0 as i32;
                let mut pt = POINT { x: raw & 0xFFFF, y: (raw >> 16) & 0xFFFF };
                let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
                // 只有卡片实体区吃点击，透明留白透传给下面的窗口。
                let inside = self.contains_point(pt.x, pt.y);
                Some(LRESULT(if inside { HTCLIENT as isize } else { HTTRANSPARENT as isize }))
            }
            _ => None,
        }
    }

    /// 每帧推进动画；返回 true 表示仍有内容需要继续重绘。
    ///
    /// 帧调度按阶段动态调频——滑入/淡出期 16ms 高频 + 逐帧重绘，
    /// 停留期画面静止则跳过 draw，定时器一次性长睡到下一个阶段切换点。
    pub fn tick(&mut self) -> bool {
        let now = Instant::now();
        self.items.retain(|item| item.progress(now).is_some());
        if self.items.is_empty() {
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            // 空闲时把 DIB 与字体一起释放，和设置页一样不占常驻内存；
            // 下一条通知投递时 ensure_canvas 再按需重建。
            self.canvas = None;
            self.fonts = None;
            return false;
        }
        let animating = self.items.iter().any(|item| item.frame_animating(now));
        if animating {
            self.draw();
            let _ = unsafe { SetTimer(Some(self.hwnd), BANNER_TIMER_ID, FRAME_MS, None) };
        } else {
            // 停留期：睡到最近的阶段边界再恢复 16ms。+1ms 保证醒来时已越界
            //（定时器粒度是「不早于」，卡边界醒来会再睡一次才进入淡出）。
            let wake = self
                .items
                .iter()
                .filter_map(|item| item.next_wake(now))
                .min();
            let ms = wake
                .map(|t| t.saturating_duration_since(now).as_millis() as u32 + 1)
                .unwrap_or(FRAME_MS)
                .max(1);
            let _ = unsafe { SetTimer(Some(self.hwnd), BANNER_TIMER_ID, ms, None) };
        }
        true
    }

    /// 用户点右上角 ×；返回是否命中。
    pub fn hit_close(&mut self, x: i32, y: i32) -> bool {
        let s = self.scale;
        let close = DESIGN_CLOSE * s;
        let pad = DESIGN_PAD * s;
        for i in 0..self.items.len() {
            let top = self.card_top(i);
            let cx = self.canvas_w as f32 - pad - close / 2.0;
            let cy = top + pad + close / 2.0;
            if (x as f32) >= cx - close / 2.0
                && (x as f32) <= cx + close / 2.0
                && (y as f32) >= cy - close / 2.0
                && (y as f32) <= cy + close / 2.0
            {
                let now = Instant::now();
                self.items[i].closing_at = Some(now);
                return true;
            }
        }
        false
    }

    /// 点在卡片主体上：返回该通知声明的跳转动作。
    pub fn hit_card(&self, x: i32, y: i32) -> Option<NoticeAction> {
        let card_w = DESIGN_CARD_W * self.scale;
        if (x as f32) < 0.0 || (x as f32) > card_w {
            return None;
        }
        for i in 0..self.items.len() {
            let top = self.card_top(i);
            if (y as f32) >= top && (y as f32) <= top + self.items[i].card_h {
                return Some(self.items[i].notice.action.clone());
            }
        }
        None
    }

    /// 是否点在任意卡片上（用于 NCHITTEST 决定是否透传点击）。
    pub fn contains_point(&self, _x: i32, y: i32) -> bool {
        for i in 0..self.items.len() {
            let top = self.card_top(i);
            if (y as f32) >= top && (y as f32) <= top + self.items[i].card_h {
                return true;
            }
        }
        false
    }

    /// 把全部堆叠卡片画进同一块画布。
    pub fn draw(&mut self) {
        astrabar::perf_scope!("banner.draw");
        let (Some(canvas), Some(fonts)) = (self.canvas.as_ref(), self.fonts.as_ref()) else {
            return;
        };
        canvas.clear();
        let s = self.scale;
        let card_w = DESIGN_CARD_W * s;
        let radius = DESIGN_RADIUS * s;
        let pad = DESIGN_PAD * s;
        let icon_size = DESIGN_ICON * s;
        let now = Instant::now();

        for (i, item) in self.items.iter().enumerate() {
            let Some(progress) = item.progress(now) else { continue };
            // 滑入：从右往左偏移 + 淡入；越新的卡片越靠下。
            // 与胶囊共用 ease-out cubic。
            let eased = ease_out_cubic(progress);
            let slide = (1.0 - eased) * 26.0 * s;
            let card_h = item.card_h;
            let top = self.card_top(i);
            let x = slide;
            let alpha = eased;

            canvas.fill_rounded_rect(
                x,
                top,
                card_w,
                card_h,
                radius,
                with_alpha(CARD_BG(), alpha),
            );
            // 一圈很淡的描边，靠 fill_rect 画四条细边（GDI+ 无现成 stroke round rect）。
            canvas.fill_rect(x + radius, top, card_w - radius * 2.0, 1.0, with_alpha(CARD_BORDER(), alpha));
            canvas.fill_rect(x + radius, top + card_h - 1.0, card_w - radius * 2.0, 1.0, with_alpha(CARD_BORDER(), alpha));

            let close = DESIGN_CLOSE * s;
            let ix = x + pad;
            let iy = top + (card_h - icon_size) / 2.0;
            canvas.fill_rounded_rect(ix, iy, icon_size, icon_size, 13.0 * s, with_alpha(item.notice.accent, alpha));
            draw_glyph(canvas, fonts, item.notice.icon, ix, iy, icon_size, alpha, item.notice.accent);

            let tx = ix + icon_size + 14.0 * s;
            let text_w = card_w - (tx - x) - pad * 2.0 - close;
            canvas.draw_text(
                &item.notice.title,
                tx,
                top + 10.0 * s,
                text_w,
                27.0 * s,
                fonts.notice_title,
                fonts.format,
                with_alpha(TITLE_COLOR(), alpha),
            );
            // 正文按卡片宽度折行，最多 MAX_BODY_ROWS 行，字号比标题小一档。
            for (row, line) in item.body_rows.iter().enumerate() {
                canvas.draw_text(
                    line,
                    tx,
                    top + (DESIGN_BODY_TOP + row as f32 * DESIGN_BODY_LINE) * s,
                    text_w,
                    (DESIGN_BODY_LINE + 1.0) * s,
                    fonts.notice_body,
                    fonts.format,
                    with_alpha(BODY_COLOR(), alpha),
                );
            }
            if !item.notice.footer.is_empty() {
                canvas.draw_text(
                    &item.notice.footer,
                    tx,
                    top + card_h - DESIGN_FOOTER_H * s,
                    text_w,
                    19.0 * s,
                    fonts.notice_footer,
                    fonts.format,
                    with_alpha(FOOTER_COLOR(), alpha),
                );
            }

            // 右上角关闭 ×：两条细线，hover 无需额外状态即可点中。
            let cx = x + card_w - pad - close / 2.0;
            let cy = top + pad + close / 2.0;
            let r = close / 2.0 - 4.0 * s;
            canvas.draw_line(cx - r, cy - r, cx + r, cy + r, with_alpha(CLOSE_COLOR(), alpha), 1.5 * s);
            canvas.draw_line(cx - r, cy + r, cx + r, cy - r, with_alpha(CLOSE_COLOR(), alpha), 1.5 * s);
        }
        let (w, h) = (self.canvas_w, self.canvas_h);
        canvas.present(w, h);
    }
}

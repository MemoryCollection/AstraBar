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
    /// 鼠标悬停在第几张卡的关闭 × 上；仅用于绘制反馈，不参与命中。
    pub hover_close: Option<usize>,
    /// 鼠标悬停在第几张卡的「查看详情」按钮上；仅用于绘制反馈。
    pub hover_cta: Option<usize>,
    /// 是否已向系统登记 WM_MOUSELEAVE 跟踪，避免每次 WM_MOUSEMOVE 重复登记。
    pub leave_tracked: bool,
    /// 右下角留白：默认避开 64px Dock，Dock 整体缩放后由主程序同步成新的高度。
    pub bottom_margin: i32,
    /// 外观主题：与胶囊/Dock 同源，主程序热加载时同步进来，决定卡片底材走哪套绘制。
    pub ui_theme: crate::settings::UiTheme,
}

impl BannerStack {
    /// 画布尺寸与默认底部留白，只从 scale 推一次，初始化和 DPI 重建共用。
    pub(crate) fn geometry(scale: f32) -> (i32, i32, i32) {
        // 画布左右各留阴影空间，卡片本体从 pad_x 起画；宽度仍按卡片算边距。
        let pad_x = DESIGN_SHADOW_PAD * scale;
        let canvas_w = ((DESIGN_CARD_W + DESIGN_SHADOW_PAD * 2.0) * scale).round() as i32;
        // 按最坏情况（每张卡正文都占满 MAX_BODY_ROWS 行）一次分配，开合/增减不重建 DIB。
        let max_card_h = DESIGN_CARD_H
            + (MAX_BODY_ROWS.saturating_sub(1)) as f32 * DESIGN_BODY_LINE;
        let canvas_h = (max_card_h * scale * MAX_STACK as f32
            + DESIGN_CARD_GAP * scale * (MAX_STACK - 1) as f32
            + pad_x + pad_x)
            .round() as i32;
        (canvas_w, canvas_h, (DESIGN_BOTTOM_MARGIN * scale).round() as i32)
    }

    pub fn new(hwnd: HWND, dpi: u32) -> Self {
        let scale = (dpi.max(48) as f32) / 96.0;
        let (canvas_w, canvas_h, bottom_margin) = Self::geometry(scale);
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
            hover_close: None,
            hover_cta: None,
            leave_tracked: false,
            bottom_margin,
            ui_theme: crate::settings::load_ui_theme(),
        }
    }

    /// 主题热加载：与胶囊/Dock 同步外观主题，有可见卡片时立即重绘。
    pub fn set_theme(&mut self, theme: crate::settings::UiTheme) {
        if self.ui_theme == theme {
            return;
        }
        self.ui_theme = theme;
        if !self.items.is_empty() {
            self.draw();
        }
    }

    /// 系统 DPI 变化且开关开启时重建：字体、画布、折行与卡片高度全部按新 scale 重算，
    /// 保留当前通知和动画进度；开关关闭时主程序不会调用它，横幅维持原尺寸。
    pub fn rescale(&mut self, dpi: u32) {
        let scale = (dpi.max(48) as f32) / 96.0;
        if (scale - self.scale).abs() < 0.001 {
            return;
        }
        // 先释放旧字体/画布，ensure_canvas 才不会复用旧 scale 的 DIB 与字体。
        self.canvas = None;
        self.fonts = None;
        self.scale = scale;
        let (canvas_w, canvas_h, bottom_margin) = Self::geometry(scale);
        self.canvas_w = canvas_w;
        self.canvas_h = canvas_h;
        self.bottom_margin = bottom_margin;
        if !self.items.is_empty() {
            // 先按新缩放算好折行（纯查询），再写回 items；避免同时借用 self 与 items。
            let layouts: Vec<_> = self.items.iter().map(|item| self.layout(&item.notice)).collect();
            self.ensure_canvas();
            for (item, (title, rows, card_h)) in self.items.iter_mut().zip(layouts) {
                item.title_text = title;
                item.body_rows = rows;
                item.card_h = card_h;
            }
            // hover 命中点是按旧 DPI 算的，缩放后直接清掉，等下一次鼠标移动重算。
            self.hover_close = None;
            self.hover_cta = None;
            self.draw();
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
        // 画布左侧多了 pad_x 投影空间，窗口整体左移，让卡片本体距屏幕右边缘的留白不变。
        let pad_x = (DESIGN_SHADOW_PAD * self.scale).round() as i32;
        let x = monitor.right - w - (DESIGN_RIGHT_MARGIN * self.scale).round() as i32 + pad_x;
        let y = monitor.bottom - h - self.bottom_margin + pad_x;
        place_overlay(self.hwnd, x, y, w, h);
    }

    /// 正文可用宽度：图标 + 左右内边距 + 右侧「查看详情」与关闭 × 都让开。
    pub fn body_width(&self) -> f32 {
        let s = self.scale;
        DESIGN_CARD_W * s
            - DESIGN_ICON * s
            - DESIGN_PAD * s * 2.0
            - 14.0 * s
            - DESIGN_CTA_W * s
            - DESIGN_CTA_GAP * s
            - DESIGN_CLOSE * s
    }

    /// 第 i 张卡右侧「查看详情」胶囊按钮的中心（物理像素），绘制与命中共用。
    pub(crate) fn cta_center(&self, i: usize) -> (f32, f32) {
        let s = self.scale;
        let pad = DESIGN_PAD * s;
        let close = DESIGN_CLOSE * s;
        let gap = DESIGN_CTA_GAP * s;
        let cta_w = DESIGN_CTA_W * s;
        // 从右往左排：关闭 × → 间距 → 胶囊按钮。
        let cx = self.card_x(0.0) + DESIGN_CARD_W * s - pad - close - gap - cta_w / 2.0;
        // 与标题行齐平（参考图按钮贴着标题一行的右侧），不随正文行数增加而下移。
        let cy = self.card_top(i) + (DESIGN_TITLE_TOP + DESIGN_TITLE_H / 2.0) * s;
        (cx, cy)
    }

    /// 点在哪个「查看详情」按钮上（纯查询，无副作用）。
    pub(crate) fn cta_at(&self, sx: i32, sy: i32) -> Option<usize> {
        let cta_w = DESIGN_CTA_W * self.scale;
        let cta_h = DESIGN_CTA_H * self.scale;
        (0..self.items.len()).find(|&i| {
            let (cx, cy) = self.cta_center(i);
            let x = sx as f32;
            let y = sy as f32;
            (x - cx).abs() <= cta_w / 2.0 && (y - cy).abs() <= cta_h / 2.0
        })
    }

    /// 标题压单行、正文按宽度折行；折行结果决定卡片高度。measure 失败时退化为按字符数估算。
    pub fn layout(&self, notice: &Notice) -> (String, Vec<String>, f32) {
        let width = self.body_width();
        let s = self.scale;
        let (title, rows) = match (self.canvas.as_ref(), self.fonts.as_ref()) {
            (Some(canvas), Some(fonts)) => (
                fit_title(canvas, fonts, &notice.title, width),
                wrap_rows(canvas, fonts, &notice.lines, width),
            ),
            _ => (
                fit_title_approx(&notice.title, width, 17.0 * s),
                wrap_rows_approx(&notice.lines, width, 13.0 * s),
            ),
        };
        // 高度由各段显式相加：正文顶 + N 行正文 + 行后间距 + 页脚 + 底部内边距。
        // DESIGN_CARD_H 是这个公式在 N=1 时的基准值，仅用于画布按最坏情况预分配。
        let card_h = (DESIGN_BODY_TOP
            + rows.len().max(1) as f32 * DESIGN_BODY_LINE
            + DESIGN_FOOTER_GAP
            + DESIGN_FOOTER_H
            + DESIGN_PAD) * s;
        debug_assert!(
            ((DESIGN_BODY_TOP + DESIGN_BODY_LINE + DESIGN_FOOTER_GAP + DESIGN_FOOTER_H + DESIGN_PAD)
                - DESIGN_CARD_H).abs() < 0.01,
            "DESIGN_CARD_H 应与单行高度公式一致"
        );
        (title, rows, card_h)
    }

    /// 第 i 张卡片的顶边 y（i=0 在画布底部）。绘制与命中共用同一几何。
    /// 底部留出 pad_x 容纳向下偏移的投影，卡片不被压在画布边缘。
    pub fn card_top(&self, i: usize) -> f32 {
        let gap = DESIGN_CARD_GAP * self.scale;
        let pad = DESIGN_SHADOW_PAD * self.scale;
        let mut top = self.canvas_h as f32 - pad - self.items[i].card_h;
        for item in self.items.iter().take(i) {
            top -= item.card_h + gap;
        }
        top
    }

    /// 卡片本体的左边缘 x（含滑入偏移前的基准）；画布左侧留出阴影空间。
    pub(crate) fn card_x(&self, slide: f32) -> f32 {
        DESIGN_SHADOW_PAD * self.scale + slide
    }

    /// 第 i 张卡右上角关闭 × 的中心（物理像素），绘制与命中共用同一几何。
    pub(crate) fn close_center(&self, i: usize) -> (f32, f32) {
        let s = self.scale;
        let close = DESIGN_CLOSE * s;
        let pad = DESIGN_PAD * s;
        let cx = self.card_x(0.0) + DESIGN_CARD_W * s - pad - close / 2.0;
        let cy = self.card_top(i) + pad + close / 2.0;
        (cx, cy)
    }

    /// 点在哪个关闭 × 上（纯查询，无副作用）；hover 反馈与点击共用。
    pub(crate) fn close_at(&self, sx: i32, sy: i32) -> Option<usize> {
        let close = DESIGN_CLOSE * self.scale;
        let half = close / 2.0;
        (0..self.items.len()).find(|&i| {
            let (cx, cy) = self.close_center(i);
            let x = sx as f32;
            let y = sy as f32;
            (x - cx).abs() <= half && (y - cy).abs() <= half
        })
    }

    /// 投递一条通知。返回 false 表示被去重丢弃（同 id 已弹过）。
    pub fn push(&mut self, notice: Notice) -> bool {
        if notice.id.is_empty() || !self.seen.insert(notice.id.clone()) {
            return false;
        }
        self.ensure_canvas();
        let (title_text, body_rows, card_h) = self.layout(&notice);
        // 正文短的排在底部：新通知出现时不挪动旧通知的视觉位置。
        self.items.push(NoticeItem {
            notice,
            born: Instant::now(),
            closing_at: None,
            title_text,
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
                // 右上角 × 关闭；右侧「查看详情」按钮或卡片主体触发跳转，都交给主程序。
                let raw = lparam.0 as i32;
                let (sx, sy) = (raw & 0xFFFF, (raw >> 16) & 0xFFFF);
                if self.hit_close(sx, sy) {
                    let _ = unsafe { SetTimer(Some(hwnd), BANNER_TIMER_ID, 16, None) };
                } else if let Some(i) = self.cta_at(sx, sy) {
                    self.pending_click = Some(self.items[i].notice.action.clone());
                } else if let Some(action) = self.hit_card(sx, sy) {
                    if action != NoticeAction::None {
                        self.pending_click = Some(action);
                    }
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                // 关闭 × 与「查看详情」的 hover 反馈：只在命中变化时重绘，不逐帧刷。
                if !self.leave_tracked {
                    crate::track_leave(hwnd);
                    self.leave_tracked = true;
                }
                let raw = lparam.0 as i32;
                let (sx, sy) = (raw & 0xFFFF, (raw >> 16) & 0xFFFF);
                let next_close = self.close_at(sx, sy);
                let next_cta = self.cta_at(sx, sy);
                if next_close != self.hover_close || next_cta != self.hover_cta {
                    self.hover_close = next_close;
                    self.hover_cta = next_cta;
                    self.draw();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.leave_tracked = false;
                if self.hover_close.take().is_some() || self.hover_cta.take().is_some() {
                    self.draw();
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
        if let Some(i) = self.close_at(x, y) {
            self.items[i].closing_at = Some(Instant::now());
            self.hover_close = None;
            self.hover_cta = None;
            return true;
        }
        false
    }

    /// 点在卡片主体上：返回该通知声明的跳转动作。
    pub fn hit_card(&self, x: i32, y: i32) -> Option<NoticeAction> {
        let card_w = DESIGN_CARD_W * self.scale;
        let card_x = self.card_x(0.0);
        if (x as f32) < card_x || (x as f32) > card_x + card_w {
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
            let x = self.card_x(slide);
            let alpha = eased;

            // 浮层底材：经典走柔和投影 + 圆角纯色 + 一圈描边；
            // 拟态保留同样的投影与几何，底材换成彩色渐变 + 冷暖辉光 + 亮描边。
            // 各层颜色按动画 alpha 淡入淡出。
            if self.ui_theme == crate::settings::UiTheme::Morphism {
                crate::render::morphism::morphism_card(
                    canvas,
                    x,
                    top,
                    card_w,
                    card_h,
                    radius,
                    s,
                    with_alpha(SHADOW_FAR(), alpha),
                    with_alpha(SHADOW_NEAR(), alpha),
                    with_alpha(MORPH_FILL_TOP(), alpha),
                    with_alpha(MORPH_FILL_BOTTOM(), alpha),
                    with_alpha(MORPH_GLOW_COOL(), alpha),
                    with_alpha(MORPH_GLOW_WARM(), alpha),
                    with_alpha(MORPH_EDGE(), alpha),
                    with_alpha(MORPH_TOP_EDGE(), alpha),
                    with_alpha(MORPH_SHEEN_TOP(), alpha),
                );
            } else {
                crate::render::paint::float_card(
                    canvas,
                    x,
                    top,
                    card_w,
                    card_h,
                    radius,
                    s,
                    with_alpha(SHADOW_FAR(), alpha),
                    with_alpha(SHADOW_NEAR(), alpha),
                    with_alpha(CARD_BG(), alpha),
                    with_alpha(CARD_BORDER(), alpha),
                );
            }

            let close = DESIGN_CLOSE * s;
            let ix = x + pad;
            // 图标上沿对齐标题绘制框上沿，视觉上图标与标题齐头。
            // 参考图是白色圆角底板 + 彩色图形（不再是彩色底 + 白字形）。
            let iy = top + DESIGN_TITLE_TOP * s;
            canvas.fill_rounded_rect(ix, iy, icon_size, icon_size, DESIGN_ICON_RADIUS * s, with_alpha(ICON_TILE(), alpha));
            draw_glyph(canvas, fonts, item.notice.icon, ix, iy, icon_size, alpha, item.notice.accent);

            let tx = ix + icon_size + 14.0 * s;
            // 文字区右边界给「查看详情」按钮 + 关闭 × 留出空间。
            let text_w = card_w - (tx - x) - pad - DESIGN_CTA_W * s - DESIGN_CTA_GAP * s - close;
            canvas.draw_text(
                &item.title_text,
                tx,
                top + DESIGN_TITLE_TOP * s,
                text_w,
                DESIGN_TITLE_H * s,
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
            // 页脚改成参考图的「来自：xxx」灰色来源说明，不画分隔线、不再伪装成链接
            //（跳转交给右侧胶囊按钮）。source 为空时回退到旧 footer 字段，兼容未迁移的调用。
            let source_text = if !item.notice.source.is_empty() {
                Some(format!("来自：{}", item.notice.source))
            } else if !item.notice.footer.is_empty() {
                Some(item.notice.footer.clone())
            } else {
                None
            };
            if let Some(footer_text) = source_text {
                canvas.draw_text(
                    &footer_text,
                    tx,
                    top + card_h - (DESIGN_PAD + DESIGN_FOOTER_H) * s,
                    text_w,
                    DESIGN_FOOTER_H * s,
                    fonts.notice_footer,
                    fonts.format,
                    with_alpha(FOOTER_COLOR(), alpha),
                );
            }

            // 右侧「查看详情」胶囊按钮：仅在该通知声明了跳转动作时显示，垂直居中。
            // 胶囊是浅色毛玻璃底 + 描边 + 灰字，hover 提亮一档。
            if item.notice.action != NoticeAction::None {
                let cta_w = DESIGN_CTA_W * s;
                let cta_h = DESIGN_CTA_H * s;
                let (cta_cx, cta_cy) = self.cta_center(i);
                let cta_x = cta_cx - cta_w / 2.0 + slide;
                let cta_y = cta_cy - cta_h / 2.0;
                let hovered = self.hover_cta == Some(i);
                // 两层圆角矩形模拟 1px 描边：外层描边色，内层底色内缩。
                canvas.fill_rounded_rect(
                    cta_x,
                    cta_y,
                    cta_w,
                    cta_h,
                    cta_h / 2.0,
                    with_alpha(CTA_BORDER(), alpha),
                );
                canvas.fill_rounded_rect(
                    cta_x + 1.0,
                    cta_y + 1.0,
                    cta_w - 2.0,
                    cta_h - 2.0,
                    cta_h / 2.0 - 1.0,
                    with_alpha(if hovered { CTA_HOVER_BG() } else { CTA_BG() }, alpha),
                );
                canvas.draw_text(
                    "查看详情",
                    cta_x,
                    cta_y,
                    cta_w,
                    cta_h,
                    fonts.notice_footer,
                    fonts.center_format,
                    with_alpha(CTA_TEXT(), alpha),
                );
            }

            // 右上角关闭 ×：hover 时垫一个圆形底色并提亮笔触，给出明确的反馈。
            // 绘制中心跟随滑入偏移 x，命中检测用稳定态 close_center（停留期两者重合）。
            let cx = x + card_w - pad - close / 2.0;
            let cy = top + pad + close / 2.0;
            let r = close / 2.0 - 4.0 * s;
            let hovered = self.hover_close == Some(i);
            if hovered {
                canvas.fill_rounded_rect(
                    cx - close / 2.0,
                    cy - close / 2.0,
                    close,
                    close,
                    close / 2.0,
                    with_alpha(CARD_BORDER(), alpha),
                );
            }
            let stroke = with_alpha(if hovered { CLOSE_HOVER_COLOR() } else { CLOSE_COLOR() }, alpha);
            canvas.draw_line(cx - r, cy - r, cx + r, cy + r, stroke, 1.5 * s);
            canvas.draw_line(cx - r, cy + r, cx + r, cy - r, stroke, 1.5 * s);
        }
        let (w, h) = (self.canvas_w, self.canvas_h);
        canvas.present(w, h);
    }
}

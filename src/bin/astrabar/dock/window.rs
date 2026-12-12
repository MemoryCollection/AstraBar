use super::*;

impl DockWindow {
    pub fn new(
        hwnd: HWND,
        metrics: Metrics,
        monitor: &Monitor,
        zoom: f32,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let fonts = Fonts::new(metrics.scale)?;
        let canvas = Canvas::new(hwnd, metrics.dock_width_max, metrics.dock_height)?;
        let y = monitor.bottom - metrics.dock_height - metrics.px(8.0);
        Ok(Self {
            hwnd,
            dpi: monitor.dpi,
            zoom,
            metrics,
            fonts,
            canvas,
            width: 0,
            x: monitor.left,
            y,
            monitor_left: monitor.left,
            monitor_top: monitor.top,
            monitor_width: monitor.width(),
            monitor_bottom: monitor.bottom,
            hover: None,
            hover_kind: None,
            flyout_watch: None,
            progress: [0.0; SLOT_MAX],
            target: [0.0; SLOT_MAX],
            last_tick: Instant::now(),
            tracking: false,
            press: None,
            dragging: false,
            drop_at: None,
            drag_from: None,
        })
    }

    /// DPI 或设置页缩放变了：重建字体和画布，重新贴到屏幕底部居中。
    /// 两者最终都汇到同一个 Metrics::scale，所以 Dock 内部所有尺寸一起等比变化。
    pub fn apply_metrics(&mut self) -> Result<(), String> {
        let metrics = Metrics::new(self.dpi, self.zoom);
        if (metrics.scale - self.metrics.scale).abs() < 0.001 {
            return Ok(());
        }
        // 旧守位线程拿着旧锚点，必须先停掉，否则会把浮窗往回拽。
        invalidate_flyout_watches();
        self.flyout_watch = None;
        let fonts = Fonts::new(metrics.scale)?;
        let canvas = Canvas::new(self.hwnd, metrics.dock_width_max, metrics.dock_height)?;
        self.metrics = metrics;
        self.fonts = fonts;
        self.canvas = canvas;
        self.y = self.monitor_bottom - metrics.dock_height - metrics.px(8.0);
        self.width = 0; // 置空让 ensure_width 重新算宽度和位置
        Ok(())
    }

    /// 显示器 DPI 变化（WM_DPICHANGED）。
    pub fn rescale(&mut self, dpi: u32) -> Result<(), String> {
        if dpi == self.dpi {
            return Ok(());
        }
        self.dpi = dpi;
        self.apply_metrics()
    }

    /// 设置页修改 Dock 缩放后的热加载入口。
    pub fn set_zoom(&mut self, zoom: f32) -> Result<(), String> {
        if (zoom - self.zoom).abs() < 0.001 {
            return Ok(());
        }
        self.zoom = zoom;
        self.apply_metrics()
    }

    /// 运行程序与托盘之间的分隔宽度。
    /// 有托盘就留线：两侧都有时画在两者之间，去重后运行区为空时退到托盘第一格之前。
    pub fn separator(&self, win: usize, tray: usize) -> f32 {
        let _ = win;
        if tray > 0 {
            self.metrics.slot_gap * 1.6
        } else {
            0.0
        }
    }

    /// 面板内容总宽：格宽 + 间隙 + 分隔（含两端固定格）。
    pub fn content_width(&self, win: usize, tray: usize) -> f32 {
        let count = win + tray + 3;
        count as f32 * self.metrics.slot_base
            + count.saturating_sub(1) as f32 * self.metrics.slot_gap
            + self.separator(win, tray)
    }

    pub fn dock_width_for(&self, win: usize, tray: usize) -> i32 {
        let m = self.metrics;
        let want = self.content_width(win.max(1), tray) + (m.dock_pad * 2) as f32;
        // 放大到 200% 时设计宽度可能超过小屏，让屏幕宽度封顶，别把 Dock 顶出画面。
        let max_width = m.dock_width_max.min(self.monitor_width - m.px(16.0));
        (want.round() as i32).clamp(m.dock_min_width.min(max_width), max_width.max(1))
    }

    /// 格数变化时改窗口宽度，并保持屏幕水平居中。返回是否真的改了宽度。
    pub fn ensure_width(&mut self, win: usize, tray: usize) -> bool {
        let want = self.dock_width_for(win, tray);
        if want == self.width {
            return false;
        }
        self.width = want;
        self.x = self.monitor_left + (self.monitor_width - want) / 2;
        place_overlay(self.hwnd, self.x, self.y, want, self.metrics.dock_height);
        true
    }

    /// 算出每一格的种类与左边坐标；格子大小按 progress 由绘制方加。
    /// 顺序固定：开始 → 运行中程序 → 托盘 → 快速设置 → 显示桌面。
    pub fn plan(&self, shared: &Shared) -> (Vec<(SlotKind, f32)>, Option<f32>) {
        let m = self.metrics;
        let (win, tray) = slot_counts(shared);
        let sep = self.separator(win, tray);
        let total = self.content_width(win, tray);
        let mut x = (self.width as f32 - total) / 2.0;
        let mut out = Vec::with_capacity(win + tray + 3);
        let mut sep_x = None;

        out.push((SlotKind::Start, x));
        x += m.slot_base + m.slot_gap;

        for i in 0..win {
            out.push((SlotKind::Window(i), x));
            x += m.slot_base + m.slot_gap;
        }
        // 分隔线画在运行程序与托盘之间；运行区被去重清空时退到托盘第一格之前。
        if sep > 0.0 {
            sep_x = Some(x - m.slot_gap / 2.0 + sep / 2.0);
            x += sep;
        }
        for i in 0..tray {
            out.push((SlotKind::Tray(i), x));
            x += m.slot_base + m.slot_gap;
        }
        x -= m.slot_gap;
        // 固定格：快速设置（两条滑块），再接显示桌面。
        out.push((SlotKind::QuickPanel, x));
        x += m.slot_base + m.slot_gap;
        out.push((SlotKind::ShowDesktop, x));
        (out, sep_x)
    }

    pub fn draw(&mut self, shared: &Shared) {
        astrabar::perf_scope!("dock.draw");
        let m = self.metrics;
        let (win, tray) = slot_counts(shared);
        let count = win + tray;
        self.ensure_width(win, tray);

        self.canvas.clear();
        self.canvas.fill_rounded_rect(
            0.0,
            0.0,
            self.width as f32,
            m.dock_height as f32,
            m.dock_radius,
            COLOR_PANEL,
        );

        if count == 0 {
            // 托盘托管和程序列表都空着时不要画一排空槽位，直接说明原因。
            self.canvas.draw_text(
                "托盘图标未就绪",
                0.0,
                0.0,
                self.width as f32,
                m.dock_height as f32,
                self.fonts.body,
                self.fonts.center_format,
                COLOR_TEXT_FAINT,
            );
            self.canvas.present(self.width, m.dock_height);
            return;
        }

        let (plan, sep_x) = self.plan(shared);
        let base_y = (m.dock_height as f32 - m.slot_base) / 2.0;
        self.paint_body(shared, &plan, sep_x, base_y);
        self.canvas.present(self.width, m.dock_height);
    }

    /// 动画期局部重绘——只重画进度变化的槽位列。
    ///
    /// 原理：DIB 保留上一帧内容，未变化的像素已经预乘过且不再触碰；
    /// clip 限定落墨范围，clear_region（SourceCopy）只擦 clip 区，
    /// 面板与槽位在 clip 内原样重画，present 只预乘 clip 矩形。
    /// 结果与全量重绘逐像素一致，但预乘/落墨工作量从整条 Dock 降到 1~2 格。
    pub fn draw_partial(&mut self, shared: &Shared, changed: &[usize]) {
        astrabar::perf_scope!("dock.draw_partial");
        let m = self.metrics;
        let (win, tray) = slot_counts(shared);
        // 宽度/格数变了说明发生了结构性变化，回退全量重绘保持一致。
        if changed.is_empty() || self.ensure_width(win, tray) || win + tray == 0 {
            self.draw(shared);
            return;
        }
        let (plan, sep_x) = self.plan(shared);
        let base_y = (m.dock_height as f32 - m.slot_base) / 2.0;

        // 变化槽位的并集矩形：整格列 + 指示点都落在 [base_y, base_y+slot_base]。
        let mut rect: Option<(f32, f32, f32, f32)> = None;
        for &i in changed {
            let Some((_, left)) = plan.get(i) else { continue };
            let (x0, y0, x1, y1) = (
                left - 1.0,
                base_y - 1.0,
                left + m.slot_base + 1.0,
                base_y + m.slot_base + 1.0,
            );
            rect = Some(match rect {
                None => (x0, y0, x1, y1),
                Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
            });
        }
        let Some((rx, ry, rx1, ry1)) = rect else { return };
        let (rw, rh) = (rx1 - rx, ry1 - ry);

        self.canvas.push_clip(rx, ry, rw, rh);
        self.canvas.clear_region(0.0, 0.0, self.width as f32, m.dock_height as f32);
        self.canvas.fill_rounded_rect(
            0.0,
            0.0,
            self.width as f32,
            m.dock_height as f32,
            m.dock_radius,
            COLOR_PANEL,
        );
        self.paint_body(shared, &plan, sep_x, base_y);
        self.canvas.pop_clip();

        // 脏区 = clip 矩形本身，绝不外扩：余量区是上一帧已预乘的旧像素，
        // 二次预乘会让半透明像素变暗（预乘是就地破坏性的）。
        self.canvas.set_dirty(rx, ry, rw, rh);
        self.canvas.present(self.width, m.dock_height);
    }

    /// 分隔线 + 插入线 + 全部槽位（不清屏、不 present）。
    /// draw 与 draw_partial 共用同一绘制逻辑，保证两条路径像素一致。
    fn paint_body(&mut self, shared: &Shared, plan: &[(SlotKind, f32)], sep_x: Option<f32>, base_y: f32) {
        let m = self.metrics;

        if let Some(sx) = sep_x {
            let inset = m.slot_base * 0.2;
            self.canvas.fill_rect(
                sx - m.scale * 0.5,
                base_y + inset,
                m.scale.max(1.0),
                m.slot_base - inset * 2.0,
                COLOR_SEPARATOR,
            );
        }

        // 图标不再垫方形背景板：两类图标用同一尺寸，悬停只给一个小小的指示点。
        let drag_index = self.press.and_then(|(kind, _, _)| {
            plan.iter().position(|(k, _)| *k == kind)
        });
        for (index, (kind, left)) in plan.iter().enumerate() {
            let p = self.progress[index];
            let icon_size = m.icon_base + m.icon_grow * p;
            let icon_x = left + (m.slot_base - icon_size) / 2.0;
            let icon_y = base_y + (m.slot_base - icon_size) / 2.0;
            let mut indicator = false;
            match *kind {
                SlotKind::Start => {
                    let side = icon_size * 0.62;
                    let gap = side * 0.12;
                    let cell = (side - gap) / 2.0;
                    let gx = icon_x + (icon_size - side) / 2.0;
                    let gy = icon_y + (icon_size - side) / 2.0;
                    for (cx, cy) in [(0.0, 0.0), (cell + gap, 0.0), (0.0, cell + gap), (cell + gap, cell + gap)] {
                        self.canvas.fill_rect(gx + cx, gy + cy, cell, cell, COLOR_ACTIVE);
                    }
                }
                SlotKind::QuickPanel => {
                    // 两条带滑块的轨道，示意快速设置（亮度/音量）。
                    let w = icon_size * 0.64;
                    let t = (m.scale * 1.6).max(1.5);
                    let gx = icon_x + (icon_size - w) / 2.0;
                    let gy = icon_y + (icon_size - w * 0.62) / 2.0;
                    let row_gap = w * 0.34;
                    // (轨道相对 y, 滑块位置比例)：上下两条滑块错开，读起来像两个独立滑杆。
                    for (dy, knob_ratio) in [(0.0_f32, 0.62_f32), (row_gap, 0.34_f32)] {
                        self.canvas.fill_rounded_rect(gx, gy + dy, w, t, t / 2.0, COLOR_ACTIVE);
                        self.canvas.fill_rounded_rect(
                            gx + w * knob_ratio - t, gy + dy - t / 2.0,
                            t * 2.0, t * 2.0, t, COLOR_TEXT,
                        );
                    }
                }
                SlotKind::ShowDesktop => {
                    let w = icon_size * 0.62;
                    let h = icon_size * 0.52;
                    let gx = icon_x + (icon_size - w) / 2.0;
                    let gy = icon_y + (icon_size - h) / 2.0;
                    let t = m.scale.max(1.0);
                    self.canvas.fill_rect(gx, gy, w, t, COLOR_ACTIVE);
                    self.canvas.fill_rect(gx, gy, t, h, COLOR_ACTIVE);
                    self.canvas.fill_rect(gx + w - t, gy, t, h, COLOR_ACTIVE);
                    self.canvas.fill_rect(gx, gy + h - t, w, t, COLOR_ACTIVE);
                    self.canvas.fill_rect(gx + w * 0.2, gy + h + t * 2.0, w * 0.6, t, COLOR_ACTIVE);
                }
                SlotKind::Window(i) => {
                    let Some(app) = shared.windows.get(i) else { continue };
                    if let Some(icon) = app.icon.as_ref() {
                        self.canvas.draw_icon(icon, icon_x, icon_y, icon_size);
                    }
                    indicator = app.is_active();
                }
                SlotKind::Tray(i) => {
                    let Some(app) = shared.tray.get(i) else { continue };
                    // 灭帧时不画图标，但槽位照常留着，整排位置不动。
                    if app.blink {
                        continue;
                    }
                    if let Some(icon) = app.icon.as_ref() {
                        self.canvas.draw_icon(icon, icon_x, icon_y, icon_size);
                    }
                }
            }
            if indicator || self.hover == Some(index) || (self.dragging && Some(index) == drag_index) {
                let dot_w = m.px(4.0) as f32;
                let dot_h = (m.px(3.0) as f32).max(2.0);
                self.canvas.fill_rounded_rect(
                    left + (m.slot_base - dot_w) / 2.0,
                    base_y + m.slot_base - dot_h - m.px(2.0) as f32,
                    dot_w,
                    dot_h,
                    dot_h / 2.0,
                    COLOR_ACTIVE,
                );
            }
        }
        if self.dragging {
            if let Some(at) = self.drop_at {
                let mark_x = plan.get(at).map(|(_, left)| *left - m.slot_gap / 2.0)
                    .unwrap_or_else(|| self.width as f32 - m.dock_pad as f32);
                self.canvas.fill_rounded_rect(
                    mark_x - m.scale, base_y + m.scale,
                    m.scale * 2.0, m.slot_base - m.scale * 2.0,
                    m.scale, COLOR_ACTIVE,
                );
            }
        }
    }

    /// 命中的格（plan 下标 + 种类）。
    pub fn hit_slot(&self, shared: &Shared, x: i32, y: i32) -> Option<(usize, SlotKind)> {
        let m = self.metrics;
        let top = (m.dock_height as f32 - m.slot_base) / 2.0;
        if (y as f32) < top || (y as f32) > top + m.slot_base {
            return None;
        }
        let (plan, _) = self.plan(shared);
        for (index, (kind, left)) in plan.iter().enumerate() {
            if (x as f32) >= *left && (x as f32) <= *left + m.slot_base {
                return Some((index, *kind));
            }
        }
        None
    }

    /// 左键按下：记录命中格，等抬起或移动阈值决定是否点击/拖动。
    pub fn on_left_down(&mut self, shared: &Shared, x: i32, y: i32) {
        self.press = self.hit_slot(shared, x, y).map(|(i, kind)| (kind, x, i));
        self.dragging = false;
        self.drop_at = None;
        self.drag_from = None;
        if self.press.is_some() {
            let _ = unsafe { SetCapture(self.hwnd) };
        }
    }

    /// 拖动中：算出插入位置，只做视觉反馈；真正换位在抬起时一次完成。
    pub fn on_drag_move(&mut self, shared: &Shared, x: i32) -> bool {
        let Some((source, start_x, src_pos)) = self.press else { return false };
        if !self.dragging && (x - start_x).abs() < self.metrics.px(6.0) {
            return false;
        }
        self.dragging = true;
        self.drag_from = Some(src_pos);
        // 拖托盘时只在托盘段内换位，程序格同理，避免跨区插错。
        let (plan, _) = self.plan(shared);
        let src_pos = plan.iter().position(|(kind, _)| *kind == source);
        let same_kind: Vec<usize> = plan
            .iter()
            .enumerate()
            .filter(|(_, (kind, _))| std::mem::discriminant(kind) == std::mem::discriminant(&source))
            .map(|(i, _)| i)
            .collect();
        let target = same_kind
            .iter()
            .copied()
            .min_by_key(|&i| {
                let (_, left) = plan[i];
                ((left + self.metrics.slot_base / 2.0) - x as f32).abs() as i32
            })
            .unwrap_or_else(|| src_pos.unwrap_or(0));
        if self.drop_at != Some(target) {
            self.drop_at = Some(target);
            return true;
        }
        false
    }

    /// 抬起：返回按下的格与是否发生了拖动。
    pub fn on_left_up(&mut self, _x: i32) -> Option<(SlotKind, bool)> {
        let _ = unsafe { ReleaseCapture() };
        let result = self.press.take().map(|(kind, _, _)| (kind, self.dragging));
        self.dragging = false;
        result
    }

    /// 某个格中心的屏幕坐标（物理像素），给开始菜单作为弹窗锚点。
    pub fn slot_screen_center(&self, shared: &Shared, kind: SlotKind) -> Option<(i32, i32)> {
        let (plan, _) = self.plan(shared);
        let (_, left) = plan.iter().find(|(k, _)| *k == kind)?;
        Some((
            self.x + left.round() as i32 + (self.metrics.slot_base / 2.0).round() as i32,
            self.y + ((self.metrics.dock_height as f32) / 2.0).round() as i32,
        ))
    }

    /// 某个托盘图标槽位的屏幕矩形（物理像素），作为悬停浮窗的锚点。
    /// 用基础槽位而不是放大后的图标矩形：槽位中心是确定性落点，不随动画漂移。
    pub fn tray_slot_rect(&self, shared: &Shared, tray_index: usize) -> Option<Placement> {
        let (plan, _) = self.plan(shared);
        let (_, left) = plan
            .iter()
            .find(|(kind, _)| *kind == SlotKind::Tray(tray_index))?;
        let m = self.metrics;
        let size = m.slot_base.round() as i32;
        let left_px = self.x + left.round() as i32;
        let top_px = self.y + ((m.dock_height as f32 - m.slot_base) / 2.0).round() as i32;
        Some(Placement {
            left: left_px,
            top: top_px,
            right: left_px + size,
            bottom: top_px + size,
        })
    }

    pub fn host_rect(&self) -> Placement {
        let m = self.metrics;
        let inset = m.px(4.0);
        Placement {
            left: self.x + inset,
            top: self.y + inset,
            right: self.x + self.width - inset,
            bottom: self.y + m.dock_height - inset,
        }
    }

    /// 返回 true 表示开始/继续动画。命中的是托盘格时按 Orbit 方案转发悬停：
    /// 先把槽位矩形发布给查询方，再只发一条（槽位中心坐标），并启动一次性浮窗守位；
    /// 中途移动不再补发消息。
    pub fn on_mouse_move(
        &mut self,
        shared: &Shared,
        table: &Arc<IconTable>,
        placements: &Arc<PlacementTable>,
        x: i32,
        y: i32,
    ) -> bool {
        let hit = self.hit_slot(shared, x, y);
        let new_hover = hit.map(|(index, _)| index);
        if new_hover == self.hover {
            return false;
        }
        // 先停掉上一格的守位线程，再给旧格发「离开」（v3 下不投递）、给新格发「进入」。
        self.flyout_watch = None;
        if let Some(SlotKind::Tray(i)) = self.hover_kind {
            // Orbit 方式下离开事件也要带坐标；与原版一样优先用槽位中心。
            let at = self.tray_slot_rect(shared, i)
                .map(|r| r.center())
                .unwrap_or_else(cursor_screen);
            forward_hover(shared, table, i, false, at);
        }
        self.hover = new_hover;
        self.hover_kind = hit.map(|(_, kind)| kind);
        if let Some(SlotKind::Tray(i)) = self.hover_kind {
            if let Some(rect) = self.tray_slot_rect(shared, i) {
                if let Some(app) = shared.tray.get(i) {
                    // 顺序要紧：微信收到 MOUSEMOVE 后会立刻查 GetRect 校验光标是否落在
                    // 自己的图标里；矩形没发布就发消息，它会静默不弹浮窗。
                    placements.set(app.hwnd, app.uid, rect);
                    move_host_to(self.host_rect());
                    forward_hover(shared, table, i, true, rect.center());
                    self.flyout_watch = Some(watch_flyout(app.hwnd, rect, FlyoutSide::Above));
                }
            }
        }
        for i in 0..SLOT_MAX {
            self.target[i] = if Some(i) == new_hover { 1.0 } else { 0.0 };
        }
        self.last_tick = Instant::now();
        true
    }

    pub fn on_mouse_leave(&mut self, shared: &Shared, table: &Arc<IconTable>) {
        self.flyout_watch = None;
        if let Some(SlotKind::Tray(i)) = self.hover_kind {
            // Orbit 方式下离开事件也要带坐标；与原版一样优先用槽位中心。
            let at = self.tray_slot_rect(shared, i)
                .map(|r| r.center())
                .unwrap_or_else(cursor_screen);
            forward_hover(shared, table, i, false, at);
        }
        self.hover = None;
        self.hover_kind = None;
        for target in &mut self.target {
            *target = 0.0;
        }
        self.last_tick = Instant::now();
    }

    /// 推进一帧悬停缩放动画；返回进度发生变化的槽位下标（供局部重绘）。
    /// 空表表示动画结束（progress 全部就位）。
    pub fn tick(&mut self) -> Vec<usize> {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;
        let step = dt / 0.14;
        let mut changed = Vec::new();
        for i in 0..SLOT_MAX {
            let diff = self.target[i] - self.progress[i];
            if diff.abs() > 0.001 {
                self.progress[i] += diff.signum() * step.min(diff.abs());
                changed.push(i);
            } else if self.progress[i] != self.target[i] {
                // 终帧 snap：补齐最后 <0.001 的差值，保证停帧尺寸精确到位。
                self.progress[i] = self.target[i];
                changed.push(i);
            }
        }
        changed
    }
}

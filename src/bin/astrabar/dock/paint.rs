//! Dock 面板与槽位绘制：全量 / 局部两条路径共用同一套底材与内容。

use super::*;

impl DockWindow {
    pub fn draw(&mut self, shared: &Shared) {
        astrabar::perf_scope!("dock.draw");
        let m = self.metrics;
        let (win, tray) = slot_counts(shared);
        let count = win + tray;
        self.ensure_width(win, tray);

        self.canvas.clear();
        self.paint_panel(shared);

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
                palette::text_faint(),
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
        self.paint_panel(shared);
        self.paint_body(shared, &plan, sep_x, base_y);
        self.canvas.pop_clip();

        // 脏区 = clip 矩形本身，绝不外扩：余量区是上一帧已预乘的旧像素，
        // 二次预乘会让半透明像素变暗（预乘是就地破坏性的）。
        self.canvas.set_dirty(rx, ry, rw, rh);
        self.canvas.present(self.width, m.dock_height);
    }

    /// 面板底材：普通主题实色，玻璃主题走与胶囊共用的渐变 + 高光描边。
    /// draw 与 draw_partial 都调用它，局部重绘时外层 clip 仍然有效。
    fn paint_panel(&self, shared: &Shared) {
        let m = self.metrics;
        let w = self.width as f32;
        let h = m.dock_height as f32;
        if shared.ui_theme == settings::UiTheme::Morphism {
            render::morphism::morphism_panel(
                &self.canvas,
                0.0,
                0.0,
                w,
                h,
                render::paint::GlassShape::Rounded { radius: m.dock_radius },
                m.scale,
                h * 0.45,
            );
        } else if shared.ui_theme == settings::UiTheme::Glass {
            render::paint::glass_panel(
                &self.canvas,
                0.0,
                0.0,
                w,
                h,
                render::paint::GlassShape::Rounded { radius: m.dock_radius },
                m.scale,
                h * 0.45,
            );
        } else {
            self.canvas.fill_rounded_rect(0.0, 0.0, w, h, m.dock_radius, palette::panel());
        }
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
                palette::separator(),
            );
        }

        let drag_index = self.press.and_then(|(kind, _, _)| {
            plan.iter().position(|(k, _)| *k == kind)
        });
        let glass = shared.ui_theme == settings::UiTheme::Glass;
        let morphism = shared.ui_theme == settings::UiTheme::Morphism;
        for (index, (kind, left)) in plan.iter().enumerate() {
            let p = self.progress[index];
            let icon_size = m.icon_base + m.icon_grow * p;
            let icon_x = left + (m.slot_base - icon_size) / 2.0;
            let icon_y = base_y + (m.slot_base - icon_size) / 2.0;
            let active = matches!(kind, SlotKind::Window(i) if shared.windows.get(*i).is_some_and(|a| a.is_active()));
            // 悬停不提亮底板：玻璃底板悬停提亮会在图标外围多出一圈可见高亮框，
            // 局部重绘时还会被 clip 切出残边。active/dragging 保留提亮作状态区分。
            let raised = active || (self.dragging && Some(index) == drag_index);
            // 玻璃态每个图标都垫圆角底板 + 柔和投影，图标浮在磨砂面板上；
            // 经典态仍只留指示点不加板。
            if glass || morphism {
                let tile = icon_size + m.scale * 8.0;
                if morphism {
                    render::morphism::morphism_icon_tile(
                        &self.canvas,
                        left + (m.slot_base - tile) / 2.0,
                        base_y + (m.slot_base - tile) / 2.0,
                        tile,
                        tile,
                        tile * 0.26,
                        m.scale,
                        raised,
                    );
                } else {
                    render::paint::glass_icon_tile(
                        &self.canvas,
                        left + (m.slot_base - tile) / 2.0,
                        base_y + (m.slot_base - tile) / 2.0,
                        tile,
                        tile,
                        tile * 0.26,
                        m.scale,
                        raised,
                    );
                }
            }
            let mut indicator = false;
            match *kind {
                SlotKind::Start => {
                    let side = icon_size * 0.62;
                    let gap = side * 0.12;
                    let cell = (side - gap) / 2.0;
                    let gx = icon_x + (icon_size - side) / 2.0;
                    let gy = icon_y + (icon_size - side) / 2.0;
                    for (cx, cy) in [(0.0, 0.0), (cell + gap, 0.0), (0.0, cell + gap), (cell + gap, cell + gap)] {
                        self.canvas.fill_rect(gx + cx, gy + cy, cell, cell, palette::active());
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
                        self.canvas.fill_rounded_rect(gx, gy + dy, w, t, t / 2.0, palette::active());
                        self.canvas.fill_rounded_rect(
                            gx + w * knob_ratio - t, gy + dy - t / 2.0,
                            t * 2.0, t * 2.0, t, palette::text(),
                        );
                    }
                }
                SlotKind::ShowDesktop => {
                    let w = icon_size * 0.62;
                    let h = icon_size * 0.52;
                    let gx = icon_x + (icon_size - w) / 2.0;
                    let gy = icon_y + (icon_size - h) / 2.0;
                    let t = m.scale.max(1.0);
                    self.canvas.fill_rect(gx, gy, w, t, palette::active());
                    self.canvas.fill_rect(gx, gy, t, h, palette::active());
                    self.canvas.fill_rect(gx + w - t, gy, t, h, palette::active());
                    self.canvas.fill_rect(gx, gy + h - t, w, t, palette::active());
                    self.canvas.fill_rect(gx + w * 0.2, gy + h + t * 2.0, w * 0.6, t, palette::active());
                }
                SlotKind::Window(i) => {
                    let Some(app) = shared.windows.get(i) else { continue };
                    if let Some(icon) = app.icon.as_ref() {
                        self.canvas.draw_icon(icon, icon_x, icon_y, icon_size);
                        let windows = app.hwnds.len();
                        if windows > 1 {
                            // 多窗口角标：图标本体保持居中不动，右上角叠一枚窗数徽标。
                            // 不用偏移叠画第二张图标（会被看成图标错位）。
                            let r = (m.px(7.5) as f32).max(6.0);
                            let cx = icon_x + icon_size - r * 0.55;
                            let cy = icon_y + r * 0.55;
                            self.canvas.fill_rounded_rect(
                                cx - r, cy - r, r * 2.0, r * 2.0, r, palette::active(),
                            );
                            let label = if windows > 9 {
                                "9+".to_string()
                            } else {
                                windows.to_string()
                            };
                            self.canvas.draw_text(
                                &label,
                                cx - r,
                                cy - r,
                                r * 2.0,
                                r * 2.0,
                                self.fonts.tiny,
                                self.fonts.center_format,
                                palette::panel(),
                            );
                        }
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
            // 底部指示点只表示「运行中 / 拖拽中」，悬停不再画强调色小圆点。
            if indicator || (self.dragging && Some(index) == drag_index) {
                let dot_w = m.px(4.0) as f32;
                let dot_h = (m.px(3.0) as f32).max(2.0);
                self.canvas.fill_rounded_rect(
                    left + (m.slot_base - dot_w) / 2.0,
                    base_y + m.slot_base - dot_h - m.px(2.0) as f32,
                    dot_w,
                    dot_h,
                    dot_h / 2.0,
                    palette::active(),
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
                    m.scale, palette::active(),
                );
            }
        }
    }
}

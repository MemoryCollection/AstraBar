use super::*;

impl StartMenuWindow {
    pub fn icon(&mut self, key: &str, path: &str) -> Option<IconBitmap> {
        if let Some(cached) = self.icons.get(key) {
            return cached.try_clone();
        }
        let icon = crate::app_icons::icon_for_path(std::path::Path::new(path))?;
        self.icons.insert(key.to_string(), icon.try_clone()?);
        Some(icon)
    }

    pub fn draw(&mut self) {
        let s = self.scale;
        self.ensure_canvas();
        let l = self.layout();
        let w = self.width as f32;
        let h = self.height as f32;

        self.canvas.clear();
        // 面板：极淡的上下渐变 + 一圈细描边，深色底在浅色桌面上不至于糊成一块。
        // 不透明是刻意的：分层窗只能实色混合，半透明会把桌面文字透上来。
        paint::rounded_gradient(&self.canvas, 0.0, 0.0, w, h, RADIUS * s, PANEL_TOP(), PANEL_BOTTOM());
        paint::rounded_outline(
            &self.canvas,
            0.5,
            0.5,
            w - 1.0,
            h - 1.0,
            RADIUS * s - 0.5,
            BORDER(),
            1.0,
        );

        self.draw_header(&l, s);
        self.draw_pins(&l, s);
        self.draw_expander(&l, s);
        if self.expanded {
            self.draw_apps(&l, s);
        }

        self.canvas.fill_rect(PAD * s, l.divider_y * s, (MENU_W - PAD * 2.0) * s, 1.0, HAIRLINE());
        self.draw_footer(&l, s);

        self.canvas.present(self.width, self.height);
    }

    fn draw_header(&self, l: &MenuLayout, s: f32) {
        self.canvas.draw_text(
            "开始",
            PAD * s,
            l.title_y * s,
            160.0 * s,
            TITLE_H * s,
            self.fonts.clock,
            self.fonts.format,
            TEXT(),
        );
        if l.cells.is_empty() {
            return;
        }
        // 分组标题 + 右侧一道细线：比孤零零一行灰字更有层次。
        let lw = self.canvas.measure_text("固定应用", self.fonts.tiny, self.fonts.format);
        self.canvas.draw_text(
            "固定应用",
            PAD * s,
            l.label_y * s,
            lw + 10.0 * s,
            LABEL_H * s,
            self.fonts.tiny,
            self.fonts.format,
            FAINT(),
        );
        let rule_x = PAD + lw / s + 12.0;
        let rule_w = (MENU_W - PAD - rule_x).max(0.0);
        if rule_w > 8.0 {
            self.canvas.fill_rect(
                rule_x * s,
                (l.label_y + LABEL_H / 2.0) * s,
                rule_w * s,
                1.0,
                HAIRLINE(),
            );
        }
    }

    fn draw_pins(&mut self, l: &MenuLayout, s: f32) {
        for (box_, index) in l.cells.clone() {
            let Some(pin) = self.pins.get(index).cloned() else { continue };
            let hovered = self.hover == Some(Hit::Pin(index));
            if hovered {
                // 高亮贴住图标+名字这一块，不外扩到整格：整格铺满会像一块凹陷的空洞。
                self.canvas.fill_rounded_rect(
                    (box_.x + 4.0) * s,
                    (box_.y + 3.0) * s,
                    (box_.w - 8.0) * s,
                    (box_.h - 6.0) * s,
                    crate::radius::R_MD * s,
                    CELL_HOVER(),
                );
            }
            let key = pin.path.to_lowercase();
            if let Some(icon) = self.icon(&key, &pin.path) {
                let size = 32.0;
                self.canvas.draw_icon(
                    &icon,
                    (box_.x + (box_.w - size) / 2.0) * s,
                    (box_.y + 9.0) * s,
                    size * s,
                );
            }
            self.canvas.draw_text(
                &pin.name,
                (box_.x + 2.0) * s,
                (box_.y + 48.0) * s,
                (box_.w - 4.0) * s,
                18.0 * s,
                self.fonts.small,
                self.fonts.center_format,
                if hovered { TEXT() } else { DIM() },
            );
        }
    }

    fn draw_expander(&self, l: &MenuLayout, s: f32) {
        let hovered = self.hover == Some(Hit::ToggleAll);
        let b = l.expander;
        self.canvas.fill_rounded_rect(
            b.x * s,
            b.y * s,
            b.w * s,
            b.h * s,
            crate::radius::R_LG * s,
            if hovered { CARD_HOVER() } else { CARD() },
        );
        self.canvas.draw_text(
            "所有应用",
            (b.x + 14.0) * s,
            b.y * s,
            (b.w - 60.0) * s,
            b.h * s,
            self.fonts.body,
            self.fonts.format,
            TEXT(),
        );
        // 折叠箭头用折线画：字体里的 ⌄/⌃ 会因基线不同上下跳。
        // 收起 → 箭头朝下（暗示还能展开），展开 → 朝上。
        let cx = b.x + b.w - 20.0;
        let cy = b.y + b.h / 2.0;
        let (dx, dy) = (4.0, if self.expanded { -2.0 } else { 2.0 });
        let points = [
            ((cx - dx) * s, (cy - dy) * s),
            (cx * s, (cy + dy) * s),
            ((cx + dx) * s, (cy - dy) * s),
        ];
        paint::polyline(&self.canvas, &points, if hovered { TEXT() } else { FAINT() }, 1.6 * s);
    }

    fn draw_apps(&mut self, l: &MenuLayout, s: f32) {
        let Some(list) = l.list else { return };
        let rows = l.app_rows();
        if self.apps.is_empty() {
            let (text, hint) = match cached_apps() {
                AppsCache::Ready(_) => ("没有找到应用", "开始菜单目录里没有可用的快捷方式"),
                AppsCache::Pending => ("正在载入应用列表…", "首次枚举开始菜单目录需要一点时间"),
            };
            self.canvas.draw_text(
                text,
                list.x * s,
                (list.y + list.h / 2.0 - 16.0) * s,
                list.w * s,
                20.0 * s,
                self.fonts.body,
                self.fonts.center_format,
                DIM(),
            );
            self.canvas.draw_text(
                hint,
                list.x * s,
                (list.y + list.h / 2.0 + 6.0) * s,
                list.w * s,
                18.0 * s,
                self.fonts.tiny,
                self.fonts.center_format,
                FAINT(),
            );
            return;
        }

        for i in 0..rows.min(self.apps.len().saturating_sub(self.scroll)) {
            let Some(row) = l.app_row(i) else { break };
            let index = self.scroll + i;
            let Some(app) = self.apps.get(index).cloned() else { continue };
            let hovered = self.hover == Some(Hit::App(index));
            if hovered {
                self.canvas.fill_rounded_rect(
                    row.x * s,
                    (row.y + 1.0) * s,
                    row.w * s,
                    (row.h - 2.0) * s,
                    crate::radius::R_MD * s,
                    CARD_HOVER(),
                );
            }
            let key = app.path.to_lowercase();
            if let Some(icon) = self.icon(&key, &app.path) {
                let size = 22.0;
                self.canvas.draw_icon(
                    &icon,
                    (row.x + 9.0) * s,
                    (row.y + (row.h - size) / 2.0) * s,
                    size * s,
                );
            }
            self.canvas.draw_text(
                &app.name,
                (row.x + 40.0) * s,
                row.y * s,
                (row.w - 56.0) * s,
                row.h * s,
                self.fonts.body,
                self.fonts.format,
                if hovered { TEXT() } else { DIM() },
            );
        }
        self.draw_scrollbar(&list, rows, s);
    }

    /// 细滚动条贴在列表右缘：只在条目超出视口时出现，画出「还有更多」的暗示。
    fn draw_scrollbar(&self, list: &HBox, rows: usize, s: f32) {
        let total = self.apps.len();
        if total <= rows || rows == 0 {
            return;
        }
        let track_x = list.x + list.w - 4.0;
        let travel = list.h - 24.0;
        self.canvas.fill_rounded_rect(
            track_x * s,
            list.y * s,
            3.0 * s,
            list.h * s,
            // pill 形：宽度的一半，不是独立圆角档位。
            3.0 * s / 2.0,
            crate::palette::menu_hover_soft(),
        );
        let max_scroll = total.saturating_sub(rows) as f32;
        let ratio = if max_scroll > 0.0 { (self.scroll as f32 / max_scroll).min(1.0) } else { 0.0 };
        let thumb_h = (list.h * rows as f32 / total as f32).max(24.0);
        self.canvas.fill_rounded_rect(
            track_x * s,
            (list.y + (travel - thumb_h + 24.0) * ratio) * s,
            3.0 * s,
            thumb_h * s,
            // pill 形：宽度的一半，不是独立圆角档位。
            3.0 * s / 2.0,
            crate::palette::menu_hover_line(),
        );
    }

    fn draw_footer(&self, l: &MenuLayout, s: f32) {
        for (box_, action) in l.footer.iter() {
            let hovered = self.hover == Some(Hit::Power(*action));
            // 「设置」是本菜单的主入口，用淡蓝底 + 蓝字把它和三个电源按钮分开。
            let primary = *action == PowerAction::Settings;
            let (bg, fg) = match (primary, hovered) {
                (true, true) => (ACCENT_SOFT() + 0x0A000000, ACCENT_TEXT()),
                (true, false) => (ACCENT_SOFT(), ACCENT()),
                (false, true) => (CARD_HOVER(), TEXT()),
                (false, false) => (CARD(), DIM()),
            };
            self.canvas.fill_rounded_rect(
                box_.x * s,
                box_.y * s,
                box_.w * s,
                box_.h * s,
                crate::radius::R_MD * s,
                bg,
            );
            self.canvas.draw_text(
                action.label(),
                box_.x * s,
                box_.y * s,
                box_.w * s,
                box_.h * s,
                self.fonts.small,
                self.fonts.center_format,
                fg,
            );
        }
    }
}

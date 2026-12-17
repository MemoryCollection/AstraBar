use super::*;

impl AppState {
    /// 系统 DPI 变化（WM_DPICHANGED）。横幅与 Dock/胶囊是两条独立开关，都默认关闭：
    /// 忽略变化、维持当前像素尺寸；关闭时连 primary_monitor 的 DPI 快照也不更新，
    /// 避免后续重定位误用新 DPI。
    pub fn on_dpi_changed(&mut self, hwnd: HWND, dpi: u32) {
        if dpi == 0 {
            return;
        }
        if hwnd == self.banner_hwnd {
            if !self.banner_follow_system_dpi {
                return;
            }
            let monitor = monitor_for_window(self.banner_hwnd).unwrap_or(self.primary_monitor);
            self.apply_banner_dpi(dpi, &monitor);
            return;
        }
        if !self.main_follow_system_dpi {
            return;
        }
        {
            let Self { docks, capsule, shared, .. } = self;
            if let Some(dock) = docks.iter_mut().find(|d| d.hwnd == hwnd) {
                if let Err(e) = dock.rescale(dpi) {
                    eprintln!("dock rescale failed: {e}");
                    return;
                }
                dock.draw(shared);
            } else if capsule.hwnd == hwnd {
                if let Err(e) = capsule.rescale(dpi, shared) {
                    eprintln!("capsule rescale failed: {e}");
                    return;
                }
                capsule.draw(shared);
            }
        }
        self.sync_placements();
    }

    /// 只重算 Dock/胶囊布局，不改 primary_monitor 快照（关闭跟随时走这条）。
    pub(crate) fn apply_main_layout(&mut self, dpi: u32) {
        if dpi == 0 {
            return;
        }
        {
            let Self { docks, capsule, shared, .. } = self;
            for dock in docks.iter_mut() {
                if let Err(e) = dock.rescale(dpi) {
                    eprintln!("dock rescale failed: {e}");
                    return;
                }
                dock.draw(shared);
            }
            if let Err(e) = capsule.rescale(dpi, shared) {
                eprintln!("capsule rescale failed: {e}");
                return;
            }
            capsule.draw(shared);
        }
        self.sync_placements();
    }

    /// 横幅单独重建：底部留白取自当前 Dock 高度，再按目标屏重新贴到右下角。
    pub(crate) fn apply_banner_dpi(&mut self, dpi: u32, fallback: &Monitor) {
        let monitor = monitor_for_window(self.banner_hwnd).unwrap_or(*fallback);
        let Self { docks, banner, .. } = self;
        banner.rescale(dpi);
        // 底部留白取横幅所在屏的 Dock，跨屏时不再误用第一块屏的高度。
        let dock = docks
            .iter()
            .find(|d| d.monitor_left == monitor.left && d.monitor_top == monitor.top)
            .or_else(|| docks.first());
        if let Some(dock) = dock {
            banner.set_bottom_margin(dock.metrics.dock_height + dock.metrics.px(8.0));
        }
        banner.place(&monitor);
    }

    /// 开关从关切到开时调用：按当前系统 DPI 一次性重算所有 Dock 与胶囊。
    /// 与 on_dpi_changed 的区别是没有 hwnd 过滤（这是设置触发的，不是窗口消息）。
    pub fn apply_system_dpi(&mut self, dpi: u32) {
        if dpi == 0 {
            return;
        }
        self.primary_monitor.dpi = dpi;
        self.apply_main_layout(dpi);
        if self.banner_follow_system_dpi {
            let monitor = monitor_for_window(self.banner_hwnd).unwrap_or(self.primary_monitor);
            self.apply_banner_dpi(dpi, &monitor);
        }
        self.sync_placements();
    }

    pub fn draw_all(&mut self) {
        {
            let Self { docks, capsule, shared, .. } = self;
            for dock in docks.iter_mut() {
                dock.draw(shared);
            }
            capsule.draw(shared);
        }
        self.sync_placements();
    }

    /// Dock 宽度会随格数变化，托盘图标的矩形和宿主位置也要跟着更新。
    ///
    /// 按 Orbit-C# 的 SyncPlacement 语义：查询键必须是**图标自己的 hwnd+uid**，
    /// 不能是 Dock 窗口 hwnd + 槽位序号——应用拿自己的身份来查，否则永远命中不了。
    /// 多屏时只发布光标所在那一屏的 Dock（没有则退回第一屏），避免互相覆盖。
    pub fn sync_placements(&self) {
        let (sx, sy) = cursor_screen();
        let dock = self
            .docks
            .iter()
            .find(|d| {
                sx >= d.x && sx < d.x + d.width
                    && sy >= d.y && sy < d.y + d.metrics.dock_height
            })
            .or_else(|| self.docks.first());
        let Some(dock) = dock else { return };

        let m = dock.metrics;
        let (plan, _) = dock.plan(&self.shared);
        let size = m.slot_base.round() as i32;
        let top_px = dock.y + ((m.dock_height as f32 - m.slot_base) / 2.0).round() as i32;
        for (index, app) in self.shared.tray.iter().enumerate() {
            let Some((_, left)) = plan
                .iter()
                .find(|(kind, _)| *kind == SlotKind::Tray(index))
            else { continue };
            let left_px = dock.x + left.round() as i32;
            self.placements.set(
                app.hwnd,
                app.uid,
                Placement {
                    left: left_px,
                    top: top_px,
                    right: left_px + size,
                    bottom: top_px + size,
                },
            );
        }

        // 宿主窗口覆盖整条 Dock：应用查询 ABM_GETTASKBARPOS / GetRect 时
        // 拿到的才是我们这条 Dock，而不是隐藏的真任务栏。
        move_host_to(dock.host_rect());
    }
}

use super::*;

impl AppState {
    pub fn on_dpi_changed(&mut self, hwnd: HWND, dpi: u32) {
        if dpi == 0 {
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

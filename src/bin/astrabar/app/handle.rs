use super::*;

impl AppState {
    pub fn handle(&mut self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        // 钩子转发的滚轮按原生消息同一套参数处理（delta 在 wparam 高 16 位）。
        let msg = if msg == WM_CAPSULE_WHEEL { WM_MOUSEWHEEL } else { msg };
        // 通知横幅是独立分层窗口：消息单独处理，不进 Dock/胶囊的命中逻辑。
        if hwnd == self.banner_hwnd {
            // 横幅的 DPI 消息必须在委托之前拦下：它有自己的跟随开关，
            // 不能走 Dock/胶囊那条，也不能落到 banner.handle 的默认分支被丢掉。
            if msg == WM_DPICHANGED {
                let dpi = (wparam.0 & 0xffff) as u32;
                self.on_dpi_changed(hwnd, dpi);
                return Some(LRESULT(0));
            }
            let result = self.banner.handle(hwnd, msg, wparam, lparam);
            // 点击卡片主体：按投递方声明的动作展开对应胶囊模块。
            if let Some(action) = self.banner.take_click() {
                self.open_notice_target(action);
            }
            return result;
        }

        // 自绘右键菜单与开始菜单：各自独立窗口，消息先按 hwnd 分发。
        if let Some(result) = self.menu.handle(hwnd, msg, wparam, lparam) {
            if let Some(index) = self.menu.take_click() {
                diag::log("menu", format!("click index={} msg=0x{:x}", index, msg));
                if let Some(hwnds) = self.menu_pick.take() {
                    // 多窗口格子的左键选择菜单：切到选中的那个窗口。
                    if let Some(&target) = hwnds.get(index) {
                        apps::activate_window(target);
                    }
                    self.menu_app = None;
                } else {
                    let app = self.menu_app.take();
                    if let (Some(app), Some(index)) = (app, Some(index)) {
                        diag::log(
                            "menu",
                            format!("action index={} exe={} pinned={}", index, app.exe, app.pinned),
                        );
                        apply_window_menu_action(
                            index, &app, &mut self.dock_cfg, &self.tx, &self.tray_list,
                        );
                        diag::log("menu", format!("action index={} done", index));
                    }
                }
            }
            return Some(result);
        }
        if let Some(result) = self.start_menu.handle(hwnd, msg, wparam, lparam) {
            let click = self.start_menu.take_click();
            if let Some(click) = click {
                self.on_start_click(click);
            }
            return Some(result);
        }
        if hwnd == self.start_menu.hwnd && msg == WM_START_TOGGLE {
            diag::log("start", "WM_START_TOGGLE -> toggle_start_menu");
            self.toggle_start_menu();
            diag::log("start", "toggle_start_menu done");
            return Some(LRESULT(0));
        }

        // 显示器缩放变化：各窗口的字体、画布、位置都要按新 DPI 重建。
        if msg == WM_DPICHANGED {
            let dpi = (wparam.0 & 0xffff) as u32;
            self.on_dpi_changed(hwnd, dpi);
            return Some(LRESULT(0));
        }

        match msg {
            WM_TIMER => {
                let id = wparam.0;
                if id == TIMER_POPUP && hwnd == self.start_menu.hwnd {
                    self.menu.tick();
                    self.start_menu.tick();
                    // 两个菜单都收起后摘掉 60ms 空转轮询；
                    // 重新弹出时由 kick_popup_timer 挂回（toggle/show 各调用点）。
                    if !self.menu.is_visible() && !self.start_menu.visible {
                        let _ = unsafe { KillTimer(Some(hwnd), TIMER_POPUP) };
                    }
                    return Some(LRESULT(0));
                }
                if id == TIMER_DATA && self.docks.first().map(|d| d.hwnd) == Some(hwnd) {
                    if self.refresh_data() {
                        self.draw_all();
                    }
                    return Some(LRESULT(0));
                }
                // 窗口事件钩子置脏后投递的即时刷新（与 TIMER_DATA 同路径，
                // 只是触发更早——新窗口出现/前台切换不用等下一个 200ms tick）。
                if msg == WM_APP_REFRESH && self.docks.first().map(|d| d.hwnd) == Some(hwnd) {
                    if self.refresh_data() {
                        self.draw_all();
                    }
                    return Some(LRESULT(0));
                }
                if id == TIMER_ANIM {
                    let Self { docks, capsule, shared, .. } = self;
                    let mut animating = false;
                    if let Some(dock) = docks.iter_mut().find(|d| d.hwnd == hwnd) {
                        // 悬停缩放用全量重绘：局部重绘的直角 clip 边界会在图标外围
                        // 留下一圈残缺的接缝框（重画区与旧像素色差），且 dock 只有
                        // 449×55，全量成本可忽略。changed 只用于判断是否仍在动画。
                        let changed = dock.tick();
                        animating = !changed.is_empty();
                        if animating {
                            dock.draw(shared);
                        }
                    } else if capsule.hwnd == hwnd {
                        // 胶囊展开动画宽高一起变，每帧整窗内容都不同，保持全量。
                        animating = capsule.tick();
                        capsule.draw(shared);
                    }
                    if !animating {
                        let _ = unsafe { KillTimer(Some(hwnd), TIMER_ANIM) };
                    }
                    return Some(LRESULT(0));
                }
                None
            }
            WM_MOUSEMOVE => {
                let (x, y) = point_from_lparam(lparam);
                let Self { docks, capsule, shared, icon_table, placements, .. } = self;
                if let Some(dock) = docks.iter_mut().find(|d| d.hwnd == hwnd) {
                    if !dock.tracking {
                        track_leave(hwnd);
                        dock.tracking = true;
                    }
                    // 拖动期间不触发悬停转发（否则微信浮窗会在换位时乱弹）。
                    if dock.press.is_some() && dock.on_drag_move(shared, x) {
                        dock.draw(shared);
                        return Some(LRESULT(0));
                    }
                    if dock.on_mouse_move(shared, &*icon_table, &*placements, x, y) {
                        let _ = unsafe { SetTimer(Some(hwnd), TIMER_ANIM, ANIM_MS, None) };
                        dock.draw(shared);
                    }
                    return Some(LRESULT(0));
                }
                if capsule.hwnd == hwnd {
                    if !capsule.tracking {
                        track_leave(hwnd);
                        capsule.tracking = true;
                    }
                    let row = capsule.row_items(shared);
                    let hit = row.iter().enumerate().find(|(_, item)| {
                        (y as f32) <= capsule.metrics.capsule_height as f32
                            && (x as f32) >= item.x
                            && (x as f32) <= item.x + item.w
                    });
                    let module = hit.and_then(|(_, item)| item.module);
                    let hover_index = hit.map(|(i, _)| i);
                    let interactive = hit.map(|(_, item)| item.interactive).unwrap_or(false);
                    if capsule.hover_module != module || capsule.hover_index != hover_index {
                        capsule.hover_module = module;
                        capsule.hover_index = hover_index;
                        capsule.draw(shared);
                    }
                    let cursor = unsafe {
                        if interactive {
                            LoadCursorW(None, IDC_HAND).ok()
                        } else {
                            LoadCursorW(None, IDC_ARROW).ok()
                        }
                    };
                    unsafe { SetCursor(cursor) };
                    return Some(LRESULT(0));
                }
                None
            }
            WM_MOUSELEAVE => {
                let Self { docks, capsule, shared, icon_table, .. } = self;
                if let Some(dock) = docks.iter_mut().find(|d| d.hwnd == hwnd) {
                    dock.tracking = false;
                    dock.on_mouse_leave(shared, &*icon_table);
                    let _ = unsafe { SetTimer(Some(hwnd), TIMER_ANIM, ANIM_MS, None) };
                    dock.draw(shared);
                    return Some(LRESULT(0));
                }
                if capsule.hwnd == hwnd {
                    capsule.tracking = false;
                    let had_hover = capsule.hover_module.take().is_some()
                        || capsule.hover_index.take().is_some();
                    if had_hover {
                        capsule.draw(shared);
                    }
                    return Some(LRESULT(0));
                }
                None
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => self.handle_button_down(hwnd, msg, lparam),
            WM_LBUTTONUP => {
                let (x, y) = point_from_lparam(lparam);
                let outcome = {
                    let Self { docks, shared, icon_table, tx, dock_cfg, tray_list, .. } = self;
                    let Some(dock) = docks.iter_mut().find(|d| d.hwnd == hwnd) else {
                        return None;
                    };
                    let Some((kind, dragged)) = dock.on_left_up(x) else {
                        return Some(LRESULT(0));
                    };
                    if dragged {
                        if let (Some(at), Some(from_idx)) = (dock.drop_at, dock.drag_from) {
                            let (plan, _) = dock.plan(shared);
                            // plan 下标换算成同类数组下标：两端固定格不参与，按种类数。
                            let count_before = |end: usize, target: SlotKind| -> usize {
                                plan[..end].iter().filter(|(k, _)| {
                                    std::mem::discriminant(k) == std::mem::discriminant(&target)
                                }).count()
                            };
                            match kind {
                                SlotKind::Window(_) => {
                                    reorder_slot(shared, kind, count_before(from_idx, SlotKind::Window(0)), count_before(at, SlotKind::Window(0)));
                                }
                                SlotKind::Tray(_) => {
                                    reorder_slot(shared, kind, count_before(from_idx, SlotKind::Tray(0)), count_before(at, SlotKind::Tray(0)));
                                }
                                SlotKind::Start | SlotKind::QuickPanel | SlotKind::ShowDesktop => {}
                            }
                            save_dock_order(shared, dock_cfg, tx, tray_list);
                        }
                        DockClick::Handled
                    } else {
                        let result = dock_click(dock, shared, icon_table, kind, x, y, Button::Left);
                        dock.draw(shared);
                        result
                    }
                };
                match outcome {
                    DockClick::Handled => {}
                    DockClick::ToggleStart { anchor, monitor } => {
                        self.start_cfg = start_menu::StartConfig::load();
                        self.start_menu.toggle(anchor, &monitor, self.start_cfg.pins.clone());
                        self.kick_popup_timer();
                    }
                    DockClick::QuickPanel { anchor_x, bottom_y } => {
                        quick_panel_spawn::open_quick_panel(anchor_x, bottom_y)
                    }
                    DockClick::ShowDesktop => show_desktop(),
                    DockClick::WindowPicker { index } => {
                        let info = self.shared.windows.get(index).cloned_slot();
                        let monitor = self
                            .docks
                            .iter()
                            .find(|d| d.hwnd == hwnd)
                            .map(|dock| {
                                let m = dock.metrics;
                                win32_overlay::Monitor {
                                    left: dock.monitor_left,
                                    top: dock.monitor_top,
                                    right: dock.monitor_left + dock.monitor_width,
                                    bottom: dock.monitor_bottom,
                                    dpi: (m.scale * 96.0).round() as u32,
                                }
                            });
                        if let (Some(info), Some(monitor)) = (info, monitor) {
                            show_window_picker(&mut self.menu, monitor, &info, cursor_screen());
                            self.menu_pick = Some(info.hwnds.clone());
                            self.menu_app = None;
                            self.kick_popup_timer();
                        }
                    }
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                // 滚轮在左栏滚邮件列表，在右栏滚正文；只在展开的邮箱模块上生效。
                let delta = (wparam.0 >> 16) as i16;
                if self.capsule.hwnd == hwnd && self.capsule.expanded {
                  if self.capsule.active == CapsuleModule::Weather {
                    // 2 倍字号时天气详情可能高于屏幕，滚轮看被截掉的部分。
                    let max = self.capsule.weather_scroll_max(
                        &self.shared.weather_snapshot.warnings,
                        self.shared.weather_warn_expanded,
                    );
                    let step = 40.0 * self.capsule.metrics.scale;
                    if delta > 0 {
                        self.shared.weather_scroll = (self.shared.weather_scroll - step).max(0.0);
                    } else if delta < 0 {
                        self.shared.weather_scroll = (self.shared.weather_scroll + step).min(max);
                    }
                    self.capsule.draw(&self.shared);
                    return Some(LRESULT(0));
                  }
                  if self.capsule.active == CapsuleModule::Clipboard {
                    // 列表固定显示 6 行，滚轮按条目逐条翻；layout 传 usize::MAX 得到的
                    // scroll 就是当前可滚动的最大值（已扣掉译文卡占的行数）。
                    let max = {
                      let history = self.shared.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                      clipboard::layout(
                        self.capsule.expanded_scale(),
                        self.capsule.current_width,
                        self.capsule.current_height - self.capsule.metrics.capsule_height as f32,
                        self.capsule.metrics.capsule_height as f32,
                        history.entries.len(),
                        self.shared.clipboard_translation.is_some() || self.shared.clipboard_translating,
                        usize::MAX,
                      ).scroll
                    };
                    self.shared.clipboard_scroll = self.shared.clipboard_scroll.min(max);
                    if delta > 0 {
                      self.shared.clipboard_scroll = self.shared.clipboard_scroll.saturating_sub(2);
                    } else if delta < 0 && self.shared.clipboard_scroll < max {
                      self.shared.clipboard_scroll = (self.shared.clipboard_scroll + 2).min(max);
                    }
                    self.capsule.draw(&self.shared);
                    return Some(LRESULT(0));
                  }
                }
                None
            }
            WM_NCHITTEST => {
                let (sx, sy) = point_from_lparam(lparam);
                let mut pt = POINT { x: sx, y: sy };
                let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
                let (x, y) = (pt.x, pt.y);
                let inside = if let Some(dock) = self.docks.iter().find(|d| d.hwnd == hwnd) {
                    let m = dock.metrics;
                    inside_rounded_rect(
                        x,
                        y,
                        dock.width.max(1),
                        m.dock_height,
                        m.dock_radius as i32,
                    )
                } else if self.capsule.hwnd == hwnd {
                    let m = self.capsule.metrics;
                    let w = self.capsule.current_width.max(1.0) as i32;
                    let h = self.capsule.current_height.max(1.0) as i32;
                    match self.capsule.style {
                        settings::CapsuleStyle::Sticky => inside_sticky_capsule(
                            x,
                            y,
                            w,
                            h,
                            m.capsule_shoulder_w as i32,
                            m.capsule_shoulder_h as i32,
                            m.capsule_radius as i32,
                        ),
                        settings::CapsuleStyle::Capsule => {
                            inside_rounded_rect(x, y, w, h, m.capsule_radius as i32)
                        }
                    }
                } else {
                    true
                };
                Some(LRESULT(if inside { HTCLIENT as isize } else { HTTRANSPARENT as isize }))
            }
            WM_SETCURSOR => {
                if self.capsule.hwnd == hwnd
                    && (self.capsule.hover_module.is_some() || self.capsule.hover_index.is_some())
                {
                    unsafe { SetCursor(LoadCursorW(None, IDC_HAND).ok()) };
                    return Some(LRESULT(1));
                }
                None
            }
            // 浮层永远不抢焦点：点了 Dock 也不该把前台窗口切走。
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                let _ = unsafe { ValidateRect(Some(hwnd), None) };
                Some(LRESULT(0))
            }
            WM_HOTKEY => {
                // Ctrl+Alt+O：和关闭窗口走同一条退出路径，保证任务栏/托盘正常还原。
                if handle_hotkey(wparam) == Some(HK_QUIT) {
                    unsafe { PostQuitMessage(0) };
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_CLOSE => {
                // 收到关闭请求时退出消息循环，走正常 Drop 路径恢复任务栏与系统托盘。
                unsafe { PostQuitMessage(0) };
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

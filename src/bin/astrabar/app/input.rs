use super::*;

impl AppState {
    pub fn handle_button_down(
        &mut self,
        hwnd: HWND,
        msg: u32,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
    let (x, y) = point_from_lparam(lparam);
    // 右键顶部胶囊：剪贴板面板内切换置顶，其余位置打开设置窗口。
    if msg == WM_RBUTTONDOWN && self.capsule.hwnd == hwnd {
        let (x, y) = point_from_lparam(lparam);
        let m = self.capsule.metrics;
        if self.capsule.expanded
            && self.capsule.active == CapsuleModule::Clipboard
            && (y as f32) >= m.capsule_height as f32
        {
            let y0 = m.capsule_height as f32;
            let (hit, scroll) = {
                let history = self.shared.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                let layout = clipboard::layout(
                    self.capsule.expanded_scale(),
                    self.capsule.current_width,
                    self.capsule.current_height - y0,
                    y0,
                    history.entries.len(),
                    self.shared.clipboard_translation.is_some() || self.shared.clipboard_translating,
                    self.shared.clipboard_scroll,
                );
                (layout.hit(x as f32, y as f32), layout.scroll)
            };
            if let clipboard::ClipHit::Item(row) = hit {
                let index = scroll + row;
                if let Ok(mut history) = self.shared.clipboard.lock() {
                    history.toggle_pin(index);
                }
                self.shared.clipboard_selected = None;
                self.capsule.draw(&self.shared);
                return Some(LRESULT(0));
            }
        }
        settings_spawn::open_settings();
        return Some(LRESULT(0));
    }
    let Self {
        docks,
        capsule,
        shared,
        icon_table,
        menu,
        menu_app,
        menu_pick,
        tx,
        translate_cfg,
        ..
    } = self;
    if let Some(dock) = docks.iter_mut().find(|d| d.hwnd == hwnd) {
        if msg == WM_LBUTTONDOWN {
            dock.on_left_down(shared, x, y);
        } else {
            if let Some((_, kind)) = dock.hit_slot(shared, x, y) {
                match kind {
                    SlotKind::Window(index) => {
                        diag::log(
                            "proc",
                            format!("RBUTTON on Window index={} -> show menu", index),
                        );
                        if let Some(info) = shared.windows.get(index).cloned_slot() {
                            let m = dock.metrics;
                            let monitor = win32_overlay::Monitor {
                                left: dock.monitor_left,
                                top: dock.monitor_top,
                                right: dock.monitor_left + dock.monitor_width,
                                bottom: dock.monitor_bottom,
                                dpi: (m.scale * 96.0).round() as u32,
                            };
                            show_window_menu(menu, monitor, &info);
                            *menu_app = Some(info);
                            *menu_pick = None;
                            // menu/menu_app 正被借走，这里只能直呼字段，
                            // 不能走 &self 的 kick_popup_timer（借用冲突）。
                            let _ = unsafe { SetTimer(Some(self.start_menu.hwnd), TIMER_POPUP, 60, None) };
                        }
                    }
                    SlotKind::Tray(_index) => {
                        let _ = dock_click(dock, shared, icon_table, kind, x, y, Button::Right);
                    }
                    SlotKind::Start | SlotKind::QuickPanel | SlotKind::ShowDesktop => {}
                }
            }
        }
        return Some(LRESULT(0));
    }
    if capsule.hwnd == hwnd {
        // 首行命中：日期唤日历、时间暂不响应、天气/邮箱/剪贴板是模块入口。
        let row = capsule.row_items(shared);
        let hit = row.iter().find(|item| {
            (y as f32) <= capsule.metrics.capsule_height as f32
                && (x as f32) >= item.x
                && (x as f32) <= item.x + item.w
        });
        let row_action = hit.map(|item| item.action).unwrap_or(RowAction::None);
        let row_module = hit.and_then(|item| item.module);
        // 日期：拉起独立日历窗口；时间：后期再定，点空白也不误触发展开。
        if msg == WM_LBUTTONDOWN && row_action == RowAction::OpenCalendar {
            calendar_launch::open_calendar();
            return Some(LRESULT(0));
        }
        if row_action == RowAction::None && hit.is_some() {
            // 时间这一块暂不响应，避免点时间把天气面板展开。
            return Some(LRESULT(0));
        }
        if !capsule.expanded {
            if row_module == Some(CapsuleModule::Mail) {
                open_mail_app_hint();
                return Some(LRESULT(0));
            }
            if let Some(module) = row_module {
                capsule.select_module(module);
            }
            capsule.toggle();
            let _ = unsafe { SetTimer(Some(hwnd), TIMER_ANIM, ANIM_MS, None) };
            return Some(LRESULT(0));
        }
        let m = capsule.metrics;
        if (y as f32) < m.capsule_height as f32 {
            if let Some(module) = row_module {
                if module == CapsuleModule::Mail {
                    open_mail_app_hint();
                    return Some(LRESULT(0));
                }
                if module != capsule.active {
                    capsule.select_module(module);
                    let _ = unsafe { SetTimer(Some(hwnd), TIMER_ANIM, ANIM_MS, None) };
                    capsule.draw(shared);
                    return Some(LRESULT(0));
                }
            }
            capsule.toggle();
            let _ = unsafe { SetTimer(Some(hwnd), TIMER_ANIM, ANIM_MS, None) };
            return Some(LRESULT(0));
        }
        if capsule.active == CapsuleModule::Weather {
            let y0 = m.capsule_height as f32;
            if weather::hit_warning_band(
                x as f32,
                y as f32,
                capsule.current_width,
                y0,
                capsule.expanded_scale(),
                shared.weather_scroll,
                &shared.weather_snapshot.warnings,
                shared.weather_warn_expanded,
            ) {
                shared.weather_warn_expanded = !shared.weather_warn_expanded;
                shared.weather_scroll = 0.0;
                capsule.draw(shared);
                return Some(LRESULT(0));
            }
        }
        if capsule.active == CapsuleModule::Clipboard {
            let y0 = m.capsule_height as f32;
            let (hit, scroll) = {
                let history = shared.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                let layout = clipboard::layout(
                    capsule.expanded_scale(),
                    capsule.current_width,
                    capsule.current_height - y0,
                    y0,
                    history.entries.len(),
                    shared.clipboard_translation.is_some() || shared.clipboard_translating,
                    shared.clipboard_scroll,
                );
                (layout.hit(x as f32, y as f32), layout.scroll)
            };
            match hit {
                clipboard::ClipHit::Close => {
                    capsule.toggle();
                    let _ = unsafe { SetTimer(Some(hwnd), TIMER_ANIM, ANIM_MS, None) };
                }
                clipboard::ClipHit::Item(row) => {
                    let index = scroll + row;
                    let text = if let Ok(mut history) = shared.clipboard.lock() {
                        let text = history.promote(index);
                        if text.is_some() {
                            shared.clipboard_selected = Some(0);
                            shared.clipboard_translation = None;
                            // 条目已移到队首，回到顶部才能看到它。
                            shared.clipboard_scroll = 0;
                        }
                        text
                    } else {
                        None
                    };
                    if let Some(text) = text {
                        let copied = clipboard::write_text(&text);
                        flash_notice(
                            &mut shared.clipboard_notice,
                            &mut shared.clipboard_notice_until,
                            if copied { "已复制" } else { "复制失败" },
                        );
                        capsule.draw(shared);
                    }
                }
                clipboard::ClipHit::Translate => {
                    let text = {
                        let history = shared.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                        shared.clipboard_selected
                            .and_then(|i| history.entries.get(i))
                            .map(|e| e.text.clone())
                    };
                    match text {
                        None => {
                            flash_notice(&mut shared.clipboard_notice, &mut shared.clipboard_notice_until, "请先点选一条历史");
                            capsule.draw(shared);
                        }
                        Some(text) => {
                            if shared.clipboard_translation.as_ref().map(|(k, _)| k == &text).unwrap_or(false) {
                                shared.clipboard_translation = None;
                                capsule.draw(shared);
                            } else if let Some(cfg) = translate_cfg.clone() {
                                shared.clipboard_translating = true;
                                flash_notice(&mut shared.clipboard_notice, &mut shared.clipboard_notice_until, "翻译中…");
                                spawn_translation(tx.clone(), cfg, text.clone(), text);
                                capsule.draw(shared);
                            } else {
                                flash_notice(&mut shared.clipboard_notice, &mut shared.clipboard_notice_until, "未找到 data/translate.json");
                                capsule.draw(shared);
                            }
                        }
                    }
                }
                clipboard::ClipHit::CopyResult => {
                    let text = shared.clipboard_translation.as_ref().map(|(_, t)| t.clone());
                    if let Some(text) = text {
                        let copied = clipboard::write_text(&text);
                        flash_notice(
                            &mut shared.clipboard_notice,
                            &mut shared.clipboard_notice_until,
                            if copied { "已复制译文" } else { "复制失败" },
                        );
                        capsule.draw(shared);
                    }
                }
                clipboard::ClipHit::Clear => {
                    if let Ok(mut history) = shared.clipboard.lock() {
                        history.clear();
                    }
                    shared.clipboard_selected = None;
                    shared.clipboard_translation = None;
                    shared.clipboard_scroll = 0;
                    flash_notice(&mut shared.clipboard_notice, &mut shared.clipboard_notice_until, "历史已清空");
                    capsule.draw(shared);
                }
                clipboard::ClipHit::None => {}
            }
        }
        return Some(LRESULT(0));
    }
    None
    }
}

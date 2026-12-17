use super::*;

impl AppState {
    /// 应用 Dock 偏好到当前托盘列表：隐藏过滤 + 按配置顺序重排，并刷新设置页列表。
    pub fn apply_dock_cfg(&mut self) {
        self.dock_cfg = dock_config::DockConfig::load();
        let fresh = apps_from_table(&self.icon_table, &self.dock_cfg);
        let previous = std::mem::take(&mut self.shared.tray);
        let mut merged = merge_apps(previous, fresh);
        let request = tray_icon_size();
        for app in merged.iter_mut() {
            app.refresh_icon(request);
        }
        self.shared.tray = merged;
        *self.tray_list.lock().unwrap_or_else(|e| e.into_inner()) =
            tray_list_from_table(&self.icon_table, &self.dock_cfg);
        dock_config::write_tray_snapshot(&tray_list_from_table(&self.icon_table, &self.dock_cfg));
    }

    /// Win 键或 Dock 开始按钮：切换开始菜单。先把位置算完再碰菜单，避免借用冲突。
    pub fn toggle_start_menu(&mut self) {
        self.menu.hide();
        let Some(dock) = self.docks.first() else { return };
        let m = dock.metrics;
        let anchor = dock
            .slot_screen_center(&self.shared, SlotKind::Start)
            .unwrap_or_else(cursor_screen);
        let monitor = win32_overlay::Monitor {
            left: dock.monitor_left,
            top: dock.monitor_top,
            right: dock.monitor_left + dock.monitor_width,
            bottom: dock.monitor_bottom,
            dpi: (m.scale * 96.0).round() as u32,
        };
        self.start_cfg = start_menu::StartConfig::load();
        self.start_menu.toggle(anchor, &monitor, self.start_cfg.pins.clone());
        self.kick_popup_timer();
    }

    /// 菜单可见期间才需要 60ms 窗外点击检测；收起后 handle.rs 摘掉。
    /// 开始菜单与 Dock 右键菜单共用 start_menu 窗口上的这一个定时器。
    pub fn kick_popup_timer(&self) {
        let _ = unsafe { SetTimer(Some(self.start_menu.hwnd), TIMER_POPUP, 60, None) };
    }

    pub fn on_start_click(&mut self, click: start_menu::StartClick) {
        diag::log("start", format!("click {:?}", click));
        match click {
            start_menu::StartClick::ToggleAll => self.start_menu.toggle_all(),
            start_menu::StartClick::Pin(index) => {
                // 先收起菜单：脚本执行失败要给提示框，不能留着菜单挡在前面。
                self.start_menu.hide();
                if let Some(pin) = self.start_cfg.pins.get(index) {
                    if python::is_python_script(&pin.path) {
                        if let Err(e) = python::run_python_script(&pin.path, pin.run_as_admin) {
                            diag::log("start", format!("python script failed: {e}"));
                            python::alert(&e);
                        }
                    } else if pin.run_as_admin {
                        shell_open_admin(&pin.path);
                    } else {
                        shell_open(&pin.path, None);
                    }
                }
            }
            start_menu::StartClick::App(index) => {
                if let Some(path) = self.start_menu.app_path(index) {
                    shell_open(&path, None);
                }
                self.start_menu.hide();
            }
            start_menu::StartClick::Power(action) => {
                power_action(action);
                self.start_menu.hide();
            }
        }
    }

    /// 点击横幅主体后的跳转。天气仍展开胶囊；邮箱改为唤起独立 mail-app.exe。
    pub fn open_notice_target(&mut self, action: banner::NoticeAction) {
        match action {
            banner::NoticeAction::Weather => {
                let module = CapsuleModule::Weather;
                if !self.shared.modules.contains(&module) {
                    let mut modules = self.shared.modules.clone();
                    modules.push(module);
                    self.capsule.apply_modules(modules.clone(), &self.shared).ok();
                    self.shared.modules = modules;
                }
                self.capsule.select_module(module);
                if !self.capsule.expanded {
                    self.capsule.expand();
                }
                let _ = unsafe { SetTimer(Some(self.capsule.hwnd), TIMER_ANIM, ANIM_MS, None) };
                self.capsule.draw(&self.shared);
            }
            banner::NoticeAction::Mail { account_id, uid } => {
                open_mail_app(&account_id, uid);
            }
            banner::NoticeAction::Calendar => {
                calendar_launch::open_calendar();
            }
            banner::NoticeAction::None => {}
        }
    }
}

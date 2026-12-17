use super::*;

impl AppState {

    pub fn refresh_data(&mut self) -> bool {
        astrabar::perf_scope!("data.refresh");
        // 展开面板里的滚轮靠低级钩子转发；收起时关掉，别吞掉别的窗口。
        self.wheel_enabled.store(
            self.capsule.expanded
                && matches!(
                    self.capsule.active,
                    CapsuleModule::Weather | CapsuleModule::Clipboard
                ),
            Ordering::Relaxed,
        );
        let mut changed = false;
        let now = chrono::Local::now();
        let secs = now.timestamp();
        if secs != self.last_clock_secs {
            self.last_clock_secs = secs;
            // 时钟只在字符串真变时置 changed。秒级心跳每秒都进来，
            // 但 HH:MM 每分钟才变、日期每天才变——按秒置位会让静止期的胶囊和
            // 所有 Dock 每秒全帧重绘一次（clear + 重画 + ULW），纯浪费。
            let clock = now.format("%H:%M").to_string();
            let weekdays = ["一", "二", "三", "四", "五", "六", "日"];
            let wd = now.weekday().num_days_from_monday() as usize % 7;
            let date = format!("{}月{}日 星期{}", now.month(), now.day(), weekdays[wd]);
            if self.shared.clock != clock || self.shared.date != date {
                self.shared.clock = clock;
                self.shared.date = date;
                changed = true;
            }
        }

        // 日历到期提醒：每 30 秒读一次缓存，到点的日程弹一次横幅（按 id+日期去重）。
        if self.last_calendar_check.elapsed() >= std::time::Duration::from_secs(30) {
            self.last_calendar_check = Instant::now();
            let config = astrabar::core::calendar::store::load_config();
            if config.enabled {
                let mut cache = astrabar::core::calendar::store::load_cache();
                let due = astrabar::core::calendar::due_notices(&cache, &config);
                for notice in due {
                    let banner_notice = banner::Notice::new(
                        notice.id.clone(),
                        banner::NoticeIcon::Info,
                        0xFF4C8DFF,
                        "日程提醒",
                    )
                    .line(notice.title)
                    .line(notice.body)
                    .source("日历应用")
                    .action(banner::NoticeAction::Calendar);
                    if self.banner.push(banner_notice) {
                        let _ = unsafe {
                            SetTimer(
                                Some(self.banner_hwnd),
                                banner::BANNER_TIMER_ID,
                                ANIM_MS,
                                None,
                            )
                        };
                    }
                    astrabar::core::calendar::mark_notified(&mut cache, notice.id);
                }
            }
        }

        // 剪贴板序号变化才读内容；应用内复制有抑制标记，不会重复进历史。
        let clipboard_changed = {
            if let Ok(mut history) = self.shared.clipboard.lock() {
                history.poll()
            } else {
                false
            }
        };
        if clipboard_changed {
            changed = true;
            if let Some(index) = self.shared.clipboard_selected {
                let len = self.shared.clipboard.lock()
                    .map(|h| h.entries.len())
                    .unwrap_or(0);
                if index >= len {
                    self.shared.clipboard_selected = None;
                    self.shared.clipboard_translation = None;
                }
            }
        }

        while let Ok(event) = self.rx.try_recv() {
            match event {
                UiEvent::Weather(snapshot) => {
                    let text = snapshot.capsule_text();
                    if self.shared.weather != text {
                        self.shared.weather = text;
                    }
                    // 面板内容可能变了（三天预报/错误文案），即使胶囊文字没变也重绘。
                    self.shared.weather_snapshot = snapshot;
                    changed = true;
                }
                UiEvent::MailUnread(count) => {
                    // 未读数来自独立 watch 进程；主程序只留这个数字，不碰正文与账号。
                    if self.shared.mail_unread != count {
                        self.shared.mail_unread = count;
                        changed = true;
                    }
                }
                UiEvent::Translate(key, result) => {
                    // 邮箱翻译已随邮箱面板一起移入独立进程，这里只处理剪贴板。
                    match result {
                        Ok(text) => {
                            self.shared.clipboard_translating = false;
                            self.shared.clipboard_translation = Some((key, text));
                            flash_notice(&mut self.shared.clipboard_notice, &mut self.shared.clipboard_notice_until, "已翻译");
                        }
                        Err(error) => {
                            eprintln!("translate failed: {error}");
                            self.shared.clipboard_translating = false;
                            flash_notice(&mut self.shared.clipboard_notice, &mut self.shared.clipboard_notice_until, &error);
                        }
                    }
                    changed = true;
                }
                UiEvent::DockConfig => {
                    self.apply_dock_cfg();
                    changed = true;
                }
                UiEvent::Notice(notice) => {
                    if self.banner.push(notice) {
                        // 首条通知：启动动画定时器，逐帧推进滑入/停留/淡出。
                        let _ = unsafe {
                            SetTimer(
                                Some(self.banner_hwnd),
                                banner::BANNER_TIMER_ID,
                                ANIM_MS,
                                None,
                            )
                        };
                    }
                }
            }
        }

        // 模块与账号配置每 2 秒查一次修改时间：设置页（或手工编辑 data/*.json）保存后即时生效。
        if self.last_config_check.elapsed() >= std::time::Duration::from_secs(2) {
            self.last_config_check = Instant::now();

            let module_path = config_path_for("modules.json");
            let stamp = file_stamp(&module_path);
            if stamp != self.module_stamp {
                self.module_stamp = stamp;
                let modules = load_modules();
                if let Err(e) = self.capsule.apply_modules(modules.clone(), &self.shared) {
                    eprintln!("capsule modules reload failed: {e}");
                }
                self.shared.modules = modules;
                changed = true;
            }

            // 账号配置由独立 watch 进程自己按文件戳重载；主程序只记录戳，不再起 IMAP 线程。
            let account_path = config_path_for("mail-accounts.json");
            self.account_stamp = file_stamp(&account_path);

            // Dock 的托盘顺序/隐藏、固定程序：设置页写盘后 2 秒内热加载。
            let dock_path = dock_config::DockConfig::path();
            let stamp = file_stamp(&dock_path);
            if stamp != self.dock_stamp {
                self.dock_stamp = stamp;
                self.apply_dock_cfg();
                changed = true;
            }

            // 天气凭据由独立设置进程写入 qweather.conf：文件戳变了通知取数线程重读。
            let weather_path = weather::config_path();
            let stamp = file_stamp(&weather_path);
            if stamp != self.weather_stamp {
                self.weather_stamp = stamp;
                weather::request_reload();
            }

            let settings_path = config_path_for("settings.json");
            let stamp = file_stamp(&settings_path);
            if stamp != self.settings_stamp {
                self.settings_stamp = stamp;
                let scale = settings::load_capsule_font_scale();
                if (scale - self.shared.capsule_font_scale).abs() > 0.001 {
                    self.shared.capsule_font_scale = scale;
                    if let Err(e) = self.capsule.set_font_scale(scale) {
                        eprintln!("capsule font scale reload failed: {e}");
                    }
                }
                let style = settings::load_capsule_style();
                if style != self.capsule.style {
                    self.capsule.set_style(style);
                }
                // 主题写进共享状态：胶囊、Dock 与横幅的绘制都从这里读，切换后 2 秒内生效。
                let theme = settings::load_ui_theme();
                if theme != self.shared.ui_theme {
                    self.shared.ui_theme = theme;
                    self.banner.set_theme(theme);
                }
                // 悬停策略写盘后 2 秒内生效，不必重启 Dock。
                let mode = settings::load_hover_mode();
                if mode != hover_mode() {
                    set_hover_mode(mode);
                }
                let takeover = settings::load_takeover_win_key();
                if takeover != self.takeover_win.load(Ordering::Relaxed) {
                    self.takeover_win.store(takeover, Ordering::Relaxed);
                    if let Some(hook) = &mut self.win_hook {
                        hook.set_enabled(takeover);
                    }
                }
                self.dock_dedupe = settings::load_dock_dedupe_tray_windows();

                // 锁定倍率每次配置变更都重读：设置页在切换关闭时写入当时视觉尺寸。
                let main_fixed_scale = settings::load_main_fixed_scale();
                let banner_fixed_scale = settings::load_banner_fixed_scale();
                self.main_fixed_scale = main_fixed_scale;
                self.banner_fixed_scale = banner_fixed_scale;

                // 主程序跟随系统 DPI：开→按当前系统 DPI 重算；关→回到锁定倍率。
                let follow_dpi = settings::load_main_follow_system_dpi();
                if follow_dpi != self.main_follow_system_dpi {
                    self.main_follow_system_dpi = follow_dpi;
                    if follow_dpi {
                        if let Ok(monitors) = enumerate_monitors() {
                            if let Some(monitor) = monitors.first() {
                                self.apply_system_dpi(monitor.dpi);
                            }
                        }
                    } else {
                        self.apply_main_layout(fixed_dpi(main_fixed_scale));
                    }
                }

                // 横幅跟随系统 DPI：与主程序开关独立。开→按当前 DPI 重建；
                // 关→退回锁定倍率，两个方向都立即生效。
                let banner_follow_dpi = settings::load_banner_follow_system_dpi();
                if banner_follow_dpi != self.banner_follow_system_dpi {
                    self.banner_follow_system_dpi = banner_follow_dpi;
                    if let Ok(monitors) = enumerate_monitors() {
                        if let Some(monitor) = monitors.first() {
                            let dpi = if banner_follow_dpi {
                                monitor.dpi
                            } else {
                                fixed_dpi(banner_fixed_scale)
                            };
                            self.apply_banner_dpi(dpi, monitor);
                        }
                    }
                }

                // 胶囊整体缩放：首行、展开面板、字体一起等比重建，原地重新落位。
                let capsule_zoom = settings::load_capsule_scale();
                if (capsule_zoom - self.capsule_zoom).abs() > 0.001 {
                    self.capsule_zoom = capsule_zoom;
                    if let Err(e) = self.capsule.set_zoom(capsule_zoom, &self.shared) {
                        eprintln!("capsule zoom reload failed: {e}");
                    }
                }

                // Dock 整体缩放：重建每屏 Dock 并重新请求托盘大图，否则放大会糊。
                let dock_zoom = settings::load_dock_scale();
                if (dock_zoom - self.dock_zoom).abs() > 0.001 {
                    self.dock_zoom = dock_zoom;
                    for dock in &mut self.docks {
                        if let Err(e) = dock.set_zoom(dock_zoom) {
                            eprintln!("dock zoom reload failed: {e}");
                        }
                    }
                    // 用 Dock 实际 scale（关闭跟随时是锁定倍率），否则请求的系统大图会被缩小。
                    let icon_scale = self
                        .docks
                        .first()
                        .map(|dock| dock.metrics.scale)
                        .unwrap_or_else(|| Metrics::new(self.primary_monitor.dpi, dock_zoom).scale);
                    let request = (DESIGN_ICON_REQUEST * icon_scale).round().max(16.0) as u32;
                    set_tray_icon_size(request);
                    for app in &mut self.shared.tray {
                        app.icon = None;
                        app.refresh_icon(request);
                    }
                    if let Some(dock) = self.docks.first() {
                        self.banner.set_bottom_margin(
                            dock.metrics.dock_height + dock.metrics.px(8.0),
                        );
                    }
                    let primary = self.primary_monitor;
                    self.banner.place(&primary);
                }
                changed = true;
            }
        }

        // 明暗每次 tick 都解析：system 模式下系统主题切换不会改 settings.json 的戳，
        // 放在上面的 stamp 分支里就检测不到。只有实际明暗变了才切调色板并触发重绘。
        let light = settings::load_color_mode().is_light();
        if light != palette::is_light() {
            palette::set_light(light);
            changed = true;
        }

        // 托盘图标表每 tick 都查 generation（开销是一次锁读）：微信闪烁的亮/灭
        // 相位只有几百毫秒，200ms 采样是刻意选择，不能跟着窗口扫描一起降频。
        // 先刷托盘再取 tray_pids：托盘刚出现时运行图标不会先闪一帧再消失。
        let generation = self.icon_table.generation();
        if generation != self.last_generation {
            self.last_generation = generation;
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
            changed = true;
        }

        // 微信快照头像重新备份/切换后文件变了：托盘格按签名换图标。
        // 托盘 generation 不一定变（同一个微信还在跑），所以这里每 tick 轻查一次：
        // 只对 exe 是微信的格子做进程校验 + 头像时间戳比对，其余格直接跳过。
        let request = tray_icon_size();
        for app in &mut self.shared.tray {
            // exe 是微信的格子必查；exe 缺失但知道 pid 的也查一次（签名里会复核是不是微信）。
            let candidate = wechat_icons::is_wechat_exe(std::path::Path::new(&app.exe))
                || (app.pid != 0 && app.exe.is_empty());
            if candidate && app.icon_sig != wechat_icons::signature(app.pid, &app.exe) {
                if std::env::var_os("ASTRABAR_DEBUG_TRAY").is_some() {
                    eprintln!("[wechat-icon] {}", wechat_icons::debug_line(app.pid, &app.exe));
                }
                app.refresh_icon(request);
                changed = true;
            }
        }

        // 运行中的程序（事件驱动）：窗口显示/销毁/前台变化由 win_event_hook
        // 置脏并投递 WM_APP_REFRESH 立即触发；钩子漏掉的变化靠 ≥1s 兜底全扫补齐。
        // 静止期 EnumWindows（~2.5ms）从每 200ms 一次降到每秒一次。
        // 前台变化另有轻量分支：不做 EnumWindows，只刷指示点（语义与原 200ms 一致，
        // 事件路径比轮询还快一个 tick）。
        let scan_windows = win_event_hook::take_windows_dirty()
            || self
                .last_windows_scan
                .map(|t| t.elapsed() >= std::time::Duration::from_secs(1))
                .unwrap_or(true);
        let foreground_dirty = win_event_hook::take_foreground_dirty();
        if scan_windows {
            self.last_windows_scan = Some(Instant::now());
            let tray_pids = if self.dock_dedupe {
                tray_occupied_pids(&self.shared.tray)
            } else {
                HashSet::new()
            };
            if apps::refresh_windows(&mut self.shared.windows, &self.dock_cfg.pinned, &tray_pids) {
                changed = true;
            }
        } else if foreground_dirty {
            // 前台变了但窗口集合没变：就地刷 active 标志，省一次全扫。
            let foreground = unsafe { GetForegroundWindow() };
            for app in &mut self.shared.windows {
                let is_foreground = app.hwnds.iter().any(|h| *h == foreground);
                if app.active != is_foreground {
                    app.active = is_foreground;
                    changed = true;
                }
            }
        }
        let resized = {
            let Self { capsule, shared, .. } = self;
            capsule.refresh_collapsed_width(shared)
        };
        let focus_collapsed = self.capsule.check_focus_loss();
        if focus_collapsed {
            let _ = unsafe { SetTimer(Some(self.capsule.hwnd), TIMER_ANIM, ANIM_MS, None) };
        }
        changed || resized || focus_collapsed
    }
}

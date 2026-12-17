use super::*;

pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 崩溃日志必须最先装：windows 子系统下 panic 默认静默，装晚了早期 panic 抓不到。
    diag::init();

    // 桌面快捷方式的「切换微信账号」分支：只做凭据热替换 + 拉起微信，随后退出，
    // 不抢单实例锁、不初始化托盘/Dock/任务栏（已有一个星坞在跑时也能正常用）。
    if let Some(id) = astrabar::core::wechat::launch_id_from_args(std::env::args()) {
        let wechat = settings::load_wechat_settings();
        if wechat.has_data_dir() {
            let result = astrabar::core::wechat::restore(&id, &wechat, true);
            if !result.ok {
                astrabar::core::wechat::launch::message_box("星坞 微信快照", &result.text());
            }
        } else {
            astrabar::core::wechat::launch::message_box(
                "星坞 微信快照",
                "还没配置微信路径：先打开设置页 →「微信」，填好数据目录与安装目录并保存。",
            );
        }
        return Ok(());
    }

    // 交互态补采：opt-in 基准模式，在抢单实例锁/碰任务栏之前分流，
    // 用真实 Canvas/Fonts 和真实插桩函数驱动长正文滚动 + 托盘交互，落盘 perf.jsonl 后退出。
    if std::env::var_os("ASTRABAR_BENCH").is_some() {
        let token = bench::run()?;
        render::drain_gdi_pool();
        gdiplus_shutdown(token);
        return Ok(());
    }

    // 提权自检：exe 本身是 asInvoker（否则自启/guard 走 CreateProcess 会 740 闪退）。
    // 只有用户双击这条路径靠这里的 ShellExecute("runas") 弹 UAC 把自己提成 High；
    // 提权后的进程再用 CreateProcess 拉子进程，子进程继承 High token，无需各自提权。
    // 必须放在抢单实例锁之前：当前 Medium 进程不能占着锁退出，否则提权后的新进程抢不到。
    // 放在 wechat-launch / bench 早退之后：那两个分支不需要提权，且要保留原始参数语义。
    match astrabar::core::system::elevation::ensure_elevated() {
        Ok(astrabar::core::system::elevation::Elevated::Already) => {}
        // 已拉起提权实例：当前进程立刻退出，把舞台交给 High 进程。
        Ok(astrabar::core::system::elevation::Elevated::Relaunched) => return Ok(()),
        // UAC 被拒或不支持提权：继续以 Medium 跑仍会被 UIPI 拦，放弃启动。
        Ok(astrabar::core::system::elevation::Elevated::Declined) => {
            eprintln!("AstraBar 需要管理员权限（UAC 被拒或环境不支持）");
            return Err("elevation required".into());
        }
        Err(e) => return Err(e.into()),
    }

    // 单实例互斥体必须在所有副作用之前抢：否则第二个进程会先隐藏任务栏、
    // 抢走托盘托管和 Dock，再退出时会把第一个实例的界面一起搞乱。
    let _main_mutex = match MainMutex::acquire() {
        Ok(guard) => guard,
        Err(e) => {
            // 静默退出：任务栏此时已被首个实例隐藏，弹模态框反而可能不可见并卡住守护进程。
            eprintln!("AstraBar 已在运行: {e}");
            return Err(e.into());
        }
    };

    enable_per_monitor_dpi_awareness();
    // SHGetImageList 要 COM 才能拿到 48px 系统图标列表。
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };

    // 「所有应用」列表在后台线程预热，首次展开不同步遍历 Programs 目录。
    start_menu::warm_apps_async();

    // 先拿显示器 DPI：托盘图标按缩放后的物理尺寸请求，Dock/胶囊按 DPI 排版。
    let monitors = enumerate_monitors()?;
    let primary = *monitors.first().ok_or("no monitor found")?;
    let modules = load_modules();
    let capsule_zoom = settings::load_capsule_scale();
    let dock_zoom = settings::load_dock_scale();
    // 主界面不跟随时用锁定的设计倍率，启动时也不受系统缩放影响。
    let main_dpi = if settings::load_main_follow_system_dpi() {
        primary.dpi
    } else {
        fixed_dpi(settings::load_main_fixed_scale())
    };
    let mut capsule_metrics = Metrics::new(main_dpi, capsule_zoom);
    capsule_metrics.set_capsule_modules(&modules);
    // 托盘图标按 Dock 的实际显示尺寸请求原生大图，缩放变了也重新取。
    let dock_icon_scale = Metrics::new(main_dpi, dock_zoom).scale;
    set_tray_icon_size((DESIGN_ICON_REQUEST * dock_icon_scale).round() as u32);

    // 先从 Explorer 只读枚举一次图标，此时真任务栏还没被隐藏。
    let dock_cfg = dock_config::DockConfig::load();
    let initial_entries = enum_tray_entries();
    let mut initial_tray = apps_from_entries(initial_entries.clone(), &dock_cfg);
    let icon_table = Arc::new(IconTable::new());
    // 初始项必须同时进表：否则首次 generation 变化时 merge_apps 会把
    // 「只在启动时枚举到、之后再也不发通知」的图标当成已删除清掉（小米就是这种）。
    let _ = icon_table.sync(initial_entries);
    let placements = Arc::new(PlacementTable::new());

    // ASTRABAR_NO_HIDE_TASKBAR=1：只跳过隐藏系统任务栏，托盘托管照旧，方便看真实图标。
    // ASTRABAR_NO_TRAY_HOST=1：连托盘托管也跳过（不干扰系统托盘）。
    let no_hide = std::env::var_os("ASTRABAR_NO_HIDE_TASKBAR").is_some();
    let no_host = std::env::var_os("ASTRABAR_NO_TRAY_HOST").is_some();
    // 必须先隐藏真任务栏，再启动托盘托管：TrayHost 会广播 TaskbarCreated 让所有程序
    // 重新注册托盘图标，此时真任务栏还可见的话，程序会注册回 Explorer 而不是我们。
    let taskbar_hider = if no_hide {
        None
    } else {
        match TaskbarHider::start() {
            Ok(hider) => Some(hider),
            Err(e) => {
                eprintln!("taskbar hider not started: {e}");
                None
            }
        }
    };

    let tray_host = if no_host {
        None
    } else {
        match TrayHost::start(icon_table.clone(), placements.clone()) {
            Ok(host) => Some(host),
            Err(e) => {
                eprintln!("tray host not started, falling back to read-only: {e}");
                None
            }
        }
    };

    let token = gdiplus_startup()?;

    // 图标要等 GDI+ 起来再建：微信快照头像也走这条路径（GDI+ 解码）。
    for app in initial_tray.iter_mut() {
        app.refresh_icon(tray_icon_size());
    }

    // 后台数据线程的结果统一进这个 channel，UI 线程每 200ms 取一次。
    // 设置窗口的网络测试/定位也复用它，所以要在建窗前先创建。
    let (tx, rx) = mpsc::channel::<UiEvent>();

    let now = chrono::Local::now();
    let weekdays = ["一", "二", "三", "四", "五", "六", "日"];
    let wd = now.weekday().num_days_from_monday() as usize % 7;
    let dock_dedupe = settings::load_dock_dedupe_tray_windows();
    let mut windows = Vec::new();
    let tray_pids = if dock_dedupe {
        tray_occupied_pids(&initial_tray)
    } else {
        HashSet::new()
    };
    apps::refresh_windows(&mut windows, &dock_cfg.pinned, &tray_pids);
    let shared = Shared {
        windows,
        tray: initial_tray,
        clock: now.format("%H:%M").to_string(),
        date: format!("{}月{}日 星期{}", now.month(), now.day(), weekdays[wd]),
        weather: "天气获取中".into(),
        weather_snapshot: WeatherSnapshot::default(),
        mail_unread: 0,
        weather_scroll: 0.0,
        weather_warn_expanded: false,
        clipboard_translation: None,
        clipboard_translating: false,
        clipboard: Arc::new(Mutex::new(clipboard::History::load())),
        clipboard_selected: None,
        clipboard_scroll: 0,
        clipboard_notice: String::new(),
        clipboard_notice_until: Instant::now(),
        modules: modules.clone(),
        capsule_font_scale: settings::load_capsule_font_scale(),
        ui_theme: settings::load_ui_theme(),
    };

    // 主进程所有低频周期任务统一注册到调度器；高频 UI 动画仍走 Win32 定时器。
    let mut scheduler = scheduler::Scheduler::new();

    let config_tx = tx.clone();
    scheduler.register(
        "config",
        Duration::from_secs(2),
        Duration::from_secs(2),
        move || {
            let _ = config_tx.send(UiEvent::ConfigTick);
        },
    );

    let calendar_tx = tx.clone();
    scheduler.register(
        "calendar",
        Duration::from_secs(30),
        Duration::from_secs(30),
        move || {
            let config = astrabar::core::calendar::store::load_config();
            if !config.enabled {
                return;
            }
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
                if calendar_tx.send(UiEvent::Notice(banner_notice)).is_err() {
                    return;
                }
                astrabar::core::calendar::mark_notified(&mut cache, notice.id);
            }
        },
    );

    let weather_rt = weather::new_runtime();
    let wifi_rt = weather_rt.clone();
    let wifi_tx = tx.clone();
    scheduler.register(
        "weather-wifi",
        Duration::from_secs(15),
        Duration::from_secs(15),
        move || {
            if weather::check_wifi(&wifi_rt) {
                let _ = wifi_tx.send(UiEvent::WeatherWake);
            }
        },
    );
    let fetch_rt = weather_rt.clone();
    let fetch_emit = tx.clone();
    let fetch_notice = tx.clone();
    scheduler.register(
        "weather-fetch",
        Duration::from_secs(600),
        Duration::ZERO,
        move || {
            weather::fetch_once(
                &fetch_rt,
                |snapshot| {
                    let _ = fetch_emit.send(UiEvent::Weather(snapshot));
                },
                |notice| {
                    let _ = fetch_notice.send(UiEvent::Notice(notice));
                },
            );
        },
    );

    let brightness_runner = Arc::new(Mutex::new(auto_brightness::Runner::new()));
    scheduler.register(
        "auto-brightness",
        auto_brightness::TICK_INTERVAL,
        auto_brightness::TICK_INTERVAL,
        move || {
            if let Ok(mut runner) = brightness_runner.lock() {
                runner.tick();
            }
        },
    );
    scheduler.start();

    // 日历：启动时后台同步一次飞书日程/任务写缓存，不阻塞启动；到期提醒由调度器判定。
    if astrabar::core::calendar::store::load_config().enabled {
        std::thread::spawn(|| {
            let cache = astrabar::core::calendar::sync_once();
            astrabar::core::support::debug(&format!("calendar sync: {}", cache.status));
        });
    }

    // IMAP 连接与邮件正文都在独立进程；主程序只监听 IPC 通知。
    let mail_bridge = MailBridge::start(tx.clone());

    // 托盘全量列表（含隐藏项）由 Dock 刷新写入；设置子进程改 dock.json 后主程序热加载。
    let tray_list: dock_config::TrayList = Arc::new(Mutex::new(Vec::new()));

    let mut docks = Vec::new();
    for monitor in &monitors {
        let m = Metrics::new(main_dpi, dock_zoom);
        let dock_y = monitor.bottom - m.dock_height - m.px(8.0);
        let hwnd = create_overlay_window(
            monitor.left + (monitor.width() - m.dock_min_width) / 2,
            dock_y,
            m.dock_min_width,
            m.dock_height,
            Some(overlay_proc),
        )?;
        let mut dock = DockWindow::new(hwnd, m, monitor, dock_zoom)?;
        // DockWindow 构造函数按 monitor.dpi 记了原始 DPI；统一改成主界面实际布局用的 DPI。
        dock.dpi = main_dpi;
        dock.draw(&shared);
        docks.push(dock);
    }
    let first_dock = docks.first().map(|d| d.hwnd);

    // 启动时先按 settings.json 定悬停策略，避免前 2 秒仍用默认原版。
    // 明暗在绘制前定好：system 模式此刻读一次系统主题，之后随设置文件热加载。
    palette::set_light(settings::load_color_mode().is_light());
    set_hover_mode(settings::load_hover_mode());
    let capsule_style = settings::load_capsule_style();
    let capsule_x = primary.left + (primary.width() - capsule_metrics.capsule_width) / 2;
    let capsule_y = match capsule_style {
        settings::CapsuleStyle::Sticky => {
            primary.top - capsule_sticky_overscan(capsule_metrics.scale)
        }
        settings::CapsuleStyle::Capsule => {
            primary.top + capsule_metrics.px(DESIGN_CAPSULE_TOP_GAP)
        }
    };
    let capsule_hwnd = create_overlay_window(
        capsule_x,
        capsule_y,
        capsule_metrics.capsule_width,
        capsule_metrics.capsule_height,
        Some(overlay_proc),
    )?;
    let mut capsule = CapsuleWindow::new(
        capsule_hwnd,
        capsule_metrics,
        &primary,
        modules.clone(),
        capsule_style,
        capsule_zoom,
    )?;
    capsule.dpi = main_dpi;
    capsule.snap_collapsed_width(&shared);
    capsule.draw(&shared);

    // Ctrl+Alt+O 退出热键：注册到胶囊窗口，消息进同一个 UI 线程队列。
    // 被别的程序占用时只记日志，不影响启动；任务栏隐藏后这是主要退出入口。
    if let Err(e) = unsafe { register_quit_hotkey(capsule_hwnd) } {
        eprintln!("Ctrl+Alt+O 热键注册失败: {e:?}");
    }

    // 通用通知横幅：右下角分层窗口，创建后立刻隐藏；画布按需分配（首条通知才建 DIB）。
    // 和胶囊共用 overlay_proc，按 hwnd 分发消息，不额外起消息循环。
    let banner_hwnd = create_overlay_window(
        primary.right,
        primary.bottom,
        1,
        1,
        Some(overlay_proc),
    )?;
    // 关闭跟随时用锁定的设计倍率：系统缩放变化后重启也不会把横幅带偏。
    let banner_dpi = if settings::load_banner_follow_system_dpi() {
        primary.dpi
    } else {
        fixed_dpi(settings::load_banner_fixed_scale())
    };
    let mut banner_stack = banner::BannerStack::new(banner_hwnd, banner_dpi);
    // 启动时若配置里已经是放大后的 Dock，横幅也要按新高度留白，别压在 Dock 上。
    if let Some(dock) = docks.first() {
        banner_stack.set_bottom_margin(dock.metrics.dock_height + dock.metrics.px(8.0));
    }
    banner_stack.place(&primary);
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::ShowWindow(
            banner_hwnd,
            windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
        )
    };

    // 开始菜单与自绘右键菜单各占一个分层窗，都复用 overlay_proc。
    let start_menu = start_menu::StartMenuWindow::new(primary.dpi, Some(overlay_proc))?;
    let start_hwnd = start_menu.hwnd;
    let menu = popup_menu::PopupMenu::new(primary.dpi, Some(overlay_proc))?;
    let takeover_win = Arc::new(AtomicBool::new(settings::load_takeover_win_key()));
    let win_hook = match win_key_hook::WinKeyHook::install(
        start_hwnd,
        WM_START_TOGGLE,
        takeover_win.clone(),
    ) {
        Ok(hook) => Some(hook),
        Err(e) => {
            eprintln!("Win 键钩子安装失败，开始按钮仍可用: {e}");
            None
        }
    };

    let wheel_enabled = Arc::new(AtomicBool::new(false));
    let wheel_hook = match mouse_wheel_hook::MouseWheelHook::install(capsule_hwnd, wheel_enabled.clone()) {
        Ok(hook) => Some(hook),
        Err(e) => {
            eprintln!("滚轮转发钩子安装失败，展开面板将不能滚轮: {e}");
            None
        }
    };

    // 窗口事件钩子：窗口显示/销毁/前台变化立即置脏并投递 WM_APP_REFRESH，
    // refresh_data 由「每 200ms 无条件全扫」改为「事件触发 + 每 1s 兜底」。
    let (event_hooks, first_scan) = match win_event_hook::install(first_dock.unwrap_or(capsule_hwnd)) {
        Ok(hooks) => (hooks, None),
        Err(e) => {
            eprintln!("窗口事件钩子安装失败，退回纯轮询模式: {e}");
            (Vec::new(), Some(Instant::now()))
        }
    };

    // 槽位矩形与托盘宿主位置由 AppState::sync_placements 统一维护，
    // 因为 Dock 宽度会随格数变化。

    let last_generation = icon_table.generation();
    let state = AppState {
        docks,
        capsule,
        banner: banner_stack,
        banner_hwnd,
        shared,
        icon_table: icon_table.clone(),
        placements: placements.clone(),
        tx,
        rx,
        mail_bridge,
        translate_cfg: match TranslateConfig::load() {
            Ok(cfg) => Some(cfg),
            Err(e) => {
                eprintln!("translate config not loaded: {e}");
                None
            }
        },
        dock_cfg,
        dock_dedupe,
        main_follow_system_dpi: settings::load_main_follow_system_dpi(),
        main_fixed_scale: settings::load_main_fixed_scale(),
        banner_follow_system_dpi: settings::load_banner_follow_system_dpi(),
        banner_fixed_scale: settings::load_banner_fixed_scale(),
        capsule_zoom,
        dock_zoom,
        primary_monitor: primary,
        tray_list,
        start_menu,
        start_cfg: start_menu::StartConfig::load(),
        menu,
        menu_app: None,
        menu_pick: None,
        win_hook,
        event_hooks,
        // None = 钩子就绪、启动首帧等事件/兜底触发；钩子失败时退回立即全扫的轮询语义。
        last_windows_scan: first_scan,
        _wheel_hook: wheel_hook,
        wheel_enabled,
        takeover_win,
        module_stamp: file_stamp(&config_path_for("modules.json")),
        account_stamp: file_stamp(&config_path_for("mail-accounts.json")),
        settings_stamp: file_stamp(&config_path_for("settings.json")),
        dock_stamp: file_stamp(&dock_config::DockConfig::path()),
        weather_stamp: file_stamp(&weather::config_path()),
        scheduler,
        last_generation,
        last_clock_secs: now.timestamp(),
    };
    state.sync_placements();
    APP.with(|cell| *cell.borrow_mut() = Some(state));

    if let Some(hwnd) = first_dock {
        // 200ms 取样：微信闪烁的亮/灭相位约几百毫秒，500ms 会漏掉一半。
        let _ = unsafe { SetTimer(Some(hwnd), TIMER_DATA, 200, None) };
    }
    // 设置页与菜单的定时器按可见性挂/摘——
    // 设置页 open() 挂、WM_CLOSE 摘；菜单由 kick_popup_timer 挂、WM_TIMER 里收起即摘。
    // 启动时两者都不可见，不再无条件常驻。

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // 先停调度器，避免退出收尾时还有任务往 UI channel 投递或改亮度。
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            app.scheduler.stop();
        }
    });

    unsafe { unregister_hotkeys(capsule_hwnd) };

    // 消息循环结束（收到 WM_QUIT）后摘窗口事件钩子。
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            win_event_hook::uninstall(&app.event_hooks);
            app.event_hooks.clear();
        }
    });

    // 把线程本地聚合的高频计数（逐字测量等）一次性落盘。
    astrabar::core::support::perf::dump_counters();

    // 退出前把 800ms 合并窗口内尚未落盘的剪贴板变更写回。
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            if let Ok(mut history) = app.shared.clipboard.lock() {
                history.flush();
            }
        }
    });

    // 停 IPC 监听、释放端口；watch 进程检测到端口消失会自行退出。
    APP.with(|cell| {
        if let Some(app) = cell.borrow_mut().as_mut() {
            if let Some(bridge) = app.mail_bridge.take() {
                bridge.stop();
            }
        }
    });

    // 先释放 GDI+ 资源，再关闭 GDI+，最后恢复任务栏。
    APP.with(|cell| {
        cell.borrow_mut().take();
    });
    // 先删池里的 brush/pen/path，线程局部析构晚于 GdiplusShutdown。
    render::drain_gdi_pool();
    gdiplus_shutdown(token);
    drop(tray_host);
    drop(taskbar_hider);
    Ok(())
}

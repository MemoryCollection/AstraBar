use super::*;

/// 把悬停进入/离开转发给托盘程序。
/// at 是图标槽位中心（物理屏幕坐标）——应用按首条消息的位置一次性自摆浮窗。
/// 消息怎么编码由 core 的 HoverMode 决定：原版一律 v3 无坐标；Orbit 方式 v4 带坐标。
pub fn forward_hover(
    shared: &Shared,
    table: &Arc<IconTable>,
    index: usize,
    enter: bool,
    at: (i32, i32),
) {
    let Some(app) = shared.tray.get(index) else { return };
    let (sx, sy) = at;
    let ok = send_hover(table, app.hwnd, app.uid, enter, sx, sy);
    // 发不出去是常态：Explorer 自绘的图标（音量、网络、任务管理器）callback_msg 是 0，
    // 它们本来就不接悬停消息。只有排查时才打。
    if std::env::var_os("ASTRABAR_DEBUG_HOVER").is_some() {
        eprintln!(
            "hover slot[{index}] enter={enter} at=({sx},{sy}) hwnd={} uid={} ok={ok} tip={:?}",
            app.hwnd, app.uid, app.tip
        );
    }
}

/// 托盘去重键：按进程去重。微信等多开程序每个账号是独立进程，
/// 必须各占一个槽位；同一进程注册的多个托盘图标才合并成一个。
/// pid 拿不到时退回 hwnd+uid，避免把所有未知项并成一项。
pub fn dedupe_key(pid: u32, hwnd: usize, uid: u32) -> String {
    if pid != 0 {
        format!("pid:{pid}")
    } else {
        format!("h:{hwnd}:{uid}")
    }
}

/// 「托盘与运行程序格去重」：收集托盘已占用的 PID。
///
/// 按 PID 精确匹配：微信多开各实例是独立进程，各自有独立托盘图标，
/// 只有那些 PID 的运行窗口不从源头加载；某个实例没注册托盘图标时，
/// 它的 PID 不在集合里，运行格照常显示，不会被误伤。
pub fn tray_occupied_pids(tray: &[DockApp]) -> HashSet<u32> {
    tray.iter().filter(|a| a.pid != 0).map(|a| a.pid).collect()
}

/// 把表项转成 Dock 格：按 PID 去重，保持槽位稳定。
/// 不按 blink_off 过滤条目：微信来消息时托盘会「显示→消失→显示→消失」，
/// 一旦删掉条目整排图标就会左右跳。这里槽位恒定，灭帧只让图标本身不画。
pub fn apps_from_entries(entries: Vec<IconEntry>, cfg: &dock_config::DockConfig) -> Vec<DockApp> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<DockApp> = Vec::new();
    for e in entries {
        // 微信 4.x 同 exe 派生的子进程也会注册托盘图标：槽位键仍按原 pid 保持
        // 原有去重行为（不合并槽位），只把「归属的主实例 pid」交给 Dock 认账号。
        let pid = if crate::wechat_icons::is_wechat_exe(std::path::Path::new(&e.exe)) {
            crate::wechat_icons::canonical_pid(e.pid)
        } else {
            e.pid
        };
        let key = dedupe_key(e.pid, e.identity.hwnd, e.identity.uid);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key.clone());
        let stable = dock_config::stable_key(&e.identity, &e.exe, &e.tip);
        let hidden = cfg.is_hidden(&stable);
        // 隐藏项仍在表里跟踪闪烁，但不占 Dock 槽位。
        if hidden {
            continue;
        }
        out.push(DockApp::new(
            key,
            pid,
            stable,
            e.identity.hwnd,
            e.identity.uid,
            e.tip,
            e.exe,
            e.pixels,
            e.blink_off,
        ));
        if out.len() >= TRAY_MAX {
            break;
        }
    }
    // 用户拖出来的顺序优先；新图标（配置里没有）按通知顺序追加末尾。
    out.sort_by_key(|a| cfg.rank(&a.stable_key));
    out
}

pub fn apps_from_table(table: &IconTable, cfg: &dock_config::DockConfig) -> Vec<DockApp> {
    apps_from_entries(table.snapshot(), cfg)
}

/// 设置页的托盘列表：包含被隐藏的项，按「配置顺序 + 新项追加」排列。
pub fn tray_list_from_table(table: &IconTable, cfg: &dock_config::DockConfig) -> Vec<dock_config::TrayInfo> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for e in table.snapshot() {
        let key = dedupe_key(e.pid, e.identity.hwnd, e.identity.uid);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let stable = dock_config::stable_key(&e.identity, &e.exe, &e.tip);
        out.push(dock_config::TrayInfo {
            hidden: cfg.is_hidden(&stable),
            name: dock_config::display_name(&e.exe, &e.tip),
            key: stable,
        });
    }
    out.sort_by_key(|i| cfg.rank(&i.key));
    out
}

/// 启动时从 Explorer 托盘读现存图标。
///
/// 关键：这些项必须同时进 IconTable。原做法只填 shared.tray、表是空的，
/// 第一次有程序发通知（generation 变化）时 merge_apps 会把所有「不在表里」
/// 的初始项当成已删除清掉——小米这类注册完就不再发通知的图标从此永远消失。
pub fn enum_tray_entries() -> Vec<IconEntry> {
    let mut out: Vec<IconEntry> = enumerate(tray_icon_size())
        .into_iter()
        .map(|a| IconEntry {
            identity: a.identity,
            pid: a.pid,
            exe: a.exe,
            pixels: a.pixels,
            tip: a.tip,
            callback_msg: a.callback_msg,
            version: a.version,
            generation: 0,
            blink_off: false,
        })
        .collect();

    // 兜底：read_all 不按 callback_msg>=0x400 过滤，能捞到 enumerate 漏掉的图标
    // （小米的回调消息号可能落在低区间）。图标从 exe 资源取，取不到再问窗口。
    let size = tray_icon_size();
    for a in tray_registry::read_all() {
        let identity = TrayIdentity { hwnd: a.hwnd, uid: a.uid, guid: None };
        if out.iter().any(|e| e.identity.matches(&identity)) {
            continue;
        }
        let pid = pid_from_hwnd(a.hwnd);
        let exe = if a.exe.is_empty() { exe_from_pid(pid) } else { a.exe };
        let pixels = if !exe.is_empty() {
            icon_from_exe_hd(&exe, size).ok()
        } else {
            None
        }
        .or_else(|| icon_from_hwnd(a.hwnd, size).ok())
        .unwrap_or_default();
        if pixels.is_empty() {
            continue;
        }
        out.push(IconEntry {
            identity,
            pid,
            exe,
            pixels: std::sync::Arc::new(pixels),
            tip: a.tip,
            callback_msg: a.msg,
            version: a.ver,
            generation: 0,
            blink_off: false,
        });
    }
    if std::env::var_os("ASTRABAR_DEBUG_TRAY").is_some() {
        eprintln!("tray enum: {} entries", out.len());
        for e in &out {
            eprintln!(
                "  pid={} exe={:?} tip={:?} hwnd={} uid={} msg=0x{:x} ver={} px={}",
                e.pid, e.exe, e.tip, e.identity.hwnd, e.identity.uid,
                e.callback_msg, e.version, e.pixels.rgba.len()
            );
        }
    }
    out
}

/// 文件修改时间变化即触发热加载；读不到时返回 None（首次也会加载一次）。
pub fn file_stamp(path: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}


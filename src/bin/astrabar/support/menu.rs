use super::*;

/// WinApp 不能直接 Clone（IconBitmap 不实现 Clone），菜单只需要一个轻量快照。
pub struct AppMenuInfo {
    pub title: String,
    pub exe: String,
    pub pinned: bool,
    pub hwnds: Vec<HWND>,
    /// 与 hwnds 一一对应的窗口标题（多窗口格子的左键选择菜单用）。
    pub titles: Vec<String>,
}

pub trait MenuSnapshot {
    fn cloned_slot(&self) -> Option<AppMenuInfo>;
}

impl MenuSnapshot for Option<&apps::WinApp> {
    fn cloned_slot(&self) -> Option<AppMenuInfo> {
        self.map(|a| AppMenuInfo {
            title: a.title.clone(),
            exe: a.exe.to_string_lossy().to_string(),
            pinned: a.pinned,
            hwnds: a.hwnds.clone(),
            titles: a.titles.clone(),
        })
    }
}

/// 运行中程序格右键：自绘菜单，视觉与 Dock / 开始菜单一致。
/// 菜单项：关闭/启动、固定或取消固定、打开文件所在位置、任务管理器。
pub fn show_window_menu(
    menu: &mut popup_menu::PopupMenu,
    monitor: win32_overlay::Monitor,
    app: &AppMenuInfo,
) {
    use popup_menu::MenuLine;
    let title = if app.title.chars().count() > 20 {
        app.title.chars().take(20).collect::<String>() + "…"
    } else {
        app.title.clone()
    };
    let pin_label = if app.pinned { "从 Dock 取消固定" } else { "固定到 Dock" };
    let close_label = if app.hwnds.len() > 1 { "关闭所有窗口" } else { "关闭窗口" };
    let lines = vec![
        MenuLine::Item(if title.is_empty() { "程序" } else { &title }.to_string()),
        MenuLine::Separator,
        MenuLine::Item(if app.hwnds.is_empty() { "启动程序" } else { close_label }.to_string()),
        MenuLine::Item(pin_label.to_string()),
        MenuLine::Item("打开文件所在位置".to_string()),
        MenuLine::Separator,
        MenuLine::Item("任务管理器".to_string()),
    ];
    menu.show(cursor_screen(), &monitor, lines);
}

/// 把菜单标题截到指定字数，超出加省略号（单行菜单宽度有限）。
fn clamp_label(text: &str, max_chars: usize) -> String {
    if text.chars().count() > max_chars {
        text.chars().take(max_chars).collect::<String>() + "…"
    } else {
        text.to_string()
    }
}

/// 多窗口应用格左键单击：列出该应用的每个窗口，点选后切到对应窗口。
/// 菜单项下标与 app.hwnds 一一对应（没有分隔行）。
pub fn show_window_picker(
    menu: &mut popup_menu::PopupMenu,
    monitor: win32_overlay::Monitor,
    app: &AppMenuInfo,
    anchor: (i32, i32),
) {
    use popup_menu::MenuLine;
    let lines: Vec<MenuLine> = app
        .hwnds
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let raw = app.titles.get(i).map(String::as_str).unwrap_or("");
            let label = if raw.trim().is_empty() {
                format!("窗口 {}", i + 1)
            } else {
                clamp_label(raw.trim(), 24)
            };
            MenuLine::Item(label)
        })
        .collect();
    if lines.is_empty() {
        return;
    }
    menu.show(anchor, &monitor, lines);
}

/// 自绘菜单的落点执行（下标与 show_window_menu 的 lines 一一对应）。
pub fn apply_window_menu_action(
    index: usize,
    app: &AppMenuInfo,
    cfg: &mut dock_config::DockConfig,
    tx: &mpsc::Sender<UiEvent>,
    tray_list: &dock_config::TrayList,
) {
    diag::log("menu", format!("apply begin index={}", index));
    match index {
        2 => {
            if app.hwnds.is_empty() {
                apps::launch_path(std::path::Path::new(&app.exe));
            } else {
                for hwnd in &app.hwnds {
                    let _ = unsafe {
                        windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                            Some(*hwnd), WM_CLOSE, WPARAM(0), LPARAM(0),
                        )
                    };
                }
            }
        }
        3 => {
            let key = app.exe.trim().to_lowercase();
            if app.pinned {
                cfg.pinned.retain(|p| p.trim().to_lowercase() != key);
            } else if !key.is_empty()
                && !cfg.pinned.iter().any(|p| p.trim().to_lowercase() == key)
            {
                cfg.pinned.push(app.exe.clone());
            }
            if let Err(e) = cfg.save() {
                eprintln!("save pinned apps failed: {e}");
            }
            let mut list = tray_list.lock().unwrap_or_else(|e| e.into_inner());
            list.sort_by_key(|i| cfg.rank(&i.key));
            drop(list);
            let _ = tx.send(UiEvent::DockConfig);
        }
        4 => apps::reveal(std::path::Path::new(&app.exe)),
        6 => apps::open_task_manager(),
        _ => {}
    }
}

/// 统一的 ShellExecuteW 包装：开始菜单与电源按钮共用。
pub fn shell_open(target: &str, params: Option<&str>) {
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let args: Vec<u16> = params.unwrap_or("").encode_utf16().chain(std::iter::once(0)).collect();
    let _ = unsafe {
        ShellExecuteW(
            None,
            None,
            PCWSTR(file.as_ptr()),
            PCWSTR(args.as_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// 以管理员权限启动固定项：ShellExecuteW 的 "runas" 动词会弹 UAC 提权。
/// 用户拒绝提权时 ShellExecuteW 返回错误码，这里不打扰 UI，静默失败即可。
pub fn shell_open_admin(target: &str) {
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain(std::iter::once(0)).collect();
    let _ = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// 显示桌面：Explorer 自己的 Shell_TrayWnd 收到 WM_COMMAND 0x520 即切换桌面。
/// 直接模拟 Win+D 会被输入法/焦点状态干扰，这里优先走 Explorer。
pub fn show_desktop() {
    let class: Vec<u16> = "Shell_TrayWnd".encode_utf16().chain(std::iter::once(0)).collect();
    let tray = unsafe { FindWindowW(PCWSTR(class.as_ptr()), None) };
    if let Ok(hwnd) = tray {
        // 用 PostMessage 而不是 SendMessage：Explorer 卡住时不能把 UI 线程一起挂住。
        let sent = unsafe {
            PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(0x520), LPARAM(0))
        };
        if sent.is_ok() {
            return;
        }
    }
    // Explorer 不在时用 SendInput 补一个 Win+D（注入事件不会被 Win 键钩子当物理按下）。
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_D, VK_LWIN,
    };
    unsafe {
        keybd_event(VK_LWIN.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_D.0 as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(VK_D.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

pub fn power_action(action: start_menu::PowerAction) {
    match action {
        start_menu::PowerAction::Settings => shell_open("ms-settings:", None),
        // 用 shutdown.exe 而不是 ExitWindowsEx：后者要先调整 SeShutdownPrivilege，
        // 而且 /t 0 不给倒计时，点一下就走，和用户预期一致。
        start_menu::PowerAction::Shutdown => shell_open("shutdown.exe", Some("-s -t 0")),
        start_menu::PowerAction::Restart => shell_open("shutdown.exe", Some("-r -t 0")),
        start_menu::PowerAction::Lock => {
            let _ = unsafe { LockWorkStation() };
        }
    }
}

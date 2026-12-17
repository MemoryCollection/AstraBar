//! 运行中程序枚举：给 Dock 补上「任务栏按钮」那一半。
//!
//! 规则贴近系统任务栏：只留可见、有标题、非工具窗、非 cloaked 的顶层窗口；
//! **同一应用的多个窗口合并成一格**（槽位里图标叠放，左键单击弹菜单选窗口）；
//! 微信多开每个实例（主进程）各占一格，保留各自的快照头像；
//! 图标走 `app_icons::resolve`（exe → 包应用 AUMID → 窗口图标），点击切到该窗口，
//! 前台时最小化。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, DestroyIcon, EnumWindows, GetAncestor, GetClassNameW, GetForegroundWindow,
    GetWindow, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow, ShowWindow, SwitchToThisWindow,
    GA_ROOTOWNER, GWL_EXSTYLE, GW_OWNER, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use crate::app_icons;
use crate::render::IconBitmap;

/// Dock 上最多摆几个程序图标，超出的不显示（槽位有限，托盘侧还要留位置）。
pub const WINDOW_MAX: usize = 10;

/// 一个应用在 Dock 上的一格：同一应用（exe）的多个顶层窗口合并在这里。
/// hwnds / titles 一一对应（EnumWindows 的 z 序，靠前的在前），多窗口时图标叠放，
/// 左键单击弹菜单选窗口。固定项（pinned）即使没在运行也占一格，hwnds 为空，
/// 点击时启动 exe。
pub struct WinApp {
    /// 图标与微信头像归属的进程：普通程序取首个窗口的 pid，微信取主实例 pid。
    pub pid: u32,
    pub exe: PathBuf,
    pub hwnds: Vec<HWND>,
    /// 与 hwnds 一一对应的窗口标题，窗口选择菜单用。
    pub titles: Vec<String>,
    pub title: String,
    /// 这一格里是否有窗口正处于前台，绘制底部指示点用。
    pub active: bool,
    pub icon: Option<IconBitmap>,
    /// 用户在设置页「固定到 Dock」的程序；hwnds 为空表示当前未运行。
    pub pinned: bool,
    /// 图标取过但失败了就不再重试，避免每 200ms 打一次 shell。
    pub(crate) icon_tried: bool,
    /// 当前图标对应的微信快照头像签名；变了就重建（头像当图标）。
    pub icon_sig: String,
}

impl WinApp {
    pub fn key(&self) -> String {
        exe_key(&self.exe)
    }

    /// 同一应用的多个窗口是否叠在一格里（绘制叠放图示 + 左键弹选择菜单）。
    pub fn has_multiple_windows(&self) -> bool {
        self.hwnds.len() > 1
    }
}

/// 槽位归并键：普通程序按 exe 全路径归并同一应用的多个窗口；
/// 微信多开每个实例是独立进程，按主实例 pid 分开保留各自头像。
fn slot_key(exe: &Path, pid: u32) -> String {
    if crate::wechat_icons::is_wechat_exe(exe) {
        format!("wechat:{pid}")
    } else {
        let key = exe_key(exe);
        if key.is_empty() {
            format!("pid:{pid}")
        } else {
            key
        }
    }
}

/// 固定项按 exe 全路径比对，大小写无关（Windows 路径不区分大小写）。
pub fn exe_key(path: &Path) -> String {
    path.to_string_lossy().trim().to_lowercase()
}

impl WinApp {
    /// 这一格是否含前台窗口（用 refresh 时算好的快照，绘制热路径不查系统）。
    pub fn is_active(&self) -> bool {
        self.active
    }
}

use std::collections::HashSet;

/// 重新扫一遍窗口，就地更新列表并复用已有图标。返回 true 表示需要重绘。
///
/// `pinned` 是用户固定到 Dock 的 exe 路径（顺序即显示顺序）。固定项即使没在运行
/// 也占一格；已在运行的固定程序把命中的那格标成 pinned（不会「启动器 + 任务按钮」双份）。
/// `tray_pids` 是「托盘与运行格去重」下托盘已占用的 PID：这些进程的窗口在源头就
/// 不加载成运行格（不是先加载再隐藏），按 PID 精确匹配，微信多开各实例互不影响。
pub fn refresh_windows(
    list: &mut Vec<WinApp>,
    pinned: &[String],
    tray_pids: &HashSet<u32>,
) -> bool {
    astrabar::perf_scope!("apps.refresh_windows");
    let own_pid = std::process::id();
    let mut raw: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(collect_window),
            LPARAM(&mut raw as *mut Vec<HWND> as isize),
        );
    }

    let mut fresh: Vec<WinApp> = Vec::with_capacity(WINDOW_MAX);
    for hwnd in raw {
        if !is_task_window(hwnd, own_pid) {
            continue;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == 0 || pid == own_pid {
            continue;
        }
        // 去重：托盘已有该 PID 的图标，运行区从源头就不加载，避免先显示再消失。
        if tray_pids.contains(&pid) {
            continue;
        }
        let title = window_title(hwnd);
        if title.is_empty() {
            continue;
        }
        // exe 路径对活进程永不变化。旧格还含这个窗口就说明它一直活着，直接认旧 exe——
        // 省掉每 200ms 对每个运行程序 OpenProcess + QueryFullProcessImageNameW 的一次查询。
        let exe = list
            .iter()
            .find(|o| o.hwnds.contains(&hwnd))
            .map(|o| o.exe.clone())
            .unwrap_or_else(|| process_exe(pid).unwrap_or_default());
        // 微信多开按主实例 pid 分槽；普通程序同一 exe 的窗口都并进一格。
        let slot_pid = if crate::wechat_icons::is_wechat_exe(&exe) {
            crate::wechat_icons::canonical_pid(pid)
        } else {
            pid
        };
        let key = slot_key(&exe, slot_pid);
        if let Some(app) = fresh
            .iter_mut()
            .find(|a| slot_key(&a.exe, a.pid) == key)
        {
            app.hwnds.push(hwnd);
            app.titles.push(title);
            continue;
        }
        if fresh.len() >= WINDOW_MAX {
            break;
        }
        fresh.push(WinApp {
            pid: slot_pid,
            exe,
            hwnds: vec![hwnd],
            titles: vec![title.clone()],
            title,
            active: false,
            icon: None,
            pinned: false,
            icon_tried: false,
            icon_sig: String::new(),
        });
    }

    // 固定项：按配置顺序排在前面；已经在运行的程序只把那格标成 pinned，不再造启动器。
    let mut ordered: Vec<WinApp> = Vec::with_capacity(WINDOW_MAX);
    for path in pinned {
        let key = path.trim().to_lowercase();
        if key.is_empty() || ordered.iter().any(|a| a.key() == key) {
            continue;
        }
        if let Some(pos) = fresh.iter().position(|a| a.key() == key) {
            let mut app = fresh.remove(pos);
            app.pinned = true;
            ordered.push(app);
        } else {
            let exe = PathBuf::from(path);
            let title = exe
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| key.clone());
            ordered.push(WinApp {
                pid: 0,
                exe,
                hwnds: Vec::new(),
                titles: Vec::new(),
                title,
                active: false,
                icon: None,
                pinned: true,
                icon_tried: false,
                icon_sig: String::new(),
            });
        }
        if ordered.len() >= WINDOW_MAX {
            break;
        }
    }
    fresh.truncate(WINDOW_MAX.saturating_sub(ordered.len()));
    ordered.extend(fresh);
    let mut fresh = ordered;

    // 前台归属也要参与变更判定，否则切窗口时底部指示点不会动。
    let foreground = unsafe { GetForegroundWindow() };
    for app in fresh.iter_mut() {
        app.active = app.hwnds.iter().any(|h| *h == foreground);
    }

    // 槽位顺序必须稳定：按上次的顺序排，新程序追加到末尾。
    // 固定项已经在前面按配置排好了，这里只稳定「运行中但未固定」那一段。
    let mut pool = fresh;
    let pinned_count = pool.iter().take_while(|a| a.pinned).count();
    let mut head: Vec<WinApp> = pool.drain(..pinned_count).collect();
    let mut tail: Vec<WinApp> = Vec::with_capacity(pool.len());
    for old in list.iter().filter(|a| !a.pinned) {
        let old_key = slot_key(&old.exe, old.pid);
        if let Some(pos) = pool.iter().position(|a| slot_key(&a.exe, a.pid) == old_key) {
            tail.push(pool.remove(pos));
        }
    }
    tail.extend(pool);
    head.extend(tail);
    let mut fresh = head;

    // 图标按槽位复用：先按归并键认回自己的旧格（普通程序 exe 路径、微信主实例 pid），
    // 再按 exe 路径兜底（固定启动器 pid=0 只能按路径找）。不按 PID 兜底：
    // PID 被系统回收给新程序时会把上一个程序的图标挂到新程序上。
    // 关键：旧格仍留着图标给下一个实例，这里用 try_clone 让每格都有独立位图，
    // 不 take() 旧位图——否则同一个旧槽位被多格命中时后续格会拿到 None 且继承
    // icon_tried=true，从此永远黑图。
    for app in fresh.iter_mut() {
        let key = slot_key(&app.exe, app.pid);
        let reuse = list
            .iter()
            .position(|o| slot_key(&o.exe, o.pid) == key)
            .or_else(|| list.iter().position(|o| o.key() == app.key()));
        // 微信实例的头像签名：换账号/重新备份后头像文件变了，图标必须跟着重建。
        // 非微信程序直接给空签名，不必每个格都去查进程。
        let avatar_sig = if crate::wechat_icons::is_wechat_exe(&app.exe) {
            crate::wechat_icons::signature(app.pid, &app.exe.to_string_lossy())
        } else {
            String::new()
        };
        let mut fetch = false;
        if let Some(i) = reuse {
            let old = &list[i];
            let sig_changed = old.icon_sig != avatar_sig;
            match old.icon.as_ref() {
                Some(icon) if !sig_changed => {
                    if let Some(clone) = icon.try_clone() {
                        app.icon = Some(clone);
                        app.icon_tried = true;
                    } else {
                        // GDI+ 克隆失败，下面重新要一张。
                        fetch = true;
                    }
                }
                Some(_) => fetch = true, // 头像变了：不能用旧图标
                None => {
                    // 旧格没图标：沿用「是否试过」，避免每 200ms 反复问 shell。
                    app.icon_tried = old.icon_tried;
                    fetch = sig_changed || !old.icon_tried;
                }
            }
        } else {
            fetch = true;
        }
        // 微信优先用快照头像；头像不可用才走 exe → AUMID → 窗口图标的常规链路。
        if fetch {
            app.icon_tried = true;
            app.icon = crate::wechat_icons::icon(app.pid, &app.exe.to_string_lossy())
                .and_then(|(pixels, _)| IconBitmap::new(&pixels))
                .or_else(|| app_icons::resolve(app.pid, &app.exe, &app.hwnds));
        }
        app.icon_sig = avatar_sig;
    }

    let changed = list.len() != fresh.len()
        || list.iter().zip(fresh.iter()).any(|(a, b)| {
            a.pid != b.pid
                || a.title != b.title
                || a.titles != b.titles
                || a.hwnds != b.hwnds
                || a.active != b.active
                || a.pinned != b.pinned
                || a.icon_sig != b.icon_sig
        });

    if changed && std::env::var_os("ASTRABAR_DEBUG_WINDOWS").is_some() {
        for (i, app) in fresh.iter().enumerate() {
            eprintln!(
                "dock window[{i}] pid={} active={} hwnds={} title={:?} exe={}",
                app.pid,
                app.active,
                app.hwnds.len(),
                app.title,
                app.exe.display()
            );
        }
    }

    *list = fresh;
    changed
}

/// 点击 Dock 上的程序格：固定但未运行时启动程序，运行中的前台就最小化、否则拉到前台。
pub fn toggle(app: &WinApp) {
    if app.hwnds.is_empty() {
        if !app.exe.as_os_str().is_empty() {
            launch_path(&app.exe);
        }
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    if app.hwnds.iter().any(|h| *h == fg) {
        if !fg.0.is_null() {
            let _ = unsafe { ShowWindow(fg, SW_MINIMIZE) };
        }
        return;
    }
    if let Some(&target) = app.hwnds.first() {
        activate(target);
    }
}

/// 启动一个 exe（固定项未运行时点击）。
pub fn launch_path(path: &Path) {
    if path.as_os_str().is_empty() {
        return;
    }
    let file: Vec<u16> = OsStr::new(path.as_os_str()).encode_wide().chain(std::iter::once(0)).collect();
    let op: Vec<u16> = OsStr::new("open").encode_wide().chain(std::iter::once(0)).collect();
    let _ = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// 右键菜单「打开文件所在位置」：用资源管理器选中该文件。
pub fn reveal(path: &Path) {
    if path.as_os_str().is_empty() {
        return;
    }
    let params = format!("/select,\"{}\"", path.to_string_lossy());
    let mut p: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();
    let exe: Vec<u16> = OsStr::new("explorer.exe").encode_wide().chain(std::iter::once(0)).collect();
    let _ = unsafe {
        ShellExecuteW(
            None,
            None,
            PCWSTR(exe.as_ptr()),
            PCWSTR(p.as_mut_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// 右键菜单「任务管理器」。
pub fn open_task_manager() {
    let exe: Vec<u16> = OsStr::new("taskmgr.exe").encode_wide().chain(std::iter::once(0)).collect();
    let _ = unsafe {
        ShellExecuteW(None, None, PCWSTR(exe.as_ptr()), None, None, SW_SHOWNORMAL)
    };
}

/// 把指定窗口切到前台（多窗口格子左键菜单选中后调用）。
pub fn activate_window(hwnd: HWND) {
    activate(hwnd);
}

/// 前台锁会挡住 SetForegroundWindow：先把自己的输入队列挂到当前前台线程上再切，
/// 仍失败（有的程序很顽固）就退回 SwitchToThisWindow。
fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let our_tid = GetCurrentThreadId();
        let mut fg_pid = 0u32;
        let fg_tid = GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        let attached = fg_tid != 0 && fg_tid != our_tid && AttachThreadInput(our_tid, fg_tid, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(our_tid, fg_tid, false);
        }
        if GetForegroundWindow() != hwnd {
            SwitchToThisWindow(hwnd, false);
        }
    }
}

unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let list = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    list.push(hwnd);
    BOOL(1)
}

fn is_task_window(hwnd: HWND, own_pid: u32) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let app_window = ex & WS_EX_APPWINDOW.0 != 0;
        if ex & WS_EX_TOOLWINDOW.0 != 0 && !app_window {
            return false;
        }
        // 有 owner 的通常是对话框/浮窗，除非它自己声明成 APPWINDOW。
        let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
        if !owner.0.is_null() && !app_window {
            return false;
        }
        if !owner.0.is_null() && GetAncestor(hwnd, GA_ROOTOWNER) != hwnd {
            return false;
        }
        // cloaked：UWP 被挂起、或在别的虚拟桌面上，任务栏也不显示。
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == own_pid {
            return false;
        }
        !matches!(
            window_class(hwnd).as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "TrayNotifyWnd"
                | "AstraBarOverlay"
                // 面板是自己的伴生进程，算浮层不算「运行中的程序」。
                | "AstraBar.QuickPanel.Wry"
                | "Windows.UI.Core.CoreWindow"
                | "ApplicationManager_DesktopShellWindow"
                | "Shell_SecondaryTrayWnd"
        )
    }
}

fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize]).trim().to_string()
}

/// 进程 exe 全路径，用 QueryFullProcessImageNameW（比 GetModuleFileNameEx 省权限）。
fn process_exe(pid: u32) -> Option<PathBuf> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

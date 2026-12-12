//! 微信进程：启动拿 pid、校验 pid 是不是微信、把窗口置前。

use std::path::Path;

use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsHungAppWindow,
    IsIconic, IsWindowVisible, MessageBoxW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    MB_ICONWARNING, MB_OK,
};

/// 进程是不是微信主程序（Weixin.exe / WeChat.exe）。pid 复用后也不会认错。
pub fn is_wechat_pid(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let Some(path) = process_exe(pid) else { return false };
    let name = Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name == "weixin.exe" || name == "wechat.exe"
}

/// 进程 exe 全路径。
pub fn process_exe(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// 进程表里的一行：只留判断归属需要的三个字段。
struct ProcRow {
    pid: u32,
    parent: u32,
    exe_wechat: bool,
}

fn process_table() -> Vec<ProcRow> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W::default();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            out.push(ProcRow {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe_wechat: name.eq_ignore_ascii_case("Weixin.exe")
                    || name.eq_ignore_ascii_case("WeChat.exe"),
            });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

/// 微信 4.x 会用同一个 exe 派生渲染/工具/崩溃上报进程，它们的 PID 各不相同，
/// 托盘图标与窗口却可能挂在这些子进程上。按 PID 认账号前先归到主实例：
/// 一路向上找父进程，直到父进程不是微信为止（主进程的父进程是 explorer 或本程序）。
pub fn canonical_pid(pid: u32) -> u32 {
    if pid == 0 {
        return 0;
    }
    let table = process_table();
    let is_wechat = |p: u32| {
        table
            .iter()
            .find(|r| r.pid == p)
            .map(|r| r.exe_wechat)
            .unwrap_or(false)
    };
    let mut current = pid;
    if !is_wechat(current) {
        return pid;
    }
    // 层数上限防父链成环（手动关联进程时可能出现）。
    for _ in 0..16 {
        let parent = table
            .iter()
            .find(|r| r.pid == current)
            .map(|r| r.parent)
            .unwrap_or(0);
        if parent == 0 || !is_wechat(parent) {
            break;
        }
        current = parent;
    }
    current
}

/// 当前还活着的微信**主实例**（多开会有多个）。
/// 只算父进程不是微信的那些：子进程（渲染/工具）不能当实例认。
pub fn live_wechat_pids() -> Vec<u32> {
    let table = process_table();
    table
        .iter()
        .filter(|r| r.exe_wechat)
        .filter(|r| {
            !table
                .iter()
                .any(|p| p.pid == r.parent && p.exe_wechat)
        })
        .map(|r| r.pid)
        .collect()
}

/// 拉一个微信实例，返回本次的 pid（多开场景必须用这个 pid 判断登录态）。
pub fn launch_wechat(exe: &Path) -> Result<u32, String> {
    let working_dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let child = std::process::Command::new(exe)
        .current_dir(working_dir)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(child.id())
}

/// 等目标 pid 的窗口出现并置前；最多等 timeout_ms。
pub fn bring_to_front(pid: u32, timeout_ms: u64) -> bool {
    let Some(hwnd) = find_window(pid, timeout_ms) else {
        return false;
    };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = BringWindowToTop(hwnd);
        if GetForegroundWindow() == hwnd {
            return true;
        }

        let foreground = GetForegroundWindow();
        let foreground_tid = if foreground.0.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, None)
        };
        let our_tid = GetCurrentThreadId();
        // 前台线程卡死时挂接会把自己一起拖住，这类情况宁可不抢焦点。
        if foreground_tid == 0 || foreground_tid == our_tid || IsHungAppWindow(foreground).as_bool()
        {
            return false;
        }
        if !AttachThreadInput(our_tid, foreground_tid, true).as_bool() {
            return false;
        }
        let _ = SetForegroundWindow(hwnd);
        let _ = BringWindowToTop(hwnd);
        let _ = AttachThreadInput(our_tid, foreground_tid, false);
        GetForegroundWindow() == hwnd
    }
}

fn find_window(pid: u32, timeout_ms: u64) -> Option<HWND> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    loop {
        if let Some(hwnd) = window_of_pid(pid) {
            return Some(hwnd);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn window_of_pid(pid: u32) -> Option<HWND> {
    struct Search {
        pid: u32,
        found: HWND,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        if !unsafe { IsWindowVisible(hwnd).as_bool() } {
            return BOOL(1);
        }
        let mut window_pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut window_pid)) };
        if window_pid != search.pid {
            return BOOL(1);
        }
        search.found = hwnd;
        BOOL(0) // 找到就停
    }

    let mut search = Search { pid, found: HWND::default() };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize));
    }
    (!search.found.0.is_null()).then_some(search.found)
}

/// 解析 `--wechat-launch <账号ID>` / `--wechat-launch=<账号ID>`（兼容旧别名 --wechat-login）。
pub fn launch_id_from_args<I: Iterator<Item = String>>(mut args: I) -> Option<String> {
    let mut id = None;
    while let Some(arg) = args.next() {
        if arg == "--wechat-launch" || arg == "--wechat-login" {
            if let Some(value) = args.next() {
                id = Some(value.trim_matches('"').to_string());
            }
        } else if let Some(value) = arg
            .strip_prefix("--wechat-launch=")
            .or_else(|| arg.strip_prefix("--wechat-login="))
        {
            id = Some(value.trim_matches('"').to_string());
        }
    }
    id.filter(|s| !s.trim().is_empty())
}

/// 命令行入口失败时没控制台可打印，用系统消息框告诉用户原因。
pub fn message_box(title: &str, text: &str) {
    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let text_w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(text_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            MB_OK | MB_ICONWARNING,
        );
    }
}

//! AstraBar 守护进程：等主程序退出后重启资源管理器。
//!
//! 为什么需要它：主程序正常收尾时靠 Drop 恢复任务栏与工作区，但被强杀 / 崩溃时
//! 这个收尾不会执行——系统任务栏仍是隐藏状态、工作区仍被撑满整屏，只能重启
//! Explorer 才能干净恢复。守护进程就是干这件事的。
//!
//! 用法：
//!   astrabar-guard                 拉起同目录的 astrabar.exe 并看守
//!   astrabar-guard --pid 1234      看守一个已经在跑的进程
//!   ASTRABAR_GUARD_NO_RESTART=1    只记录不重启（调试用）

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    OpenProcess, WaitForSingleObject, INFINITE, PROCESS_ACCESS_RIGHTS,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsWindowVisible};

/// 不给子进程弹黑框。
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAIN_EXE: &str = "astrabar.exe";

fn main() {
    let mut pid: Option<u32> = None;
    let mut passthrough: Vec<OsString> = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().to_string();
        if text == "--pid" {
            pid = args.next().and_then(|v| v.to_string_lossy().parse().ok());
        } else if let Some(rest) = text.strip_prefix("--pid=") {
            pid = rest.parse().ok();
        } else {
            passthrough.push(arg);
        }
    }

    log(&format!("guard start, watch pid={pid:?}"));

    let _exit_code = match pid {
        // 看守已有进程：SYNCHRONIZE 拿句柄，等它变信号。
        Some(pid) => {
            wait_pid(pid);
            0
        }
        // 默认模式：拉起同目录的主程序，等它自己结束。
        None => {
            let exe = main_exe_path();
            if !exe.exists() {
                log(&format!("main exe not found: {}", exe.display()));
                return;
            }
            let child = Command::new(&exe)
                .args(passthrough)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
            match child {
                Ok(mut child) => {
                    log(&format!("main started: {}", exe.display()));
                    let status = child.wait();
                    log(&format!("main exited: {status:?}"));
                    status.map(|s| s.code().unwrap_or(-1)).unwrap_or(-1)
                }
                Err(e) => {
                    log(&format!("spawn main failed: {e}"));
                    return;
                }
            }
        }
    };

    if std::env::var_os("ASTRABAR_GUARD_NO_RESTART").is_some() {
        log("restart skipped (ASTRABAR_GUARD_NO_RESTART)");
        return;
    }
    // 给主程序的收尾一点时间：即使它已经走了 Drop，托盘与任务栏的还原是广播消息。
    std::thread::sleep(Duration::from_millis(400));
    // 主程序正常退出时 Drop 已经把任务栏放回来了，这时没必要再重启 Explorer
    // （那会把资源管理器窗口全关掉）。只有任务栏仍不可见才算没收干净。
    let force = std::env::var_os("ASTRABAR_GUARD_FORCE_RESTART").is_some();
    if !force && shell_healthy() {
        log("shell already healthy, restart skipped");
        return;
    }
    restart_explorer();
}

/// 任务栏窗口存在且可见，说明资源管理器是正常的。
fn shell_healthy() -> bool {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }
        .map(|hwnd| unsafe { IsWindowVisible(hwnd).as_bool() })
        .unwrap_or(false)
}

fn main_exe_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(MAIN_EXE)))
        .unwrap_or_else(|| PathBuf::from(MAIN_EXE))
}

fn wait_pid(pid: u32) {
    // SYNCHRONIZE = 0x00100000，等句柄用；windows-rs 没有单独导出这个常量。
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let access = PROCESS_ACCESS_RIGHTS(PROCESS_QUERY_LIMITED_INFORMATION.0 | SYNCHRONIZE);
    let handle = unsafe { OpenProcess(access, false, pid) };
    match handle {
        Ok(handle) => {
            wait_handle(handle);
            let _ = unsafe { CloseHandle(handle) };
        }
        Err(e) => {
            // 进程早就没了也算正常：直接往下走恢复流程。
            log(&format!("open pid {pid} failed ({e}), assuming exited"));
        }
    }
}

fn wait_handle(handle: HANDLE) {
    let _ = unsafe { WaitForSingleObject(handle, INFINITE) };
}

/// 关掉 Explorer 再拉起来。Explorer 被 /F 杀掉通常不会自启，但系统开了
/// AutoRestartShell 时会自己回来；所以先等它自己回，超时才手动拉起，
/// 避免多开一个「此电脑」窗口。
///
/// 注意：不要用 `cmd /C start explorer.exe`——在无控制台的进程里会「拒绝访问」，
/// 直接 spawn explorer.exe 才稳定（explorer 自己会接回 shell 的角色）。
fn restart_explorer() {
    log("restarting explorer");
    run_tool("taskkill", &["/F", "/IM", "explorer.exe"]);

    if wait_shell(Duration::from_millis(2000)) {
        log("shell restarted by auto-restart");
        return;
    }
    start_explorer();
    if wait_shell(Duration::from_millis(6000)) {
        log("shell restarted");
    } else {
        log("shell still missing after restart");
    }
}

fn start_explorer() {
    match Command::new("explorer.exe").spawn() {
        Ok(_) => log("explorer.exe spawned"),
        Err(e) => log(&format!("spawn explorer failed: {e}")),
    }
}

/// 轮询 Shell_TrayWnd 是否存在，用来判断资源管理器回来了没有。
fn wait_shell(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if shell_present() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn shell_present() -> bool {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None).is_ok() }
}

fn run_tool(program: &str, args: &[&str]) {
    let result = Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    match result {
        Ok(status) => log(&format!("{program} {args:?} -> {status}")),
        Err(e) => log(&format!("{program} {args:?} failed: {e}")),
    }
}

/// 守护进程本身没有界面，日志落在 exe 旁边的 guard.log，出问题只看这一个文件。
fn log(message: &str) {
    use std::io::Write;
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("[{seconds}] {message}\n");
    let path = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("guard.log")))
        .unwrap_or_else(|| PathBuf::from("guard.log"));
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

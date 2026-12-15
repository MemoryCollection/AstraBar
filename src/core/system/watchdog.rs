//! @file       watchdog.rs
//! @role      命名互斥体（单实例 + 生命周期令牌）与守护进程启动
//! @functions
//!   - MainMutex::acquire() -> Result<Self, String>  原子抢主互斥体（含 abandoned 消化 + 持锁者诊断）
//!   - MainMutex::was_abandoned() -> bool            上次实例是否异常退出（遗弃互斥体）
//!   - InstanceMark                                  持锁者 PID 标记（写/读/清，仅诊断用）
//!   - spawn_guard() -> Result<(), String>           从 exe 同目录拉起 detached 守护进程
//!   - wide(name) -> Vec<u16>                        (private-ish) UTF-16 + NUL，供 Win32 API 使用
//! @depends    windows-rs (Win32_System_Threading), std::process, std::time, core::support
//! @state      主程序持有互斥体直到消息循环结束才释放；守护进程见信号即恢复任务栏。
//!             抢锁用一次 CreateMutexW+Wait(0) 原子完成「探测遗弃 + 获取所有权」，避开
//!             probe 后重抢的竞态窗口；强杀重启抢锁失败要重试，别误判「已有实例」。

use crate::core::support::{atomic_write_text, data_path};

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcessId, GetExitCodeProcess, OpenProcess, ReleaseMutex,
    WaitForSingleObject, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

/// GetExitCodeProcess 的 STILL_ACTIVE 值（windows-rs 未导出）。
const STILL_ACTIVE: u32 = 259;

/// 主程序生命周期令牌：会话局部，避免跨用户会话串台。
/// 守护进程等待这个互斥体；正常释放 = 优雅退出，遗弃 = 崩溃/被强杀。
pub const MAIN_MUTEX_NAME: &str = r"Local\AstraBar.MainGuard";
/// 守护进程单例锁，防止多个守护进程同时重启 Explorer。
/// 守护是独立 exe，名字在 guard/src/main.rs 中镜像一份；主程序侧仅作契约记录。
#[allow(dead_code)]
pub const GUARD_MUTEX_NAME: &str = r"Local\AstraBar.GuardSingleton";
/// 守护进程可执行文件名（Cargo 自动发现 src/bin/*.rs 生成同名 exe）。
pub const GUARD_EXE: &str = "astrabar-guard.exe";

/// 把 Win32 对象名编码成 UTF-16 + NUL（windows::w! 只接受字面量，名称要做常量共享）。
pub fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 主程序持有的命名互斥体。Drop 时释放所有权，守护进程随之被唤醒。
pub struct MainMutex {
    handle: HANDLE,
    abandoned: bool,
}

/// `instance.lock` 的内容：仅用于「已有一实例」时给出持锁者诊断。
#[derive(Debug, PartialEq, Eq)]
struct InstanceMark {
    pid: u32,
    started_unix: u64,
}

impl InstanceMark {
    fn path() -> std::path::PathBuf {
        data_path("instance.lock")
    }

    fn encode(&self) -> String {
        format!("{}\n{}", self.pid, self.started_unix)
    }

    fn decode(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let pid = lines.next()?.trim().parse().ok()?;
        let started_unix = lines.next()?.trim().parse().ok()?;
        Some(Self { pid, started_unix })
    }

    /// 抢锁成功后写标记；写失败不影响主流程（纯诊断用途）。
    fn write() {
        let started_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let text = Self { pid: unsafe { GetCurrentProcessId() }, started_unix }.encode();
        let _ = atomic_write_text(&Self::path(), &text);
    }

    /// 退出时只删属于自己的标记；否则会误删另一实例的标记。
    fn clear() {
        let Ok(text) = std::fs::read_to_string(Self::path()) else { return };
        if Self::decode(&text).is_some_and(|m| m.pid == unsafe { GetCurrentProcessId() }) {
            let _ = std::fs::remove_file(Self::path());
        }
    }

    /// 读标记并给出人类可读的持锁者描述；若进程已退出则返回 None（陈旧标记）。
    fn describe_holder() -> Option<String> {
        let text = std::fs::read_to_string(Self::path()).ok()?;
        let mark = Self::decode(&text)?;
        if !process_alive(mark.pid) {
            return None;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let age = secs.saturating_sub(mark.started_unix);
        Some(format!("PID {}（已运行约 {} 秒）", mark.pid, age))
    }
}

/// PID 是否仍存活（STILL_ACTIVE 且句柄可打开）。
fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut code = 0u32;
        let alive = GetExitCodeProcess(handle, &mut code).is_ok() && code == STILL_ACTIVE;
        let _ = CloseHandle(handle);
        alive
    }
}

/// 强杀重启时旧守护可能正在消费遗弃状态（拿到后要 log + Release），
/// 这个窗口里抢锁会拿到 `WAIT_TIMEOUT`；给几次机会，别把「重启」误判成「已有实例」。
const ACQUIRE_RETRIES: usize = 8;
const ACQUIRE_RETRY: Duration = Duration::from_millis(120);

impl MainMutex {
    /// 原子抢锁：一次 `CreateMutexW + Wait(0)` 完成「探测遗弃 + 获取所有权」，
    /// 不采用先 Release 再重抢的写法，避免守护进程插队夺锁的竞态窗口。
    ///
    /// - `WAIT_ABANDONED`：上次实例崩溃/强杀遗留 → 所有权已归我们，记入 abandoned；
    /// - `WAIT_TIMEOUT`：可能是真有另一实例，也可能是旧守护正在消费遗弃锁 → 重试；
    /// - `WAIT_FAILED`：打不开/系统异常 → 明确报错，绝不带着无效句柄继续启动。
    pub fn acquire() -> Result<Self, String> {
        let name = wide(MAIN_MUTEX_NAME);
        let mut last_holder: Option<String> = None;

        for attempt in 0..ACQUIRE_RETRIES {
            let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
                .map_err(|e| format!("创建主互斥体失败: {e}"))?;
            let wait = unsafe { WaitForSingleObject(handle, 0) };
            match wait {
                WAIT_OBJECT_0 | WAIT_ABANDONED => {
                    let abandoned = wait == WAIT_ABANDONED;
                    InstanceMark::write();
                    return Ok(Self { handle, abandoned });
                }
                WAIT_TIMEOUT => {
                    let _ = unsafe { CloseHandle(handle) };
                    if attempt + 1 == ACQUIRE_RETRIES {
                        last_holder = InstanceMark::describe_holder();
                    } else {
                        std::thread::sleep(ACQUIRE_RETRY);
                    }
                }
                WAIT_FAILED => {
                    let _ = unsafe { CloseHandle(handle) };
                    return Err(format!("等待主互斥体失败: {}", std::io::Error::last_os_error()));
                }
                _ => {
                    let _ = unsafe { CloseHandle(handle) };
                    return Err(format!("主互斥体返回未知状态: {wait:?}"));
                }
            }
        }

        let hint = match last_holder {
            Some(holder) => format!("（持锁者：{holder}）"),
            None => String::new(),
        };
        Err(format!("已有 AstraBar 实例在运行{hint}"))
    }

    /// 上次实例是否因崩溃/强杀遗留了互斥体（仅用于启动日志）。
    pub fn was_abandoned(&self) -> bool {
        self.abandoned
    }
}

impl Drop for MainMutex {
    fn drop(&mut self) {
        let _ = unsafe { ReleaseMutex(self.handle) };
        let _ = unsafe { CloseHandle(self.handle) };
        InstanceMark::clear();
    }
}

/// 启动守护进程：脱离主程序控制台，文件缺失只降级不致命。
/// 刻意不走 child_job：守护进程要在主程序退出后恢复任务栏，不能被作业一起终止。
pub fn spawn_guard() -> Result<(), String> {
    let exe = guard_exe_path()?;
    let mut cmd = Command::new(&exe);
    cmd.creation_flags(DETACHED_PROCESS.0 | CREATE_NEW_PROCESS_GROUP.0);
    cmd.spawn().map_err(|e| format!("启动 {} 失败: {e}", exe.display()))?;
    Ok(())
}

/// 守护进程路径：跟随主程序 exe，开发期 target/debug 与安装目录都适用。
fn guard_exe_path() -> Result<PathBuf, String> {
    let current = std::env::current_exe().map_err(|e| format!("取当前 exe 路径失败: {e}"))?;
    let path = current.parent().unwrap_or(Path::new(".")).join(GUARD_EXE);
    if !path.is_file() {
        return Err(format!("找不到 {}", path.display()));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::{process_alive, wide, InstanceMark, GUARD_EXE, GUARD_MUTEX_NAME, MAIN_MUTEX_NAME};

    #[test]
    fn mutex_names_are_session_local_and_distinct() {
        assert!(MAIN_MUTEX_NAME.starts_with(r"Local\AstraBar."));
        assert!(GUARD_MUTEX_NAME.starts_with(r"Local\AstraBar."));
        assert_ne!(MAIN_MUTEX_NAME, GUARD_MUTEX_NAME);
        assert_eq!(wide(MAIN_MUTEX_NAME).last(), Some(&0));
    }

    #[test]
    fn guard_exe_name_is_explicit() {
        assert_eq!(GUARD_EXE, "astrabar-guard.exe");
    }

    #[test]
    fn instance_mark_roundtrip_and_stale_detection() {
        let mark = InstanceMark { pid: 12345, started_unix: 1_700_000_000 };
        let text = mark.encode();
        assert_eq!(InstanceMark::decode(&text), Some(mark));
        assert_eq!(InstanceMark::decode("not-a-pid\n123"), None);
        assert_eq!(InstanceMark::decode("123\n"), None);
        // 不可能存在的 PID 必判为已退出（陈旧标记不应被当成持锁者）。
        assert!(!process_alive(u32::MAX));
        assert!(process_alive(unsafe { windows::Win32::System::Threading::GetCurrentProcessId() }));
    }
}

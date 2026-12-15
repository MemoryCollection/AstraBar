//! 星坞子进程的生命周期：统一挂进一个带 KILL_ON_JOB_CLOSE 的 Job Object。
//!
//! 为什么不用「退出前逐个 kill」：主程序被强杀 / 崩溃时没有收尾机会，子进程会变孤儿。
//! 作业句柄只由主程序持有，进程一结束（无论正常还是异常）系统就关闭最后一个句柄并
//! 终止作业内全部进程，连子进程后续拉起的 WebView2 等孙进程也一并带走。
//!
//! 刻意不把守护进程放进作业：它要在主程序退出后恢复任务栏，必须活得比主程序久。
//! 同理，开始菜单里由用户打开的外部程序也不走这里。
//!
//! 这里用原生 CreateProcessW 而不是 Rust Command：Command 内部会自行管理
//! CREATE_SUSPENDED，无法保证「入作业前子进程一直挂起」。原生路径先挂起、
//! 再分配作业、最后用 PROCESS_INFORMATION 里的线程句柄恢复，全程无竞态窗口。

use std::ffi::{c_void, OsStr};
use std::io;
use std::mem::{size_of, size_of_val};
use std::path::Path;
use std::sync::OnceLock;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JobObjectExtendedLimitInformation,
};
use windows::Win32::System::Threading::{
    CreateProcessW, ResumeThread, TerminateProcess, CREATE_SUSPENDED, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, STARTUPINFOW,
};

/// 作业句柄随主程序进程存活；这里故意不做 Drop，进程退出时由系统统一关闭。
struct JobHandle(HANDLE);

// SAFETY: HANDLE 只是内核对象的引用，进程内跨线程共享由 OnceLock 的同步语义保证。
unsafe impl Send for JobHandle {}
unsafe impl Sync for JobHandle {}

static JOB: OnceLock<Option<JobHandle>> = OnceLock::new();

/// 取（必要时创建）子进程作业。创建失败返回 None，调用方照常启动子进程，只是失去联动退出。
fn job() -> Option<HANDLE> {
    JOB.get_or_init(|| unsafe {
        let handle = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            size_of_val(&info) as u32,
        );
        if let Err(e) = set {
            eprintln!("设置子进程作业失败: {e}");
            let _ = CloseHandle(handle);
            return None;
        }
        Some(JobHandle(handle))
    })
    .as_ref()
    .map(|h| h.0)
}

/// 把一个已存在的进程句柄纳入作业。
pub fn assign_process(process: HANDLE) -> bool {
    let Some(job) = job() else { return false };
    match unsafe { AssignProcessToJobObject(job, process) } {
        Ok(()) => true,
        Err(e) => {
            eprintln!("子进程加入作业失败: {e}");
            false
        }
    }
}

/// Windows 命令行参数转义：含空白/引号时加引号，并正确处理结尾反斜杠。
fn quote_arg(arg: &str) -> String {
    if !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                if slashes > 0 {
                    out.push_str(&"\\".repeat(slashes));
                    slashes = 0;
                }
                out.push(c);
            }
        }
    }
    if slashes > 0 {
        out.push_str(&"\\".repeat(slashes * 2));
    }
    out.push('"');
    out
}

/// 启动子进程：挂起 → 入作业 → 恢复。作业创建失败时降级为普通启动，不影响功能。
///
/// `flags` 是额外创建标志（例如 mail-watch 的 CREATE_NO_WINDOW）；
/// CREATE_SUSPENDED 由这里统一追加，调用方不要重复传。
pub fn spawn_with_flags<S: AsRef<OsStr>>(
    exe: &Path,
    args: &[S],
    flags: PROCESS_CREATION_FLAGS,
) -> io::Result<()> {
    let mut line = quote_arg(&exe.to_string_lossy());
    for arg in args {
        line.push(' ');
        line.push_str(&quote_arg(&arg.as_ref().to_string_lossy()));
    }
    line.push('\0');
    let mut cmdline: Vec<u16> = line.encode_utf16().collect();
    let mut si = STARTUPINFOW::default();
    si.cb = size_of::<STARTUPINFOW>() as u32;
    let mut pi = PROCESS_INFORMATION::default();

    unsafe {
        CreateProcessW(
            None,
            Some(PWSTR(cmdline.as_mut_ptr())),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS(flags.0 | CREATE_SUSPENDED.0),
            None,
            None,
            &si,
            &mut pi,
        )?;
        assign_process(pi.hProcess);
        let resumed = ResumeThread(pi.hThread) != u32::MAX;
        if !resumed {
            // 恢复失败会留下一个永远挂起的进程，必须清掉。
            let err = io::Error::last_os_error();
            let _ = TerminateProcess(pi.hProcess, 1);
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
            return Err(err);
        }
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    Ok(())
}

/// 启动一个跟随主程序退出的子进程。
pub fn spawn<S: AsRef<OsStr>>(exe: &Path, args: &[S]) -> io::Result<()> {
    spawn_with_flags(exe, args, PROCESS_CREATION_FLAGS(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn child_is_resumed_and_runs() {
        // 留在工作区内，且路径不带空格：cmd.exe 用自己的引号规则，避免干扰断言。
        let marker = std::env::current_dir()
            .unwrap_or_default()
            .join("astrabar-child-job-test.txt");
        let _ = std::fs::remove_file(&marker);
        let script = format!("echo ok > {}", marker.display());
        spawn(Path::new("cmd.exe"), &["/c", script.as_str()]).expect("子进程应启动并恢复");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !marker.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let written = marker.exists();
        let _ = std::fs::remove_file(&marker);
        assert!(written, "子进程恢复后应能执行并写出文件");
    }

    #[test]
    fn quoting_handles_spaces_and_trailing_slashes() {
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg("a b"), "\"a b\"");
        assert_eq!(quote_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quote_arg("C:\\dir with space\\"), "\"C:\\dir with space\\\\\"");
    }
}

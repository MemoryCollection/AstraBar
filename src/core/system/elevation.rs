//! 自我提权（self-elevation）。
//!
//! 为什么不用 manifest 的 `requireAdministrator`：那是加载器层的声明，只对
//! ShellExecute（用户双击）生效；程序内部所有启动路径——开机自启（HKCU Run）、
//! guard 拉主程序、child_job 拉子进程——走的都是 CreateProcess，对带该 manifest
//! 的 exe 一律返回 ERROR_ELEVATION_REQUIRED(740)，进程进不了 main 就退出（闪退）。
//!
//! 正确做法：exe 保持 asInvoker（可被 CreateProcess 正常启动），在需要提权的入口
//! 主动检测自身完整性级别；不是 High 就用 ShellExecuteW("runas") 重启自己弹 UAC。
//! 提权后的主进程再用 CreateProcess 拉子进程，子进程默认继承 High token，因此
//! 子进程无需各自提权、也无需带 manifest。

use std::ffi::{c_void, OsString};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TOKEN_INFORMATION_CLASS, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// 重启提权时设置的标记环境变量：让新进程知道「已经尝试过提权」，
/// 避免 UAC 被拒时 ShellExecute 反复重启自己形成死循环。
const ELEVATED_ENV: &str = "ASTRABAR_ELEVATED";

/// TokenElevation 信息类的数值（该版本 windows-rs 把 TOKEN_INFORMATION_CLASS
/// 导出为 transparent i32 包装且未导出 TokenElevation 变体，直接用 Win32 常量 20）。
const TOKEN_ELEVATION_CLASS: i32 = 20;

/// 当前进程是否已在提升（High 完整性级别）状态。
/// 查询失败一律按「未提权」处理：宁可多弹一次 UAC，也不带 Medium 权限进主流程。
pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        // TOKEN_ELEVATION 的 TokenIsElevated 字段是 i32，读 4 字节即可。
        let mut elevated: i32 = 0;
        let mut returned = 0u32;
        let ok = GetTokenInformation(
            token,
            TOKEN_INFORMATION_CLASS(TOKEN_ELEVATION_CLASS),
            Some(&mut elevated as *mut i32 as *mut c_void),
            size_of::<i32>() as u32,
            &mut returned,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevated != 0
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Elevated {
    /// 本来就是 High，继续正常启动。
    Already,
    /// 已拉起提权实例，当前 Medium 进程应立即退出。
    Relaunched,
    /// UAC 被拒或环境不支持提权，放弃启动。
    Declined,
}

/// 确保主程序以 High 权限运行。仅在主程序（及需要提权的 guard）入口调用。
///
/// 子进程不要调用：它们由 High 主进程用 CreateProcess 拉起，自动继承 High token。
pub fn ensure_elevated() -> Result<Elevated, String> {
    if is_elevated() {
        return Ok(Elevated::Already);
    }
    // 已带标记说明上次已尝试提权但仍未成功（用户拒绝 UAC / 系统策略禁止），
    // 不再重试，否则 ShellExecute 会反复弹窗。
    if std::env::var_os(ELEVATED_ENV).is_some() {
        return Ok(Elevated::Declined);
    }

    let exe = std::env::current_exe().map_err(|e| format!("取当前 exe 路径失败: {e}"))?;
    let params = relaunch_command_line();

    let file = wide(&exe.to_string_lossy());
    let verb = wide("runas");
    let arg = wide(&params);
    // 先标记，再拉起：新进程继承这个环境变量即可知道自己已被提权过一次。
    std::env::set_var(ELEVATED_ENV, "1");
    // 照抄项目里既有的 ShellExecuteW 调用写法（返回值类型在 windows-rs 各版本间
    // 可能是 Result<HINSTANCE> 也可能是裸 HINSTANCE，用 let _ 对两者都成立）。
    // 用户拒绝 UAC 时不会生成新进程，当前 Medium 进程随后退出，表现为「没启动」，
    // 这与 Win32 上无法从 CreateProcess 捕获 runas 拒绝是一致的；下次双击再来即可。
    let _ = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(arg.as_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
    Ok(Elevated::Relaunched)
}

/// 重新拼装命令行参数（不含 exe 本身）。args_os 逐项 quote，保留含空格参数的语义。
fn relaunch_command_line() -> String {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut out = String::new();
    for arg in args {
        let text = arg.to_string_lossy();
        if text.is_empty() || text.contains(char::is_whitespace) {
            out.push('"');
            out.push_str(&text.replace('"', "\\\""));
            out.push('"');
        } else {
            out.push_str(&text);
        }
        out.push(' ');
    }
    out.trim_end().to_string()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

//! 崩溃诊断：程序是 windows 子系统，panic 信息默认无处可见。
//! 这里把 panic（含调用栈）和关键路径流水写到 exe 同目录的两个日志文件，
//! 真机复现后直接取走即可定位，不需要挂调试器。
//!
//!   crash.log  panic 的 payload / 位置 / 完整 backtrace
//!   trace.log  Win 键钩子、菜单 toggle/show/动作的轻量流水
//!
//! 写日志用 append + 全局锁，保证多线程不交错；失败一律静默，绝不在诊断路径上再 panic。

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static LOG_LOCK: Mutex<()> = Mutex::new(());

/// trace 流水默认关闭。低级输入钩子回调在输入热路径上，
/// 无条件同步写盘（锁 + open + write + flush）会造成可感知延迟；
/// 只有 ASTRABAR_DIAG=1 才写 trace.log。crash.log 不受影响——panic 写一次，不在热路径。
static TRACE_ENABLED: OnceLock<bool> = OnceLock::new();

/// 诊断流水是否开启。供钩子回调在构造 format! 参数前先判断，连字符串分配一起省掉。
pub fn enabled() -> bool {
    *TRACE_ENABLED.get_or_init(|| std::env::var_os("ASTRABAR_DIAG").is_some())
}

fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{secs}")
}

fn append(name: &str, text: &str) {
    let _guard = LOG_LOCK.lock();
    let path = exe_dir().join(name);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(text.as_bytes());
        let _ = file.flush();
    }
}

/// main() 第一行调用：安装 panic hook，并在 trace 里记一条启动分隔。
pub fn init() {
    std::panic::set_hook(Box::new(|info| {
        let payload = info.payload().downcast_ref::<&str>().copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(|s| s.as_str()))
            .unwrap_or("(non-string payload)");
        let location = info.location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "(no location)".to_string());
        let backtrace = std::backtrace::Backtrace::force_capture();
        let block = format!(
            "\n===== PANIC {} =====\npayload: {}\nlocation: {}\n--- backtrace ---\n{}\n",
            stamp(), payload, location, backtrace
        );
        append("crash.log", &block);
    }));
    log("diag", "=== process start ===");
}

/// 关键路径流水。tag 用来区分来源（winkey / menu / start / proc）。
/// 默认关闭（见 TRACE_ENABLED）；关闭时只是一次 OnceLock 读取，零 IO、零分配。
pub fn log(tag: &str, msg: impl AsRef<str>) {
    if !enabled() {
        return;
    }
    append("trace.log", &format!("[{}] {}: {}\n", stamp(), tag, msg.as_ref()));
}

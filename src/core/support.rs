//! 底层模块共用的轻量工具：资源路径与诊断日志（UI 无关）。

use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, WAIT_EVENT};
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateMutexW, GetCurrentThreadId, ReleaseMutex, WaitForSingleObject,
};

/// 可执行文件所在目录。取不到时退回工作目录（兜底，不 panic）。
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 配置/密钥的读写落点：exe 同目录/data/<name>。
/// 打包后 data/ 与 exe 并列，自启（工作目录 System32）也能稳定读写。
pub fn data_path(name: &str) -> PathBuf {
    exe_dir().join("data").join(name)
}

/// 源码根 `data/` 下的文件（开发期回退用；不存在返回 None）。
///
/// 宏在编译主 crate 时展开，值恒为仓库根，与调用方在目录树里第几层无关。
/// 因此 `src/apps/` 下的子进程 crate 直接调这里，不用自己数 `.parent()`。
pub fn source_data_path(name: &str) -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join(name);
    path.exists().then_some(path)
}

/// 命名互斥体守卫：进程存活期间持有，退出自动释放。
/// 用于邮箱/设置等子进程防止多开；拿不到时调用方直接退出即可。
pub struct SingleInstanceGuard(HANDLE);

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
        }
    }
}

/// 尝试获取单实例锁。最多等 1.2 秒，兼容两个窗口几乎同时被点开的竞态。
pub fn acquire_single_instance(name: &str) -> Option<SingleInstanceGuard> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }.ok()?;
    for _ in 0..12 {
        if unsafe { WaitForSingleObject(handle, 0) } == WAIT_EVENT(0) {
            return Some(SingleInstanceGuard(handle));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// 零等待探测单实例锁是否已被别的进程持有。
/// 第二个实例用它在 1.2 秒等待之前就转去激活已有窗口，避免点一次横幅卡一下。
pub fn is_single_instance_held(name: &str) -> bool {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let Ok(handle) = (unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }) else {
        return false;
    };
    let held = unsafe { WaitForSingleObject(handle, 0) } != WAIT_EVENT(0);
    if !held {
        // 这次探测 ourselves 抢到了锁，立刻还回去，后续 acquire 才能拿到。
        unsafe {
            let _ = ReleaseMutex(handle);
        }
    }
    held
}

/// 按窗口类名找到已存在的窗口并激活到前台。
/// 前台锁会挡住 SetForegroundWindow：先挂输入队列，仍失败再 SwitchToThisWindow。
pub fn activate_window_by_class(class_name: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, FindWindowW, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetForegroundWindow, ShowWindow, SwitchToThisWindow, SW_RESTORE,
    };
    let wide: Vec<u16> = class_name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(hwnd) = FindWindowW(PCWSTR(wide.as_ptr()), None) else {
            return false;
        };
        if hwnd.0.is_null() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let fg = GetForegroundWindow();
        let our_tid = GetCurrentThreadId();
        let mut fg_pid = 0u32;
        let fg_tid = GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        let attached =
            fg_tid != 0 && fg_tid != our_tid && AttachThreadInput(our_tid, fg_tid, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(our_tid, fg_tid, false);
        }
        if GetForegroundWindow() != hwnd {
            SwitchToThisWindow(hwnd, false);
        }
        true
    }
}

/// 把弹层窗口标成「工具窗口」：不出现在任务栏，也不出现在 Alt+Tab 列表。
///
/// 两个样式位都要管：
/// - 加上 `WS_EX_TOOLWINDOW`；
/// - **清掉 `WS_EX_APPWINDOW`** —— tao 建无父窗口的顶层窗时会无条件加上它
///   （`Parent::None` 分支直接置 `ON_TASKBAR`），`with_skip_taskbar(true)` 只调
///   `ITaskbarList::DeleteTab` 不碰样式位；留着它任务栏行为会覆盖工具窗口标志，
///   自己枚举窗口的地方（Dock 运行区）也会把它当成正常程序。
///
/// 任务栏按钮是窗口第一次显示时登记进去的，之后再改样式不会回收，
/// 所以调用方必须用 `with_visible(false)` 建窗，先调本函数再 `show_and_focus`。
pub fn mark_tool_window(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };
    let hwnd = HWND(hwnd as *mut std::ffi::c_void);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let want = (ex | WS_EX_TOOLWINDOW.0 as isize) & !(WS_EX_APPWINDOW.0 as isize);
        if want != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
            // 样式位改了要 SWP_FRAMECHANGED 才会让系统按新非客户区/新任务栏归属处理。
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

/// 显示窗口并抢前台。弹层靠 `WM_ACTIVATE` 判断失焦，抢不到焦点就永远不会自动关。
///
/// 子进程刚被拉起时前台锁会挡住 `SetForegroundWindow`，所以先临时挂到前台线程的
/// 输入队列上，失败再退 `SwitchToThisWindow`（和按类名激活同一套兜底）。
pub fn show_and_focus(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
        ShowWindow, SwitchToThisWindow, SW_SHOW,
    };
    let hwnd = HWND(hwnd as *mut std::ffi::c_void);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let fg = GetForegroundWindow();
        let our_tid = GetCurrentThreadId();
        let mut fg_pid = 0u32;
        let fg_tid = GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        let attached =
            fg_tid != 0 && fg_tid != our_tid && AttachThreadInput(our_tid, fg_tid, true).as_bool();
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

/// 弹层窗口失焦自动关闭：给窗口挂 `WM_ACTIVATE` 子类化回调，收到「失活」后
/// 延迟复核一次，确认前台确实不是自己才发 `WM_CLOSE`（等价点右上角 ×）。
///
/// 为什么不当场关：建窗阶段、WebView2 首次抢焦点、输入法候选窗都会瞬时失活，
/// 当场关会让面板「一出来就没了」；错开约 150ms 再看 `GetForegroundWindow`，
/// 既能滤掉这类抖动，又不会让用户点了别处还留着面板。
///
/// **必须在窗口自己的线程调用**：comctl32 的 `SetWindowSubclass` 跨线程会返回
/// FALSE（实测），所以由 Dioxus 的 `use_hook` 在 UI 线程里挂。
pub fn install_close_on_blur(hwnd: isize) {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId, IsWindow, PostMessageW, WA_INACTIVE,
        WM_ACTIVATE, WM_CLOSE, WM_NCDESTROY,
    };

    /// 失活复核延迟：足够长以滤掉焦点抖动，又短到用户察觉不了。
    const RECHECK_DELAY: Duration = Duration::from_millis(150);

    /// `seen_active` 挡住「从没被激活过」的失活（建窗阶段会有一次）；
    /// `gen` 是取消令牌：每次激活/失活都自增，旧的一次性复核到点发现令牌变了就放弃。
    struct BlurState {
        seen_active: AtomicBool,
        gen: AtomicU64,
    }

    unsafe extern "system" fn on_activate(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        data: usize,
    ) -> LRESULT {
        let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        if data != 0 && msg == WM_ACTIVATE {
            // 状态由 Arc 持有：复核线程要跨过本回调存活，销毁时由下面统一释放。
            let state = unsafe { &*(data as *const BlurState) };
            if wparam.0 as u32 & 0xFFFF == WA_INACTIVE {
                if state.seen_active.load(Ordering::SeqCst) {
                    let token = state.gen.fetch_add(1, Ordering::SeqCst) + 1;
                    unsafe { Arc::increment_strong_count(data as *const BlurState) };
                    let owned = unsafe { Arc::from_raw(data as *const BlurState) };
                    // HWND 内部是裸指针，不实现 Send，跨线程只传句柄数值。
                    let hwnd_raw = hwnd.0 as isize;
                    std::thread::spawn(move || {
                        std::thread::sleep(RECHECK_DELAY);
                        // 这期间又激活过：说明只是一次抖动，取消关闭。
                        if owned.gen.load(Ordering::SeqCst) != token {
                            return;
                        }
                        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
                        unsafe {
                            if !IsWindow(Some(hwnd)).as_bool() {
                                return;
                            }
                            let fg = GetForegroundWindow();
                            if fg == hwnd {
                                return;
                            }
                            // 前台换成本进程的其它窗口（如另开的弹窗）时不算失焦。
                            let mut pid = 0u32;
                            GetWindowThreadProcessId(fg, Some(&mut pid));
                            if pid == std::process::id() {
                                return;
                            }
                            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    });
                }
            } else {
                // 真激活：记一笔，并让挂起的复核作废。
                state.seen_active.store(true, Ordering::SeqCst);
                state.gen.fetch_add(1, Ordering::SeqCst);
            }
        }
        if msg == WM_NCDESTROY && data != 0 {
            // 窗口销毁：回收状态（此后本窗口不会再来消息）。
            unsafe { drop(Arc::from_raw(data as *const BlurState)) };
        }
        result
    }

    // 建窗/显示发生在挂失焦之前，那次 WM_ACTIVATE 收不到；直接用当前前台判断
    // 「已经激活过」，否则第一次点别处会被当成抖动而放过，面板就一直开着。
    let already_focused = unsafe { GetForegroundWindow() == HWND(hwnd as *mut std::ffi::c_void) };
    let state = Arc::new(BlurState {
        seen_active: AtomicBool::new(already_focused),
        gen: AtomicU64::new(0),
    });
    let raw = Arc::into_raw(state);
    let hwnd = HWND(hwnd as *mut std::ffi::c_void);
    if !unsafe { SetWindowSubclass(hwnd, Some(on_activate), 1, raw as usize) }.as_bool() {
        unsafe { drop(Arc::from_raw(raw)) };
    }
}

/// 主程序退出守护：IPC 端口存在才启用；端口消失即回调（通常是 exit）。
/// 独立启动子进程时端口不存在，不会误杀自己。
pub fn spawn_ipc_parent_guard(
    addr: &str,
    port: u16,
    on_parent_exit: impl FnOnce() + Send + 'static,
) {
    if TcpStream::connect((addr, port)).is_err() {
        return;
    }
    let addr = addr.to_string();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        if TcpStream::connect((addr.as_str(), port)).is_err() {
            on_parent_exit();
            break;
        }
    });
}

/// 调试日志绝对路径：基于当前 exe 所在目录。
///
/// self-elevation 后 ShellExecuteW("runas") 拉起的新进程工作目录会变成 System32，
/// 相对路径 `target/core-debug.txt` 写不到项目目录，调试日志全部丢失。改用 exe
/// 同目录（部署时为星坞目录、开发时为 target/release）确保稳定落盘。
pub fn debug_log_path(name: &str) -> std::path::PathBuf {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("target"));
    base.join(name)
}

/// 调试开关：环境变量 `ASTRABAR_DEBUG` 或 exe 同目录 `debug.on` 标记文件。
///
/// 标记文件是为了绕开 self-elevation：用户双击 exe 时无法注入环境变量，提权后
/// 工作目录又会变成 System32。放一个 debug.on 在 exe 目录即可稳定开启日志。
pub fn debug_enabled() -> bool {
    if std::env::var_os("ASTRABAR_DEBUG").is_some() {
        return true;
    }
    debug_log_path("debug.on").exists()
}

/// 调试文本钩子：调试开启时追加到 exe 同目录 core-debug.txt。
pub fn debug(line: &str) {
    if !debug_enabled() {
        return;
    }
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(debug_log_path("core-debug.txt"))
    {
        let _ = writeln!(file, "[{}] {}", now_stamp(), line);
    }
}

/// 配置写盘：先写同目录临时文件，再 rename 覆盖。
/// 避免进程在 `fs::write` 中途退出留下半截 JSON（下次启动整份配置丢失）。
/// Windows 上 `std::fs::rename` 用 MoveFileExW(MOVEFILE_REPLACE_EXISTING)，
/// 目标已存在时原子替换；临时文件名带 PID，多个进程同时写也不会互相踩。
pub fn atomic_write(path: impl AsRef<Path>, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config.json");
    let tmp = path.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)?;
    file.write_all(content)?;
    file.flush()?;
    drop(file);
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// 文本版 atomic_write，调用方不必自己转字节。
pub fn atomic_write_text(path: impl AsRef<Path>, text: &str) -> std::io::Result<()> {
    atomic_write(path, text.as_bytes())
}

fn now_stamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{secs}")
}

// ---------------------------------------------------------------------------
// 性能采样。默认完全关闭：ASTRABAR_PERF=1 才写 data/perf.jsonl。
// 开关用 OnceLock 缓存，关闭时 scope() 不读时钟、sample() 不碰文件，热路径近乎零开销。
// 记录格式 TSV 每行三列：相对进程起点的微秒 \t tag \t 本段耗时微秒。
// ---------------------------------------------------------------------------
pub mod perf {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    static ENABLED: OnceLock<bool> = OnceLock::new();
    static START: OnceLock<Instant> = OnceLock::new();
    static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);

    pub fn enabled() -> bool {
        *ENABLED.get_or_init(|| std::env::var_os("ASTRABAR_PERF").is_some())
    }

    pub fn log_path() -> std::path::PathBuf {
        super::data_path("perf.jsonl")
    }

    /// 记一条样本。未开启时立即返回。
    pub fn sample(tag: &'static str, micros: u128) {
        if !enabled() {
            return;
        }
        let Ok(mut guard) = FILE.lock() else {
            return;
        };
        if guard.is_none() {
            let path = log_path();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            *guard = OpenOptions::new().create(true).append(true).open(path).ok();
        }
        if let Some(file) = guard.as_mut() {
            let ts = START.get_or_init(Instant::now).elapsed().as_micros();
            let _ = writeln!(file, "{ts}\t{tag}\t{micros}");
        }
    }

    /// RAII 计时器：构造时取起点，析构时写一条样本。关闭时不读时钟。
    pub struct Scope {
        tag: &'static str,
        start: Option<Instant>,
    }

    impl Scope {
        pub fn new(tag: &'static str) -> Self {
            Self { tag, start: enabled().then(Instant::now) }
        }
    }

    impl Drop for Scope {
        fn drop(&mut self) {
            if let Some(start) = self.start.take() {
                sample(self.tag, start.elapsed().as_micros());
            }
        }
    }

    // 高频路径（逐字测量 / 逐图标绘制）不能在每次调用都写文件。
    // 用 UI 线程本地的 (次数, 累计微秒) 聚合，退出时由 dump_counters() 一次性落盘。
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    thread_local! {
        static COUNTERS: RefCell<BTreeMap<&'static str, (u64, u128)>> =
            const { RefCell::new(BTreeMap::new()) };
    }

    /// 高频路径起点：开启时返回 Instant::now()，关闭时返回 None（零时钟读取）。
    pub fn start_instant() -> Option<Instant> {
        enabled().then(Instant::now)
    }

    /// 累计一次高频调用耗时。关闭时立即返回，不读时钟、不进 RefCell。
    pub fn bump(tag: &'static str, micros: u128) {
        if !enabled() {
            return;
        }
        COUNTERS.with(|c| {
            if let Ok(mut map) = c.try_borrow_mut() {
                let entry = map.entry(tag).or_insert((0, 0));
                entry.0 += 1;
                entry.1 += micros;
            }
        });
    }

    /// 把所有聚合计数器写成 TSV（tag 用 `count:` 前缀区分），并清空。
    pub fn dump_counters() {
        if !enabled() {
            return;
        }
        let rows = COUNTERS.with(|c| {
            let mut map = c.borrow_mut();
            let rows: Vec<(String, u64, u128)> = map
                .iter()
                .map(|(tag, (n, total))| (format!("count:{tag}"), *n, *total))
                .collect();
            map.clear();
            rows
        });
        let Ok(mut guard) = FILE.lock() else { return };
        if guard.is_none() {
            let path = log_path();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            *guard = OpenOptions::new().create(true).append(true).open(path).ok();
        }
        if let Some(file) = guard.as_mut() {
            let ts = START.get_or_init(Instant::now).elapsed().as_micros();
            for (tag, n, total) in rows {
                let _ = writeln!(file, "{ts}\t{tag}\t{n}\t{total}");
            }
        }
    }
}

/// 在任意函数开头写一行 `astrabar::perf_scope!("tag");` 即可插桩。
/// Guard 活到作用域结束，覆盖所有 return 分支；关闭时零时钟读取。
#[macro_export]
macro_rules! perf_scope {
    ($tag:expr) => {
        let _perf_guard = $crate::core::support::perf::Scope::new($tag);
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_existing_file_without_tmp_leftover() {
        let dir = std::env::temp_dir().join(format!("astrabar-atomic-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("sample.json");
        atomic_write_text(&path, "{\"a\":1}").unwrap();
        atomic_write_text(&path, "{\"a\":2}").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":2}");
        assert!(!dir.join(format!("sample.json.{}.tmp", std::process::id())).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn single_instance_guard_blocks_second_acquire() {
        let name = r"Local\AstraBar.SingleInstanceTest";
        let first = acquire_single_instance(name).expect("首次应拿到互斥锁");
        // 互斥体是线程所有权：同线程重入会成功，必须用另一线程模拟第二个进程。
        let second = std::thread::spawn(|| acquire_single_instance(name).is_some())
            .join()
            .unwrap();
        assert!(!second, "持有期间二次获取应失败");
        drop(first);
        assert!(acquire_single_instance(name).is_some(), "释放后应能重新获取");
    }
}

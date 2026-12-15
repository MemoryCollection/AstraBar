//! @file       tray.rs
//! @role       托盘托管：伪造 Shell_TrayWnd 接收 NIM_ADD、防递归转发真 Explorer
//! @functions
//!   - TrayHost                         托管句柄（RAII，退出恢复系统托盘）
//!   - TrayHost::start(table, placements) 启动托管（第三方宿主命中则拒绝）
//!   - move_host_to(rect)               把假托盘宿主挪到 Dock 图标矩形（flyout 需要）
//!   - is_window_alive(hwnd)            幽灵图标清理用
//!   - spawn_guard(hwnd)                守护线程：每 100ms 把假窗口抬到 topmost
//!   - host_proc                        假窗口过程：WM_COPYDATA 解析 + 转发 + 回答矩形
//!   - handle_copydata                  托盘通知入表（含闪烁灭帧识别）
//!   - forward_to_explorer              原样转发给真 Explorer（CAS 重入锁）
//!   - third_party_host_present         进程快照扫已知第三方宿主
//!   - restore_system_tray              退出时销毁假窗口 + 广播 TaskbarCreated
//! @depends    windows-rs, tray_msg, tray_icon
//! @state      默认开启托盘托管（--no-tray-host 可退出），与任务栏隐藏并存；图标按 40×scale 栅格化

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW,
    GetPropW, HWND_TOPMOST, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SendMessageTimeoutW, SendNotifyMessageW, SetPropW, SetWindowPos, CS_HREDRAW, CS_VREDRAW,
    HWND_BROADCAST, HMENU, MSGFLT_ALLOW, SMTO_ABORTIFHUNG, SWP_NOMOVE, SWP_NOACTIVATE,
    SWP_NOSIZE, WM_COPYDATA, WM_DESTROY, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WM_USER,
};

use super::flyout::{answer_icon_rect, Placement, PlacementTable};
use super::tray_icon::{rasterize_icon, IconTable};
use super::tray_msg::{is_registered_msg, parse_copydata, Copydata, NIM_DELETE, NIM_SETVERSION};

const TRAY_CLASS: PCWSTR = w!("Shell_TrayWnd");
const NOTIFY_CLASS: PCWSTR = w!("TrayNotifyWnd");
const TASKBAND_PROP: PCWSTR = w!("TaskbandHWND");

/// 转发重入锁：转发期间收到回发消息时直接丢弃，防无限递归。
static FORWARDING: AtomicBool = AtomicBool::new(false);

/// 托管句柄。Drop 时广播 TaskbarCreated 让应用把图标重新注册回真 Explorer。
pub struct TrayHost {
    hwnd: HWND,
    guard: Option<JoinHandle<()>>,
    taskbar_created: u32,
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        restore_system_tray(self.hwnd, self.taskbar_created);
        if let Some(g) = self.guard.take() {
            // 守护线程在 PostQuitMessage 后自行退出；不 join 避免主线程卡死
            drop(g);
        }
    }
}

impl TrayHost {
    /// 启动托盘托管。返回 Err 表示命中第三方宿主或不具备条件，主程序应继续用只读方案。
    pub fn start(table: Arc<IconTable>, placements: Arc<PlacementTable>) -> Result<Self, String> {
        // 托盘宿主切换会改变真 Explorer 的 TRAYDATA 布局，旧权威值缓存必须作废。
        super::tray_registry::invalidate();
        if third_party_host_present() {
            return Err("检测到第三方托盘宿主，放弃接管（只读回退）".into());
        }
        // 任务栏隐藏与托盘托管并存，FindWindowW 可能命中我们的假窗口，
        // 直接复用 taskbar 的「按 Explorer 属主枚举」逻辑拿真任务栏。
        let real = crate::core::system::taskbar::find_explorer_taskbar().ok_or("找不到真 Shell_TrayWnd")?;

        let hinstance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }
            .map_err(|e| e.to_string())?;
        register_classes(hinstance.into())?;

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                TRAY_CLASS,
                w!("LuminaBarTrayHost"),
                WS_POPUP,
                0,
                0,
                1920,
                23, // 全屏宽 × 23px，别用 1×1（Orbit 踩过坑）
                None,
                Some(HMENU::default()),
                Some(hinstance.into()),
                None,
            )
        }
        .map_err(|e| e.to_string())?;

        // 自我提权后本进程是 High，而这个假 Shell_TrayWnd 也是 High。托盘图标注册是
        // 各程序通过 Shell_NotifyIcon 间接向它发 WM_COPYDATA（SHELLTRAYDATA），另有
        // TWM_GETTASKSWITCH(WM_USER+236) 等内部查询。UIPI 禁止 Medium→High 发这些消息
        // （都不在白名单），不放行则所有托盘图标都注册不进来，Dock 一片空白。
        // ChangeWindowMessageFilterEx 只对本进程创建的窗口生效，正是为此设计。
        let allow_copy = unsafe {
            ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None).is_ok()
        };
        let allow_switch = unsafe {
            ChangeWindowMessageFilterEx(hwnd, WM_USER + 236, MSGFLT_ALLOW, None).is_ok()
        };
        crate::core::support::debug(&format!(
            "tray host UIPI filter: WM_COPYDATA={} TWM_GETTASKSWITCH={}",
            allow_copy, allow_switch
        ));

        TRAY_STATE.with(|c| *c.borrow_mut() = Some(table));
        TRAY_PLACEMENTS.with(|c| *c.borrow_mut() = Some(placements));
        TRAY_REAL.set(real.0 as usize);
        TRAY_HOST.set(hwnd.0 as usize);

        // 复制真任务栏的 TaskbandHWND 属性，否则 ITaskbarList::HrInit() 会 E_NOTIMPL
        let taskband = unsafe { GetPropW(real, TASKBAND_PROP) };
        if !taskband.0.is_null() {
            let _ = unsafe { SetPropW(hwnd, TASKBAND_PROP, Some(taskband)) };
        }

        let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        if taskbar_created != 0 {
            unsafe {
                let _ = SendNotifyMessageW(HWND_BROADCAST, taskbar_created, WPARAM(0), LPARAM(0));
            }
        }

        let guard = spawn_guard(hwnd);
        Ok(Self { hwnd, guard: Some(guard), taskbar_created })
    }
}

thread_local! {
    static TRAY_STATE: std::cell::RefCell<Option<Arc<IconTable>>> = const { std::cell::RefCell::new(None) };
    static TRAY_PLACEMENTS: std::cell::RefCell<Option<Arc<PlacementTable>>> = const { std::cell::RefCell::new(None) };
    static TRAY_REAL: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TRAY_HOST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// 把假托盘宿主（含 TrayNotifyWnd 子窗）挪到 Dock 上的图标矩形。
/// 只回答 Shell_NotifyIconGetRect 不够，宿主本身必须在那个位置，系统 flyout 才认。
pub fn move_host_to(rect: Placement) {
    let raw = TRAY_HOST.with(|c| c.get());
    if raw == 0 {
        return;
    }
    unsafe {
        let host = HWND(raw as *mut core::ffi::c_void);
        let w = (rect.right - rect.left).max(1);
        let h = (rect.bottom - rect.top).max(1);
        let _ = SetWindowPos(
            host, None, rect.left, rect.top, w, h,
            windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
        );
        if let Ok(child) = FindWindowExW(Some(host), None, NOTIFY_CLASS, None) {
            let _ = SetWindowPos(
                child, None, 0, 0, w, h,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE,
            );
        }
    }
}

fn register_classes(hinstance: HINSTANCE) -> Result<(), String> {
    for class in [TRAY_CLASS, NOTIFY_CLASS] {
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(host_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: Default::default(),
            hCursor: Default::default(),
            hbrBackground: Default::default(),
            lpszMenuName: Default::default(),
            lpszClassName: class,
        };
        let _ = unsafe { RegisterClassW(&wc) };
    }
    Ok(())
}

/// 守护线程：每 100ms 把自己抬到 topmost，保证 FindWindow 命中假窗口。
fn spawn_guard(hwnd: HWND) -> JoinHandle<()> {
    // HWND 含裸指针不实现 Send，跨线程只传 usize。
    let raw = hwnd.0 as usize;
    thread::spawn(move || loop {
        if !unsafe { is_window_alive(raw) } {
            break;
        }
        unsafe {
            let _ = SetWindowPos(
                HWND(raw as *mut core::ffi::c_void), Some(HWND_TOPMOST),
                0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        thread::sleep(std::time::Duration::from_millis(100));
    })
}

pub unsafe fn is_window_alive(hwnd: usize) -> bool {
    if hwnd == 0 { return false; }
    unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(HWND(hwnd as *mut core::ffi::c_void))).as_bool() }
}

unsafe extern "system" fn host_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COPYDATA {
        return handle_copydata(hwnd, lparam);
    }
    // TWM_GETTASKSWITCH (WM_USER+236) 等内部消息回真任务栏句柄
    if msg == WM_USER + 236 {
        let real = TRAY_REAL.with(|c| c.get());
        return LRESULT(real as isize);
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn handle_copydata(_hwnd: HWND, lparam: LPARAM) -> LRESULT {
    let cds = &*(lparam.0 as *const COPYDATASTRUCT);
    if cds.lpData.is_null() || cds.cbData == 0 {
        return LRESULT(0);
    }
    let payload = std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
    let parsed = parse_copydata(cds.dwData, payload);

    // 注册消息（>=0xC000）绝不转发，防 TaskbarCreated 广播递归
    if !is_registered_msg(cds.dwData as u32) && !FORWARDING.load(Ordering::Acquire) {
        forward_to_explorer(cds);
    }

    // dwData=3：应用查询托盘图标屏幕矩形，返回 Dock 上真实位置。
    if let Copydata::IconRect { dm, hwnd, uid, .. } = &parsed {
        let answer = TRAY_PLACEMENTS.with(|cell| {
            cell.borrow()
                .as_ref()
                .and_then(|table| answer_icon_rect(table, *hwnd, *uid, *dm))
        });
        if let Some(answer) = answer {
            return LRESULT(answer);
        }
    }

    if let Copydata::Notify(n) = parsed {
        TRAY_STATE.with(|cell| {
            if let Some(table) = cell.borrow().as_ref() {
                // 灭帧 hIcon=0 时不抓图，交给 table 沿用旧像素
                // 与 Dock 运行中图标统一目标像素尺寸（40 × scale），两种托盘模式大小一致。
                let icon_size = crate::core::config::tray_icon_size();
                let px = if n.icon != 0 && n.message != NIM_DELETE && n.message != NIM_SETVERSION {
                    rasterize_icon(n.icon as isize, icon_size).ok()
                } else { None };
                let blink = super::tray_icon::blink_frame(&n, px.as_ref());
                crate::core::support::debug(&format!(
                    "tray notify msg={} flags=0x{:x} hwnd={} uid={} cbmsg=0x{:x} ver={} icon={} px={} blank={} tip={:?}",
                    n.message, n.flags, n.hwnd, n.uid, n.callback_msg, n.version, n.icon,
                    px.as_ref().map_or(0, |p| p.rgba.len()),
                    blink.unwrap_or(false), n.tip
                ));
                table.apply(&n, px);
            }
        });
    }
    LRESULT(1)
}

unsafe fn forward_to_explorer(cds: &COPYDATASTRUCT) {
    if FORWARDING.compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed).is_err() {
        return;
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) { FORWARDING.store(false, Ordering::Release); }
    }
    let _reset = Reset;
    let raw = TRAY_REAL.with(|c| c.get());
    if raw == 0 { return; }
    let real = HWND(raw as *mut core::ffi::c_void);
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(
            real, WM_COPYDATA, WPARAM(cds.dwData), LPARAM(cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG, 1000, Some(&mut result),
        );
    }
}

/// 退出恢复：销毁假窗口（让真任务栏重新成为 Shell_TrayWnd），再广播让应用重注册。
fn restore_system_tray(hwnd: HWND, taskbar_created: u32) {
    unsafe {
        let _ = DestroyWindow(hwnd);
        if taskbar_created != 0 {
            let _ = SendNotifyMessageW(HWND_BROADCAST, taskbar_created, WPARAM(0), LPARAM(0));
        }
    }
}

/// 扫进程快照，命中已知第三方托盘宿主就返回 true（不争抢，退回 UIA 只读）。
fn third_party_host_present() -> bool {
    const KNOWN: [&str; 3] = ["retrobar.exe", "explorerpatcher.exe", "startisback.exe"];
    unsafe {
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) => h,
            Err(_) => return false,
        };
        let _snap_guard = HandleGuard(snap);
        let mut e = PROCESSENTRY32W::default();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e).is_err() { return false; }
        loop {
            let name = String::from_utf16_lossy(&e.szExeFile)
                .trim_end_matches('\0').to_lowercase();
            if KNOWN.iter().any(|k| name == *k) { return true; }
            if Process32NextW(snap, &mut e).is_err() { break; }
        }
        false
    }
}

struct HandleGuard(windows::Win32::Foundation::HANDLE);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        unsafe { let _ = windows::Win32::Foundation::CloseHandle(self.0); }
    }
}

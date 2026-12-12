use super::*;

/// 运行中的任务栏程序。
#[derive(Clone, Debug)]
pub struct RunningApp {
    pub hwnd: usize,
    /// 所属进程 PID：Dock 用它把同 PID 的托盘图标与任务栏图标去重。
    pub pid: u32,
    pub title: String,
    pub exe: String,
    pub pixels: IconPixels,
}

/// 轻量枚举任务栏窗口（hwnd / pid / 标题），**不取图标**。
/// Dock 每秒用它判断「运行程序集合有没有变」，变了才重建图标；取图标的开销远大于枚举。
pub fn taskbar_windows() -> Vec<(usize, u32, String)> {
    let mut out: Vec<(usize, u32, String)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(sig_cb), LPARAM(&mut out as *mut Vec<(usize, u32, String)> as isize));
    }
    // 按 hwnd 排序：Dock 顺序稳定，不会因为 Z 序变化而每次刷新都跳。
    out.sort_unstable_by_key(|w| w.0);
    out
}

pub unsafe extern "system" fn sig_cb(
    hwnd: windows::Win32::Foundation::HWND,
    lparam: LPARAM,
) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<(usize, u32, String)>);
    if !is_taskbar_app(hwnd) {
        return BOOL(1);
    }
    // 先判属主再取标题。`GetWindowTextW` 对同进程/同线程窗口会直接调进
    // 我们自己的窗口过程（WM_GETTEXT），而此刻正处在 `with_state` 借用内（Dock 刷新），
    // 早一步按 pid 排掉自己，就少一次「借用中重入」的机会。
    let pid = pid_from_hwnd(hwnd.0 as usize);
    if pid != 0 && pid == unsafe { GetCurrentProcessId() } {
        return BOOL(1);
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return BOOL(1);
    }
    let mut title = vec![0u16; (len as usize) + 1];
    let got = GetWindowTextW(hwnd, &mut title) as usize;
    if got == 0 {
        return BOOL(1);
    }
    title.truncate(got);
    out.push((hwnd.0 as usize, pid, String::from_utf16_lossy(&title)));
    BOOL(1)
}

/// 枚举当前有任务栏按钮的程序并抓真实图标。
pub fn collect_running(size: u32) -> Vec<RunningApp> {
    let mut apps: Vec<RunningApp> = Vec::new();
    for (hwnd, pid, title) in taskbar_windows() {
        let exe = exe_from_hwnd(hwnd);
        let pixels = icon_from_hwnd(hwnd, size)
            .or_else(|_| if exe.is_empty() { Err("no exe".into()) } else { icon_from_exe(&exe, size) })
            .unwrap_or_default();
        if pixels.is_empty() {
            continue;
        }
        apps.push(RunningApp { hwnd, pid, title, exe, pixels });
    }
    apps
}

/// 过滤成「有任务栏按钮的普通程序窗口」。
pub unsafe fn is_taskbar_app(hwnd: windows::Win32::Foundation::HWND) -> bool {
    if !IsWindowVisible(hwnd).as_bool() {
        return false;
    }
    // 先排掉 DWM 幽灵化的窗口——挂起的 UWP（照片/设置）与其它虚拟桌面上的窗口
    // `IsWindowVisible` 依然是 TRUE，只有 DWM 把它们隐掉，任务栏也不会给它们按钮。
    if is_cloaked(hwnd) {
        return false;
    }
    if !GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null() {
        return false;
    }
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if ex & (WS_EX_TOOLWINDOW.0 as u32) != 0 {
        return false;
    }
    let mut class = [0u16; 64];
    let n = GetClassNameW(hwnd, &mut class) as usize;
    let class = String::from_utf16_lossy(&class[..n.min(64)]);
    !matches!(
        class.as_str(),
        "Shell_TrayWnd" | "Progman" | "WorkerW" | "SHELLDLL_DefView" | "Windows.UI.Core.CoreWindow"
    )
}

/// 窗口是否被 DWM 幽灵化（cloaked）。
///
/// UWP 程序关掉窗口后进程会被挂起，`ApplicationFrameWindow` 宿主窗仍然存在且
/// `IsWindowVisible == TRUE`（因此光看可见性会把它当成运行中程序），真正让它消失的是
/// DWM 的 cloak 属性；同一属性也被系统用来隐藏「其它虚拟桌面」上的窗口。
/// 任务栏对这类窗口不显示按钮，Dock 必须保持一致，否则每次启动都会凭空多出
/// 「照片」「设置」两个图标。
///
/// 查询失败（老系统没有 DWM）时按「未幽灵化」处理，宁可多显示也不要漏掉真实程序。
pub unsafe fn is_cloaked(hwnd: windows::Win32::Foundation::HWND) -> bool {
    let mut cloaked: u32 = 0;
    DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut core::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
}

/// 取窗口所属进程 PID（失败返回 0）。用于 Dock 同 PID 去重。
pub fn pid_from_hwnd(hwnd: usize) -> u32 {
    if hwnd == 0 {
        return 0;
    }
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(
            HWND(hwnd as *mut core::ffi::c_void),
            Some(&mut pid),
        );
        pid
    }
}

/// 取窗口所属进程的 exe 路径（失败返回空串）。
pub fn exe_from_hwnd(hwnd: usize) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(
            windows::Win32::Foundation::HWND(hwnd as *mut core::ffi::c_void),
            Some(&mut pid),
        );
        exe_from_pid(pid)
    }
}

/// 按 PID 取 exe 路径（失败或指向自己时返回空串）。
/// 托盘图标在托管模式下只拿得到 PID（WM_COPYDATA 不带路径），Dock 放大时
/// 需要它去 exe 里取高清图标。
pub fn exe_from_pid(pid: u32) -> String {
    if pid == 0 || pid == unsafe { GetCurrentProcessId() } {
        return String::new();
    }
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let _handle = HandleGuard(process);
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        if ok.is_err() || len == 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

//! @file       flyout.rs
//! @role       弹窗守位：回答图标矩形 + 把应用悬停卡片一次性搬到悬停图标旁
//! @functions
//!   - Placement                        一个图标的屏幕矩形（Dock 重绘后写入）
//!   - PlacementTable                   位置表 + 查询
//!   - answer_icon_rect(table, dm, ...) 回答 Shell_NotifyIconGetRect（dm=1 左上 / 2 右下）
//!   - watch_flyout(icon_hwnd, anchor)  悬停进入时启动守位：找卡片 → 一次性摆位 → 复核 → 放手
//!   - cancel_watch_pid(pid)            点击前吊销该进程的守位（TTL）
//!   - invalidate_flyout_watches()      布局/DPI 变化时让所有守位线程退出
//! @depends    windows-rs
//! @state      单一摆放者，绝不持续拉扯
//!
//! 真机事实（Orbit.FlyoutMonitor + GETMESSAGE 探针）：
//!   1. Explorer 悬停只发一条 MOUSEMOVE；微信收到后 **自己** 摆一次浮窗，之后终身不动。
//!   2. 真任务栏稳，是因为全程只有一个摆放者；Dock 飘忽来自「微信自摆 + 我们持续 SetWindowPos」双摆放者。
//!   3. 微信浮窗可能是顶层窗口的子窗口，且弹出后会把自己激活成前台——不能按前台过滤。
//! 因此本模块：只发一条 MOUSEMOVE（见 tray_input::send_hover），浮窗若没落在图标旁，
//! 由后台线程做**一次性纠正**：找到 → 搬到位 → 最多复核 3 次 → 退出。
//! 点击真实面板前调用 cancel_watch_pid，避免把面板当卡片挪走导致应用闪退。

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, POINT, RECT, HWND};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, SetWindowPos, GWL_EXSTYLE, GWL_STYLE,
    SWP_NOACTIVATE, SWP_NOSENDCHANGING, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW,
    WS_EX_TOOLWINDOW,
};

use super::appicon::{exe_from_pid, pid_from_hwnd};

/// 浮窗相对锚点（悬停图标）的展开方向。AstraBar 当前是底部 Dock，主要用 Above。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlyoutSide {
    Above,
    Below,
    Left,
    Right,
}

/// 一个托盘图标在 Dock 上的屏幕矩形（物理像素）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Placement {
    pub fn center(&self) -> (i32, i32) {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }
}

/// 位置表：Dock 每次重绘后写入，应用查询时读取。
#[derive(Default)]
pub struct PlacementTable {
    entries: Mutex<Vec<(usize, u32, Placement)>>,
}

impl PlacementTable {
    pub fn new() -> Self { Self::default() }

    pub fn set(&self, hwnd: usize, uid: u32, rect: Placement) {
        let mut e = self.entries.lock().unwrap_or_else(|x| x.into_inner());
        if let Some(slot) = e.iter_mut().find(|(h, u, _)| *h == hwnd && *u == uid) {
            slot.2 = rect;
        } else {
            e.push((hwnd, uid, rect));
        }
    }

    /// dm=1 取左上，dm=2 取右下；找不到返回 None。
    pub fn query(&self, hwnd: usize, uid: u32, dm: u32) -> Option<(i32, i32)> {
        let e = self.entries.lock().unwrap_or_else(|x| x.into_inner());
        let p = e.iter().find(|(h, u, _)| *h == hwnd && *u == uid).map(|x| x.2)?;
        Some(if dm == 2 { (p.right, p.bottom) } else { (p.left, p.top) })
    }
}

/// 回答 Shell_NotifyIconGetRect：把 MAKELPARAM(x,y) 塞进 LRESULT。
pub fn answer_icon_rect(table: &PlacementTable, hwnd: usize, uid: u32, dm: u32) -> Option<isize> {
    let (x, y) = table.query(hwnd, uid, dm)?;
    Some(((y as isize & 0xffff) << 16) | (x as isize & 0xffff))
}

// ── 一次性守位 ────────────────────────────────────────────────────────────

const FIND_TIMEOUT: Duration = Duration::from_millis(2600);
const FIND_POLL: Duration = Duration::from_millis(35);
const CORRECT_POLL: Duration = Duration::from_millis(260);
const MAX_CORRECTIONS: usize = 3;
const DRIFT_TOLERANCE: i32 = 2;
const FLYOUT_GAP: i32 = 1;
const MIN_WIDTH: i32 = 60;
const MIN_HEIGHT: i32 = 40;
const MAX_WIDTH: i32 = 800;
const MAX_HEIGHT: i32 = 900;
const CANCEL_TTL: Duration = Duration::from_millis(1500);
const WS_MAXIMIZE: u32 = 0x0100_0000;

/// 每次启动/失效 +1；旧线程拿到的 generation 对不上就立刻退出，
/// 避免 Dock 移动后旧线程还拿过期锚点把浮窗往回拽。
static GENERATION: AtomicUsize = AtomicUsize::new(1);

/// 点击吊销表：pid → 过期时刻。用 TTL 而不是永久集合：
/// 一次点击会产生 MouseDown + MouseUp 两次 Cancel，守位线程最多消费一次；
/// 永久记录会让第二次残留，之后每次悬停都被误判成「刚点击过」。
static CANCELLED: Mutex<Option<HashMap<u32, Instant>>> = Mutex::new(None);

/// 让所有在跑的守位线程立刻退出（Dock 换边、DPI 变化、退出时调用）。
pub fn invalidate_flyout_watches() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

/// 点击转发前调用：TTL 内该进程的守位线程会自行退出，不再挪动真实面板。
pub fn cancel_watch_pid(pid: u32) {
    if pid == 0 { return; }
    let until = Instant::now() + CANCEL_TTL;
    let mut g = CANCELLED.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    if map.len() >= 16 {
        let now = Instant::now();
        map.retain(|_, deadline| *deadline > now);
    }
    map.insert(pid, until);
}

fn is_cancelled(pid: u32) -> bool {
    let mut g = CANCELLED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = g.as_mut() else { return false };
    let Some(deadline) = map.get(&pid).copied() else { return false };
    if deadline <= Instant::now() {
        map.remove(&pid);
        return false;
    }
    true
}

/// 守位线程启动时消费一次吊销（MouseDown/Up 会各写一次，只允许消费一次）。
fn consume_cancel(pid: u32) -> bool {
    let mut g = CANCELLED.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = g.as_mut() else { return false };
    let alive = map.get(&pid).is_some_and(|deadline| *deadline > Instant::now());
    map.remove(&pid);
    alive
}

/// 守位句柄：Drop 时置停止标志并等线程退出，同时释放本代次。
pub struct FlyoutWatch {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    generation: usize,
}

impl Drop for FlyoutWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            drop(h);
        }
        // 只失效自己这一代，避免误伤刚启动的新守位。
        let current = GENERATION.load(Ordering::Acquire);
        if current == self.generation {
            GENERATION.fetch_add(1, Ordering::AcqRel);
        }
    }
}

/// 悬停进入时调用。icon_hwnd 是托盘图标注册窗口，用来确定归属进程；
/// anchor 是**鼠标悬停的那个图标槽位**的屏幕矩形（物理像素）。
pub fn watch_flyout(icon_hwnd: usize, anchor: Placement, side: FlyoutSide) -> FlyoutWatch {
    let stop = Arc::new(AtomicBool::new(false));
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let pid = pid_from_hwnd(icon_hwnd);
    let exe = if pid == 0 { String::new() } else { exe_from_pid(pid) };
    let exe = exe.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();

    let s = stop.clone();
    let handle = std::thread::spawn(move || {
        if pid == 0 {
            crate::core::support::debug("flyout watch skipped: icon pid=0");
            return;
        }
        let started = Instant::now();
        let mut target = None;
        while !s.load(Ordering::Acquire) && started.elapsed() < FIND_TIMEOUT {
            if generation != GENERATION.load(Ordering::Acquire) { return; }
            if consume_cancel(pid) { return; }
            std::thread::sleep(FIND_POLL);
            target = find_flyout(pid, &exe, &anchor, side);
            if target.is_some() { break; }
        }
        let Some(hwnd) = target else {
            crate::core::support::debug(&format!(
                "flyout watch: pid={pid} exe={exe} 2.6s 内未发现需纠正的浮窗（多半已就位）"
            ));
            return;
        };

        crate::core::support::debug(&format!(
            "flyout found hwnd=0x{:X} pid={pid}; 一次性搬到图标{side:?}",
            hwnd.0 as usize
        ));

        for correction in 0..=MAX_CORRECTIONS {
            if s.load(Ordering::Acquire) || generation != GENERATION.load(Ordering::Acquire) { return; }
            if is_cancelled(pid) { return; }
            if !unsafe { IsWindow(Some(hwnd)) }.as_bool() { return; }
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() { return; }
            if rect.right <= rect.left || rect.bottom <= rect.top { return; }

            let (x, y) = target_point(&rect, &anchor, side);
            if (rect.left - x).abs() <= DRIFT_TOLERANCE && (rect.top - y).abs() <= DRIFT_TOLERANCE {
                crate::core::support::debug(&format!(
                    "flyout 已在图标{side:?} ({x},{y})，纠正 {correction} 次后放手"
                ));
                return;
            }
            if correction == MAX_CORRECTIONS {
                crate::core::support::debug("flyout 纠正次数用尽，放手不再拉扯");
                return;
            }
            unsafe {
                let _ = SetWindowPos(
                    hwnd, None, x, y, 0, 0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
                );
            }
            crate::core::support::debug(&format!(
                "flyout correct #{correction}: ({},{}) -> ({x},{y})", rect.left, rect.top
            ));
            std::thread::sleep(CORRECT_POLL);
        }
    });

    FlyoutWatch { stop, handle: Some(handle), generation }
}

/// 找微信自绘浮窗：归属目标进程（同 pid 或同 exe 前缀）、可见、tool 类、
/// 尺寸合理，且**尚未**位于目标位。同时枚举顶层窗口和子窗口。
fn find_flyout(pid: u32, exe: &str, anchor: &Placement, side: FlyoutSide) -> Option<HWND> {
    struct FindCtx<'a> {
        pid: u32,
        exe: &'a str,
        names: HashMap<u32, String>,
        anchor: Placement,
        side: FlyoutSide,
        best: Option<(HWND, i64)>,
    }

    fn belongs(ctx: &mut FindCtx<'_>, hwnd: HWND) -> bool {
        let mut wpid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut wpid)); }
        if wpid == 0 { return false; }
        if wpid == ctx.pid { return true; }
        if ctx.exe.is_empty() { return false; }
        let name = ctx.names.entry(wpid).or_insert_with(|| {
            exe_from_pid(wpid).rsplit('\\').next().unwrap_or("").to_ascii_lowercase()
        });
        name.starts_with(ctx.exe)
    }

    fn consider(hwnd: HWND, ctx: &mut FindCtx<'_>) {
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() { return; }
        if !belongs(ctx, hwnd) { return; }

        let mut rect = RECT::default();
        if unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() { return; }
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w < MIN_WIDTH || h < MIN_HEIGHT || w > MAX_WIDTH || h > MAX_HEIGHT { return; }

        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        if ex & WS_EX_APPWINDOW.0 != 0 || style & WS_MAXIMIZE != 0 { return; }

        let mut class = [0u16; 256];
        let len = unsafe { GetClassNameW(hwnd, &mut class) };
        let class = String::from_utf16_lossy(&class[..len.max(0) as usize]).to_ascii_lowercase();
        // 微信 4 的浮窗类名是 Qt51514QWindowToolSaveBits，含 Tool 但未必设 WS_EX_TOOLWINDOW。
        if ex & WS_EX_TOOLWINDOW.0 == 0 && !class.contains("tool") { return; }
        if class.starts_with("#32768") { return; } // 真菜单不守

        // 关键：不按前台过滤。微信悬浮卡带「暂不处理」按钮，弹出后会把自己激活成前台。
        let (x, y) = target_point(&rect, &ctx.anchor, ctx.side);
        if (rect.left - x).abs() <= DRIFT_TOLERANCE && (rect.top - y).abs() <= DRIFT_TOLERANCE {
            return;
        }
        let area = (w as i64) * (h as i64);
        if ctx.best.is_none_or(|(_, best_area)| area < best_area) {
            ctx.best = Some((hwnd, area));
        }
    }

    let mut ctx = FindCtx {
        pid, exe, names: HashMap::new(), anchor: *anchor, side, best: None,
    };

    unsafe extern "system" fn top_cb(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let ctx = &mut *(lparam.0 as *mut FindCtx<'_>);
        consider(hwnd, ctx);
        // 微信浮窗可能是某个顶层窗口的子窗口，仅枚举顶层会漏掉。
        unsafe extern "system" fn child_cb(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
            let ctx = &mut *(lparam.0 as *mut FindCtx<'_>);
            consider(hwnd, ctx);
            windows::core::BOOL(1)
        }
        unsafe {
            let _ = EnumChildWindows(Some(hwnd), Some(child_cb), LPARAM(ctx as *mut _ as isize));
        }
        windows::core::BOOL(1)
    }

    unsafe {
        let _ = EnumWindows(Some(top_cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    ctx.best.map(|(hwnd, _)| hwnd)
}

/// 纯几何摆位（不含显示器工作区夹取），便于单测。
fn target_point_raw(popup: &RECT, anchor: &Placement, side: FlyoutSide) -> (i32, i32) {
    let w = popup.right - popup.left;
    let h = popup.bottom - popup.top;
    let (cx, cy) = anchor.center();
    match side {
        FlyoutSide::Below => (cx - w / 2, anchor.bottom + FLYOUT_GAP),
        FlyoutSide::Right => (anchor.right + FLYOUT_GAP, cy - h / 2),
        FlyoutSide::Left => (anchor.left - w - FLYOUT_GAP, cy - h / 2),
        FlyoutSide::Above => (cx - w / 2, anchor.top - h - FLYOUT_GAP),
    }
}

/// 以**悬停的那个图标**为锚点摆位，横向 Dock 贴图标上/下沿并水平居中，
/// 纵向 Dock 贴图标左/右沿并垂直居中；整条 Dock 居中会让弹窗飘到屏幕中间。
fn target_point(popup: &RECT, anchor: &Placement, side: FlyoutSide) -> (i32, i32) {
    let w = popup.right - popup.left;
    let h = popup.bottom - popup.top;
    let (mut x, mut y) = target_point_raw(popup, anchor, side);

    // 夹到锚点所在显示器的工作区，避免贴边时弹窗跑出屏幕。
    let (cx, cy) = anchor.center();
    unsafe {
        let mon = MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO::default();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut info).as_bool() {
            let work = info.rcWork;
            x = x.clamp(work.left + FLYOUT_GAP, (work.right - FLYOUT_GAP - w).max(work.left + FLYOUT_GAP));
            y = y.clamp(work.top + FLYOUT_GAP, (work.bottom - FLYOUT_GAP - h).max(work.top + FLYOUT_GAP));
        }
    }
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_query_dm() {
        let t = PlacementTable::new();
        t.set(1, 2, Placement { left: 10, top: 20, right: 60, bottom: 70 });
        assert_eq!(t.query(1, 2, 1), Some((10, 20)));
        assert_eq!(t.query(1, 2, 2), Some((60, 70)));
        assert_eq!(t.query(1, 3, 1), None);
    }

    #[test]
    fn answer_encodes_makelparam() {
        let t = PlacementTable::new();
        t.set(1, 2, Placement { left: 0x1234, top: 0x5678, right: 0, bottom: 0 });
        let v = answer_icon_rect(&t, 1, 2, 1).unwrap();
        assert_eq!(v & 0xffff, 0x1234);
        assert_eq!((v >> 16) & 0xffff, 0x5678);
    }

    /// 浮窗按图标槽位中心水平对齐，下沿贴在槽位上沿之外。
    #[test]
    fn target_above_dock_uses_anchor_slot() {
        let popup = RECT { left: 0, top: 0, right: 300, bottom: 120 };
        let anchor = Placement { left: 850, top: 980, right: 890, bottom: 1020 };
        let (x, y) = target_point_raw(&popup, &anchor, FlyoutSide::Above);
        // 水平对齐图标中心 870；下沿 = 槽位上沿 - gap。
        assert_eq!(x, 720);
        assert_eq!(y, 980 - 120 - FLYOUT_GAP);
    }

    #[test]
    fn target_below_dock_flips_to_anchor_bottom() {
        let popup = RECT { left: 0, top: 0, right: 300, bottom: 120 };
        let anchor = Placement { left: 850, top: 0, right: 890, bottom: 40 };
        let (_, y) = target_point_raw(&popup, &anchor, FlyoutSide::Below);
        assert_eq!(y, 40 + FLYOUT_GAP);
    }
}

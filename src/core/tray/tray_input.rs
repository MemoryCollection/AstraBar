//! @file       tray_input.rs
//! @role       托盘交互：向左键/右键/悬停目标投回调消息，不动鼠标
//! @functions
//!   - send_click(table, hwnd, uid, button)   按协议版本编码并投递点击
//!   - send_hover(table, hwnd, uid, enter, x, y)  投递悬停（按当前 HoverMode 编码）
//!   - set_hover_mode / hover_mode            切换并读取悬停投递策略
//!   - click_event(button, version)           按钮 → 事件码
//!   - dump_click(button, entry, sent)        (private) 命中日志开启时导出投递结果
//! @depends    windows-rs, tray_icon, tray_msg
//! @state      交互投递按 v0/v3/v4 编码；悬停可在 AstraBar 原版 / Orbit 方式之间切换

// Dock 绘制图标后才接触发点（send_click / send_hover / click_event）。
#![allow(dead_code)]

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use windows::Win32::Foundation::{LPARAM, WPARAM, HWND};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SendNotifyMessageW, GetWindowThreadProcessId};

use super::tray_icon::IconTable;
use super::tray_registry;
use super::tray_msg::{
    encode_click_v0, encode_click_v4, normalize_version, valid_callback_msg, TrayIdentity,
    NIN_SELECT, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSELEAVE,
    WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

/// 托盘悬停投递策略，设置页可切换（默认保留 AstraBar 原版）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoverMode {
    /// 原版：所有版本一律 v3 编码（wParam=uID、lParam=0x0200），坐标不进消息，离开不投递。
    #[default]
    Legacy,
    /// Orbit-C# 方式：按图标协议版本编码，v4 把屏幕坐标塞进 wParam；
    /// 进入发 WM_MOUSEMOVE（槽位中心）、离开发 WM_MOUSELEAVE。
    Orbit,
}

impl HoverMode {
    pub fn as_config(self) -> &'static str {
        match self { Self::Legacy => "legacy", Self::Orbit => "orbit" }
    }

    pub fn from_config(value: &str) -> Self {
        match value { "legacy" => Self::Legacy, _ => Self::Orbit }
    }
}

// 0 = Legacy, 1 = Orbit。默认 Orbit(v4)；全局进程内共享，Dock 每个屏一个窗口但必须同一策略。
static HOVER_MODE: AtomicU8 = AtomicU8::new(1);

pub fn set_hover_mode(mode: HoverMode) {
    HOVER_MODE.store(match mode { HoverMode::Legacy => 0, HoverMode::Orbit => 1 }, Ordering::Relaxed);
}

pub fn hover_mode() -> HoverMode {
    if HOVER_MODE.load(Ordering::Relaxed) == 1 { HoverMode::Orbit } else { HoverMode::Legacy }
}

/// 悬停消息的 wParam/lParam 编码。原版恒用 v3；Orbit 方式按版本选 v4/v3。
/// 抽成纯函数便于锁定两种编码的字节布局。
pub fn encode_hover(
    mode: HoverMode,
    version: u32,
    uid: u32,
    event: u32,
    x: i32,
    y: i32,
) -> (usize, isize) {
    match mode {
        HoverMode::Legacy => encode_click_v0(uid, WM_MOUSEMOVE),
        HoverMode::Orbit if version >= 4 => encode_click_v4(uid, event, x, y),
        HoverMode::Orbit => encode_click_v0(uid, event),
    }
}

/// 按钮类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    /// 左键双击的第二次点击（对齐 Explorer：先单击 NIN_SELECT，再补 DBLCLK）。
    /// 只在 Dock 判定为双击时追加投递，单击行为完全不变。
    LeftDouble,
}

/// 按按钮与协议版本算事件码（单个事件，供测试与调用方查询）。
///
/// 只有 v3 用 NIN_SELECT / WM_CONTEXTMENU 这类「激活通知」。v4 的物理鼠标点击
/// 仍是 WM_LBUTTONDOWN/UP、WM_RBUTTONDOWN/UP（只是坐标改放 wParam）——见
/// NOTIFYICONDATAW 文档。只认鼠标消息的 v4 应用（如小米互联服务的 WinUI 托盘）
/// 收到 NIN_SELECT 会直接忽略，表现为左右键全无反应。
pub fn click_event(button: Button, version: u32) -> u32 {
    match (button, version) {
        (Button::Left, 3) => NIN_SELECT,
        (Button::Right, 3) => WM_CONTEXTMENU,
        (Button::Left, _) => WM_LBUTTONDOWN,
        (Button::Right, _) => WM_RBUTTONDOWN,
        (Button::LeftDouble, _) => WM_LBUTTONDBLCLK,
    }
}

/// 一次点击要投的完整事件序列。v0/v2 与 v4 必须发 DOWN+UP 一对：
/// 前者是旧协议惯例，后者是 Explorer 对物理鼠标点击的真实行为；只发 DOWN
/// 会让「在 UP 上才动作」的应用（很多托盘菜单）毫无反应。
/// v3 的 NIN_SELECT / WM_CONTEXTMENU 本身即完整事件，不补 UP。
pub fn click_events(button: Button, version: u32) -> &'static [u32] {
    match (button, version) {
        (Button::Left, 3) => &[NIN_SELECT],
        (Button::Right, 3) => &[WM_CONTEXTMENU],
        (Button::Left, _) => &[WM_LBUTTONDOWN, WM_LBUTTONUP],
        (Button::Right, _) => &[WM_RBUTTONDOWN, WM_RBUTTONUP],
        (Button::LeftDouble, 3) => &[WM_LBUTTONDBLCLK],
        (Button::LeftDouble, _) => &[WM_LBUTTONDBLCLK, WM_LBUTTONUP],
    }
}

/// 从图标表找目标并投递点击。
///
/// 返回是否成功投递。目标需凑齐 hwnd / callback_msg / uid / version。
pub fn send_click(
    table: &Arc<IconTable>,
    hwnd: usize,
    uid: u32,
    button: Button,
    x: i32,
    y: i32,
) -> bool {
    let _perf = crate::core::support::perf::Scope::new("tray.click");
    let list = table.snapshot();
    let Some(entry) = list.iter().find(|e| {
        TrayIdentity { hwnd: e.identity.hwnd, uid: e.identity.uid, guid: e.identity.guid }
            .matches(&TrayIdentity { hwnd, uid, guid: None })
    }) else {
        crate::core::support::debug(&format!(
            "tray click ABORT: no entry for hwnd={} uid={} table_len={}", hwnd, uid, list.len()
        ));
        return false;
    };

    // 真 Explorer 的 TRAYDATA 才是注册权威值：假宿主在 MODIFY 帧可能收到
    // callback_msg=0 / ver=0，直接照它发会投到 WM_NULL。读不到才回退图标表。
    let _perf_lookup = crate::core::support::perf::Scope::new("tray.click.lookup");
    // 带 generation 的 TTL 缓存，避免每次点击都跨进程读 Explorer TRAYDATA。
    let authority = tray_registry::read_all_with_generation(table.generation())
        .into_iter()
        .find(|a| a.hwnd == hwnd && a.uid == uid);
    drop(_perf_lookup);
    // 只有权威值是完整可用时才整套替换（hwnd/uid/msg 必须配套），
    // 否则退回图标表，避免拿 A 的窗口 + B 的消息号混投。
    let use_authority = authority.as_ref()
        .is_some_and(|a| a.hwnd != 0 && valid_callback_msg(a.msg));
    let target = if use_authority { authority.as_ref().unwrap().hwnd } else { hwnd };
    let target_uid = if use_authority { authority.as_ref().unwrap().uid } else { entry.identity.uid };
    let msg = if use_authority { authority.as_ref().unwrap().msg } else { entry.callback_msg };
    let version = normalize_version(if use_authority && authority.as_ref().unwrap().ver != 0 {
        authority.as_ref().unwrap().ver
    } else {
        entry.version
    });
    if !valid_callback_msg(msg) {
        crate::core::support::debug(&format!(
            "tray click ABORT: invalid msg=0x{:x} hwnd={} uid={} authority_found={}",
            msg, hwnd, uid, authority.is_some()
        ));
        return false;
    }

    // 点击前允许前台，否则应用弹窗被焦点锁挡住，表现为「点了没反应」
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(HWND(target as *mut core::ffi::c_void), Some(&mut pid));
        if pid != 0 { let _ = AllowSetForegroundWindow(pid); }
    }

    // 按协议投完整事件序列：v0/v2 与 v4 一律 DOWN+UP（双击再补一次 UP），
    // v3 只投 NIN_SELECT / WM_CONTEXTMENU 单事件。
    let events = click_events(button, version);
    let mut all_sent = true;
    for &event in events {
        let (wp, lp) = if version >= 4 {
            encode_click_v4(target_uid, event, x, y)
        } else {
            encode_click_v0(target_uid, event)
        };
        let sent = unsafe { SendNotifyMessageW(HWND(target as *mut core::ffi::c_void), msg, WPARAM(wp), LPARAM(lp)) };
        if !sent.is_ok() { all_sent = false; }
        let send_err = if sent.is_ok() { 0 } else { std::io::Error::last_os_error().raw_os_error().unwrap_or(0) };
        dump_click(button, uid, msg, version, event, sent.is_ok());
        crate::core::support::debug(&format!(
            "tray click button={:?} uid={} target={} msg=0x{:x} ver={} event=0x{:x} authority={} sent={} err={} | entry(hwnd={} uid={} msg=0x{:x} ver={} exe={:?}) auth_detail={:?} target_alive={}",
            button, target_uid, target, msg, version, event, use_authority, sent.is_ok(), send_err,
            entry.identity.hwnd, entry.identity.uid, entry.callback_msg, entry.version, entry.exe,
            authority.as_ref().map(|a| (a.hwnd, a.uid, a.msg, a.ver, a.exe.as_str())),
            unsafe { super::tray::is_window_alive(target) }
        ));
    }
    all_sent
}

/// 投递悬停进入/离开。
///
/// 原版（Legacy）：真机探针（GETMESSAGE 钩子 + 临时托盘图标）确认 Explorer 对 Qt 微信
/// 发的是 v3 的 WM_MOUSEMOVE：wParam = uID，lParam = 0x0200，坐标不进消息；只在进入时发。
///
/// Orbit 方式：对齐 Orbit-C# 的 RealMove 策略——按图标协议版本编码，v4 时坐标进
/// wParam、uID 进 lParam 高 16 位；进入发 WM_MOUSEMOVE，离开发 WM_MOUSELEAVE。
/// 坐标是 Dock 槽位中心（见 ui/src/main.rs::forward_hover），应用按首条消息一次性摆浮窗。
/// 不补 NIN_POPUPOPEN/POPUPCLOSE：Qt 微信对它们无效，追加反而打乱浮窗。
pub fn send_hover(table: &Arc<IconTable>, hwnd: usize, uid: u32, enter: bool, x: i32, y: i32) -> bool {
    let _perf = crate::core::support::perf::Scope::new("tray.hover");
    let mode = hover_mode();
    // 原版行为：离开不投递，程序靠自己的 hover 跟踪收起浮窗。
    if mode == HoverMode::Legacy && !enter { return false; }
    let list = table.snapshot();
    let Some(entry) = list.iter().find(|e| {
        TrayIdentity { hwnd: e.identity.hwnd, uid: e.identity.uid, guid: e.identity.guid }
            .matches(&TrayIdentity { hwnd, uid, guid: None })
    }) else { return false; };
    let _perf_lookup = crate::core::support::perf::Scope::new("tray.hover.lookup");
    // 悬停频率比点击更高，同样走 TTL + generation 缓存。
    let authority = tray_registry::read_all_with_generation(table.generation())
        .into_iter()
        .find(|a| a.hwnd == hwnd && a.uid == uid);
    drop(_perf_lookup);
    let use_authority = authority.as_ref()
        .is_some_and(|a| a.hwnd != 0 && valid_callback_msg(a.msg));
    let target = if use_authority { authority.as_ref().unwrap().hwnd } else { hwnd };
    let target_uid = if use_authority { authority.as_ref().unwrap().uid } else { entry.identity.uid };
    let msg = if use_authority { authority.as_ref().unwrap().msg } else { entry.callback_msg };
    // 与 send_click 同源：真 TRAYDATA 的版本优先，读不到才用图标表。
    let version = normalize_version(if use_authority && authority.as_ref().unwrap().ver != 0 {
        authority.as_ref().unwrap().ver
    } else {
        entry.version
    });
    if !valid_callback_msg(msg) { return false; }
    let event = if enter { WM_MOUSEMOVE } else { WM_MOUSELEAVE };

    // Orbit 方式进入时授予前台，否则应用弹浮窗可能被焦点锁挡住（对齐 Orbit-C# GrantForeground）。
    if mode == HoverMode::Orbit && enter {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(HWND(target as *mut core::ffi::c_void), Some(&mut pid));
            if pid != 0 { let _ = AllowSetForegroundWindow(pid); }
        }
    }

    let (wp, lp) = encode_hover(mode, version, target_uid, event, x, y);
    let sent = unsafe { SendNotifyMessageW(HWND(target as *mut core::ffi::c_void), msg, WPARAM(wp), LPARAM(lp)) };
    crate::core::support::debug(&format!(
        "tray hover uid={} target={} msg=0x{:x} ver={} event=0x{:x} mode={:?} at=({},{}) authority={} sent={}",
        target_uid, target, msg, version, event, mode, x, y, use_authority, sent.is_ok()
    ));
    sent.is_ok()
}

/// 命中日志开启时逐条导出托盘点击，供真机探针核对左右键事件码。
fn dump_click(button: Button, uid: u32, msg: u32, version: u32, event: u32, sent: bool) {
    if !crate::core::support::debug_enabled() {
        return;
    }
    use std::io::Write;
    let name = match button {
        Button::Left => "left",
        Button::Right => "right",
        Button::LeftDouble => "leftdbl",
    };
    let line = format!("{name}\tuid={uid}\tmsg=0x{msg:x}\tver={version}\tevent=0x{event:x}\tsent={sent}\n");
    let path = crate::core::support::debug_log_path("d42-clicks.txt");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true).append(true).open(path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v3_replaces_down_up_with_select() {
        // 只有 v3 用激活通知。
        assert_eq!(click_event(Button::Left, 3), NIN_SELECT);
        assert_eq!(click_event(Button::Right, 3), WM_CONTEXTMENU);
        assert_eq!(click_event(Button::Left, 0), WM_LBUTTONDOWN);
        assert_eq!(click_event(Button::Right, 2), WM_RBUTTONDOWN);
        // v4 的物理点击必须是鼠标消息，不是 NIN_SELECT（小米/WinUI 托盘只认这个）。
        assert_eq!(click_event(Button::Left, 4), WM_LBUTTONDOWN);
        assert_eq!(click_event(Button::Right, 4), WM_RBUTTONDOWN);
        // 双击事件码与托盘版本无关，恒为 WM_LBUTTONDBLCLK。
        assert_eq!(click_event(Button::LeftDouble, 4), WM_LBUTTONDBLCLK);
        assert_eq!(click_event(Button::LeftDouble, 0), WM_LBUTTONDBLCLK);
    }

    #[test]
    fn click_event_sequences_by_version() {
        // v0/v2：DOWN+UP 一对。
        assert_eq!(click_events(Button::Left, 0), &[WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert_eq!(click_events(Button::Right, 2), &[WM_RBUTTONDOWN, WM_RBUTTONUP]);
        // v3：激活通知单事件，不补 UP。
        assert_eq!(click_events(Button::Left, 3), &[NIN_SELECT]);
        assert_eq!(click_events(Button::Right, 3), &[WM_CONTEXTMENU]);
        // v4：与 v0 一样是 DOWN+UP，只是编码走 v4（坐标进 wParam）。
        assert_eq!(click_events(Button::Left, 4), &[WM_LBUTTONDOWN, WM_LBUTTONUP]);
        assert_eq!(click_events(Button::Right, 4), &[WM_RBUTTONDOWN, WM_RBUTTONUP]);
        // 双击：DBLCLK（+UP，v3 除外）。
        assert_eq!(click_events(Button::LeftDouble, 3), &[WM_LBUTTONDBLCLK]);
        assert_eq!(click_events(Button::LeftDouble, 4), &[WM_LBUTTONDBLCLK, WM_LBUTTONUP]);
    }

    /// 原版悬停必须走 v3 编码：wParam=uID、lParam=WM_MOUSEMOVE。
    /// 不随图标版本变化（Legacy 是刻意保留的旧行为）。
    #[test]
    fn hover_encodes_as_v3_mousemove() {
        let (wp, lp) = encode_hover(HoverMode::Legacy, 4, 7, WM_MOUSEMOVE, 123, 456);
        assert_eq!(wp, 7, "wParam 放 uID，不放坐标");
        assert_eq!(lp, WM_MOUSEMOVE as isize, "lParam 放事件码 WM_MOUSEMOVE");
        assert_ne!(lp, 0x0406isize, "不能退化成 v4 NIN_POPUPOPEN");
    }

    /// Orbit 方式对齐 Orbit-C#：v4 图标把屏幕坐标打包进 wParam，uID 放 lParam 高 16 位。
    #[test]
    fn orbit_hover_encodes_v4_coordinates() {
        let (wp, lp) = encode_hover(HoverMode::Orbit, 4, 7, WM_MOUSEMOVE, 1234, 567);
        assert_eq!(wp, ((567 << 16) | 1234) as usize, "wParam=(y<<16)|x 物理坐标");
        assert_eq!(lp, ((7 << 16) | WM_MOUSEMOVE) as isize, "lParam=(uid<<16)|事件码");
        let (wp, lp) = encode_hover(HoverMode::Orbit, 4, 7, WM_MOUSELEAVE, 1234, 567);
        assert_eq!(wp, ((567 << 16) | 1234) as usize, "离开事件同样带坐标");
        assert_eq!(lp, ((7 << 16) | WM_MOUSELEAVE) as isize);
    }

    /// Orbit 方式遇到 v3 及更旧的图标退回 v3 编码，坐标不进消息。
    #[test]
    fn orbit_hover_falls_back_to_v3() {
        let (wp, lp) = encode_hover(HoverMode::Orbit, 3, 9, WM_MOUSEMOVE, 1234, 567);
        assert_eq!(wp, 9);
        assert_eq!(lp, WM_MOUSEMOVE as isize);
    }

    #[test]
    fn hover_mode_roundtrip() {
        set_hover_mode(HoverMode::Orbit);
        assert_eq!(hover_mode(), HoverMode::Orbit);
        set_hover_mode(HoverMode::Legacy);
        assert_eq!(hover_mode(), HoverMode::Legacy);
        assert_eq!(HoverMode::from_config("orbit"), HoverMode::Orbit);
        assert_eq!(HoverMode::from_config("legacy"), HoverMode::Legacy);
        assert_eq!(HoverMode::from_config("???").as_config(), "orbit");
    }
}

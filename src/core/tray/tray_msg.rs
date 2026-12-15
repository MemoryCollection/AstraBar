//! @file       tray_msg.rs
//! @role       托盘协议：WM_COPYDATA 载荷解析、消息编码、图标身份匹配
//! @functions
//!   - TrayNotify                       解析出的 NOTIFYICONDATA 摘要
//!   - TrayNotify::parse(payload)       从 WM_COPYDATA 载荷解析（兼容 x86/x64 布局）
//!   - TrayIdentity                     图标身份（GUID 优先，否则 hWnd+uID）
//!   - TrayIdentity::matches(a, b)      按 Explorer 规则比对身份
//!   - encode_click / encode_hover      按协议版本编码 wParam/lParam
//!   - EVENT_*                          事件码常量
//!   - is_registered_msg(msg)           是否注册消息（禁止转发，防递归）
//! @depends    windows-rs
//! @state      协议解析，纯函数可单测

// 协议常量/编码函数供 Dock 交互使用。
#![allow(dead_code)]

// ── 事件码 ────────────────────────────────────────────────────────────────
pub const NIN_SELECT: u32 = 0x0400;
pub const NIN_POPUPOPEN: u32 = 0x0406;
pub const NIN_POPUPCLOSE: u32 = 0x0407;
pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_RBUTTONDBLCLK: u32 = 0x0206;

// ── NIM 消息 ──────────────────────────────────────────────────────────────
pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETVERSION: u32 = 4;

/// NOTIFYICONDATA.uFlags：本次通知是否带图标。
/// 只有 `NIM_MODIFY | NIF_ICON | hIcon=0` 才是真正的「灭帧」；只更新 tip 的
/// MODIFY 也常带 icon=0，不能当成闪烁。
pub const NIF_ICON: u32 = 0x0002;

/// Shell 注册消息下界。>= 0xC000 的消息绝不转发给真 Explorer，否则广播
/// TaskbarCreated 会形成「转发→重新注册→回发→转发」无限递归。
pub const WM_USER: u32 = 0x0400;
pub fn is_registered_msg(msg: u32) -> bool {
    msg >= 0xC000
}

/// 一条托盘通知的摘要（跨 x86/x64 统一为 usize 句柄）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayNotify {
    pub cb_size: u32,
    pub message: u32,       // NIM_ADD / MODIFY / DELETE / SETVERSION
    pub hwnd: usize,
    pub uid: u32,
    pub flags: u32,
    pub callback_msg: u32,
    pub icon: usize,        // hIcon
    pub version: u32,
    pub tip: String,
    pub guid: Option<[u8; 16]>,
}

/// 解析结果：载荷可能是 SHELLTRAYDATA(dwData=1) 或 NOTIFYICONIDENTIFIER(dwData=3)。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Copydata {
    /// SHELLTRAYDATA：+0 magic, +4 dwMessage, +8 NOTIFYICONDATA
    Notify(TrayNotify),
    /// WINNOTIFYICONIDENTIFIER：+4 dm, +16 hWnd, +20 uID, +24 guidItem
    IconRect { dm: u32, hwnd: usize, uid: u32, guid: Option<[u8; 16]> },
    Invalid,
}

/// 从 WM_COPYDATA 载荷解析。
///
/// NOTIFYICONDATAW 布局随发送进程位数变化：
/// - 32 位（Wow64）应用：packed(1)，cbSize=956 (0x3BC)
/// - 64 位应用：repr(C)，cbSize=976 (0x3D0)
/// 文档只给了 956 的偏移，直接用会把 64 位应用解析错位——此处按 cbSize 分流。
pub unsafe fn parse_copydata(dw_data: usize, payload: &[u8]) -> Copydata {
    match dw_data {
        1 => parse_shelltraydata(payload),
        3 => parse_identifier(payload),
        _ => Copydata::Invalid,
    }
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// 按句柄宽度读：x86 布局的 HWND/HICON 是 4 字节，x64 是 8 字节。
/// 不能一律按进程 usize 读，否则 x86 载荷会把相邻 uID 吞进来。
fn handle_at(b: &[u8], off: usize, wide: bool) -> Option<usize> {
    if wide {
        let s = b.get(off..off + 8)?;
        let v = u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]);
        Some(v as usize)
    } else {
        u32_at(b, off).map(|v| v as usize)
    }
}

/// 按当前进程指针宽度读（用于本地构造的结构体，如 IDENTIFIER）。
fn usize_at_local(b: &[u8], off: usize) -> Option<usize> {
    handle_at(b, off, std::mem::size_of::<usize>() == 8)
}

fn wchars_at(b: &[u8], off: usize, count: usize) -> String {
    let mut out = String::new();
    for i in 0..count {
        if let Some(u) = u32_at(b, off + i * 2) {
            let c = (u & 0xffff) as u16;
            if c == 0 { break; }
            out.push(char::from_u32(c as u32).unwrap_or('\u{fffd}'));
        } else { break; }
    }
    out
}

fn parse_shelltraydata(payload: &[u8]) -> Copydata {
    // +0 magic (忽略), +4 dwMessage, +8 NOTIFYICONDATA
    let message = match u32_at(payload, 4) { Some(v) => v, None => return Copydata::Invalid };
    let nid = match payload.get(8..) { Some(s) => s, None => return Copydata::Invalid };
    let cb = match u32_at(nid, 0) { Some(v) => v, None => return Copydata::Invalid };

    // 两种布局各字段相对 NID 起点的偏移。
    let x86 = cb == 956;
    let (hwnd_off, uid_off, flags_off, cbmsg_off, icon_off, tip_off, ver_off, guid_off) =
        if x86 {
            // packed(1), 32 位句柄 —— 与 NOTIFYICONDATA 的二进制布局一致
            (4usize, 8usize, 12usize, 16usize, 20usize, 24usize, 800usize, 936usize)
        } else {
            // repr(C), 64 位：4 字节 cbSize 后补 4 对齐，句柄/图标各 8 字节
            (8usize, 16usize, 20usize, 24usize, 32usize, 40usize, 816usize, 952usize)
        };

    let hwnd = match handle_at(nid, hwnd_off, !x86) { Some(v) => v, None => return Copydata::Invalid };
    let uid = match u32_at(nid, uid_off) { Some(v) => v, None => return Copydata::Invalid };
    let flags = u32_at(nid, flags_off).unwrap_or(0);
    let callback_msg = u32_at(nid, cbmsg_off).unwrap_or(0);
    let icon = handle_at(nid, icon_off, !x86).unwrap_or(0);
    // NOTIFYICONDATA.uVersion 与 uTimeout 是 union：只有 NIM_SETVERSION 帧里这个
    // 字段才是协议版本。NIM_ADD / NIM_MODIFY 帧里它是 balloon 超时毫秒数，或未
    // 初始化的栈垃圾（V0 应用从不 SETVERSION）。小米互联服务 ADD 帧读到
    // 0x6c7ce7a3，被当成 v4 用坐标编码投递，与它的 V0 协议完全错位 → 点击全失效。
    // 因此只在 SETVERSION 帧采信该字段，其余帧一律归一化为 0（V0 默认）。
    let version = if message == NIM_SETVERSION {
        u32_at(nid, ver_off).unwrap_or(0)
    } else {
        0
    };
    let tip = wchars_at(nid, tip_off, 128);
    let guid = nid.get(guid_off..guid_off + 16)
        .and_then(|s| <[u8; 16]>::try_from(s).ok())
        .filter(|g| g.iter().any(|&b| b != 0));

    Copydata::Notify(TrayNotify {
        cb_size: cb, message, hwnd, uid, flags, callback_msg, icon, version, tip, guid,
    })
}

fn parse_identifier(payload: &[u8]) -> Copydata {
    // WINNOTIFYICONIDENTIFIER：+4 dm, +16 hWnd, +20 uID, +24 guidItem
    let dm = u32_at(payload, 4).unwrap_or(0);
    // WINNOTIFYICONIDENTIFIER 的 hWnd 通常是 8 字节（载荷由 64 位 shell 构造），
    // 但 dm 查询来自应用，仍按进程宽度读；uID 在 +20。
    let hwnd = usize_at_local(payload, 16).unwrap_or(0);
    let uid = u32_at(payload, 20).unwrap_or(0);
    let guid = payload.get(24..40)
        .and_then(|s| <[u8; 16]>::try_from(s).ok())
        .filter(|g| g.iter().any(|&b| b != 0));
    Copydata::IconRect { dm, hwnd, uid, guid }
}

/// 图标身份。Explorer 规则：两边都带 GUID 才按 GUID 认，否则按 hWnd+uID。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrayIdentity {
    pub hwnd: usize,
    pub uid: u32,
    pub guid: Option<[u8; 16]>,
}

impl TrayIdentity {
    pub fn from(n: &TrayNotify) -> Self {
        Self { hwnd: n.hwnd, uid: n.uid, guid: n.guid }
    }

    pub fn matches(&self, other: &Self) -> bool {
        match (self.guid, other.guid) {
            (Some(a), Some(b)) => a == b,
            _ => self.hwnd == other.hwnd && self.uid == other.uid,
        }
    }
}

/// 把 ID 编码进 lParam 低 16 位（事件码在高 16 位），仅 v0/v3 用。
#[allow(dead_code)]
pub fn encode_lparam_v0(uid: u32, event: u32) -> i64 {
    (((uid & 0xffff) << 16) | (event & 0xffff)) as i64
}

/// v4：wParam = (y<<16)|x（屏幕坐标），lParam = (uid<<16)|event。
pub fn encode_click_v4(uid: u32, event: u32, x: i32, y: i32) -> (usize, isize) {
    let wp = (((y as u32 & 0xffff) << 16) | (x as u32 & 0xffff)) as usize;
    let lp = (((uid & 0xffff) << 16) | (event & 0xffff)) as isize;
    (wp, lp)
}

/// v0/v3：wParam = uid，lParam = event。
pub fn encode_click_v0(uid: u32, event: u32) -> (usize, isize) {
    (uid as usize, event as isize)
}

/// 消息号合法性：0 和 0xFFFFFFFF 必须丢弃（等同投 WM_NULL）。
pub fn valid_callback_msg(msg: u32) -> bool {
    msg != 0 && msg != u32::MAX
}

/// 协议版本归一化。合法托盘版本只有 0~4；uVersion/uTimeout 联合里读到的
/// 栈垃圾（如小米的 0x6c7ce7a3）一律按 V0 处理，避免误用 v4 坐标编码。
/// 投递前过一遍，兜住 authority（真 TRAYDATA）路径可能读到的异常值。
pub fn normalize_version(ver: u32) -> u32 {
    if ver <= 4 { ver } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nid_x64(message: u32, hwnd: u64, uid: u32, cbmsg: u32, ver: u32) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 976];
        b[4..8].copy_from_slice(&message.to_le_bytes());
        let n = &mut b[8..];
        n[0..4].copy_from_slice(&976u32.to_le_bytes());
        n[8..16].copy_from_slice(&hwnd.to_le_bytes());
        n[16..20].copy_from_slice(&uid.to_le_bytes());
        n[24..28].copy_from_slice(&cbmsg.to_le_bytes());
        n[816..820].copy_from_slice(&ver.to_le_bytes());
        b
    }

    #[test]
    fn parses_x64_nid() {
        let b = nid_x64(NIM_SETVERSION, 0x1234_5678, 7, 0x8001, 4);
        match unsafe { parse_copydata(1, &b) } {
            Copydata::Notify(n) => {
                assert_eq!(n.message, NIM_SETVERSION);
                assert_eq!(n.hwnd, 0x1234_5678);
                assert_eq!(n.uid, 7);
                assert_eq!(n.callback_msg, 0x8001);
                assert_eq!(n.version, 4);
                assert_eq!(n.cb_size, 976);
            }
            other => panic!("解析错误: {:?}", other),
        }
    }

    #[test]
    fn add_frame_ignores_garbage_version() {
        // V0 应用（如小米互联服务）ADD 帧的 uVersion/uTimeout union 是栈垃圾，
        // 必须归一化为 0，否则会被当成 v4 用坐标编码投递导致点击全失效。
        let b = nid_x64(NIM_ADD, 0x1234_5678, 318, 0x6b7, 0x6c7ce7a3);
        match unsafe { parse_copydata(1, &b) } {
            Copydata::Notify(n) => {
                assert_eq!(n.message, NIM_ADD);
                assert_eq!(n.uid, 318);
                assert_eq!(n.callback_msg, 0x6b7);
                assert_eq!(n.version, 0, "ADD 帧的垃圾 uVersion 必须忽略");
            }
            other => panic!("解析错误: {:?}", other),
        }
    }

    #[test]
    fn parses_x86_nid() {
        // packed(1) 32 位：cbSize=956，句柄 4 字节
        let mut b = vec![0u8; 8 + 956];
        b[4..8].copy_from_slice(&NIM_MODIFY.to_le_bytes());
        let n = &mut b[8..];
        n[0..4].copy_from_slice(&956u32.to_le_bytes());
        n[4..8].copy_from_slice(&0xABCDu32.to_le_bytes());
        n[8..12].copy_from_slice(&9u32.to_le_bytes());
        n[16..20].copy_from_slice(&0x9000u32.to_le_bytes());
        n[800..804].copy_from_slice(&3u32.to_le_bytes());
        match unsafe { parse_copydata(1, &b) } {
            Copydata::Notify(x) => {
                assert_eq!(x.message, NIM_MODIFY);
                assert_eq!(x.hwnd, 0xABCD);
                assert_eq!(x.uid, 9);
                assert_eq!(x.callback_msg, 0x9000);
                assert_eq!(x.version, 0, "MODIFY 帧不采信 uVersion");
            }
            other => panic!("解析错误: {:?}", other),
        }
    }

    #[test]
    fn identity_guid_rules() {
        let g1 = [1u8; 16];
        let g2 = [2u8; 16];
        let a = TrayIdentity { hwnd: 1, uid: 1, guid: Some(g1) };
        let b = TrayIdentity { hwnd: 2, uid: 2, guid: Some(g1) };
        let c = TrayIdentity { hwnd: 1, uid: 1, guid: Some(g2) };
        assert!(a.matches(&b), "两边都有 GUID 时按 GUID，忽略 hwnd/uid");
        assert!(!a.matches(&c), "GUID 不同即不同身份");
        let d = TrayIdentity { hwnd: 1, uid: 1, guid: None };
        let e = TrayIdentity { hwnd: 1, uid: 1, guid: Some(g1) };
        assert!(d.matches(&e), "任一边无 GUID 时按 hwnd+uid");
    }

    #[test]
    fn encodes_clicks() {
        let (wp, lp) = encode_click_v4(5, NIN_SELECT, 100, 200);
        assert_eq!(wp, ((200 << 16) | 100) as usize);
        assert_eq!(lp, ((5 << 16) | NIN_SELECT) as isize);
        let (wp, lp) = encode_click_v0(5, WM_CONTEXTMENU);
        assert_eq!(wp, 5);
        assert_eq!(lp, WM_CONTEXTMENU as isize);
    }

    #[test]
    fn normalizes_garbage_versions_to_v0() {
        assert_eq!(normalize_version(0), 0);
        assert_eq!(normalize_version(3), 3);
        assert_eq!(normalize_version(4), 4);
        // 小米互联服务 ADD 帧读到的栈垃圾
        assert_eq!(normalize_version(0x6c7ce7a3), 0);
    }

    #[test]
    fn rejects_registered_and_invalid_messages() {
        assert!(is_registered_msg(0xC000));
        assert!(is_registered_msg(0xC001));
        assert!(!is_registered_msg(WM_USER));
        assert!(!valid_callback_msg(0));
        assert!(!valid_callback_msg(u32::MAX));
        assert!(valid_callback_msg(0x8001));
    }
}

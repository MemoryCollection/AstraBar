//! 跨进程消息定义。watch / mail-app 发，主程序收。
//! 一行一条 JSON，以 \n 结尾；避免流式粘包处理。

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// loopback 端口。仅本机进程可见，无需管理员权限；固定端口便于三个进程对齐。
pub const IPC_PORT: u16 = 27391;
pub const IPC_ADDR: &str = "127.0.0.1";

/// 一条通知横幅所需的全部字段（与主程序 banner::Notice 对齐）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NoticePayload {
    /// 去重键：watch 侧 account_id:uid，主程序按它再去重一次（进程内）。
    pub id: String,
    /// 验证码优先；没有就放发件人。
    pub title: String,
    /// 标题下面的一行（主题）。
    pub line: String,
    /// 页脚提示（"点击打开邮箱"）。
    pub footer: String,
    /// 账号 id + UID：点横幅时据此唤起 mail-app 并定位到这封邮件。
    pub account_id: String,
    pub uid: u32,
    /// 强调色（ARGB），0 用主程序默认。
    pub accent: u32,
}

/// watch 心跳写盘间隔与状态过期阈值（秒）。
pub const WATCH_HEARTBEAT_SECS: u64 = 5;
pub const WATCH_STALE_SECS: u64 = 15;

/// 单个账号在 watch 进程里的运行状态。state 用字符串跨进程传递，版本错位时也能反序列化。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchAccountStatus {
    pub state: String,
    pub detail: String,
    pub last_uid: u32,
}

/// data/mail-watch-status.json：watch 独占写入，邮箱窗口和设置窗口只读。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchStatusFile {
    pub updated_at: u64,
    pub pid: u32,
    pub accounts: HashMap<String, WatchAccountStatus>,
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl WatchStatusFile {
    pub fn path() -> PathBuf {
        crate::core::support::data_path("mail-watch-status.json")
    }

    pub fn load() -> Self {
        let Ok(text) = std::fs::read_to_string(Self::path()) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = crate::core::support::atomic_write_text(Self::path(), &text);
        }
    }

    /// 心跳过期就当作监听没在跑，UI 不能再报“监听中”。
    pub fn fresh(&self) -> bool {
        self.updated_at > 0 && unix_now().saturating_sub(self.updated_at) <= WATCH_STALE_SECS
    }
}

/// 统一的状态圆点与文案，mail-app / settings-ui 共用，避免两边各写一套判断。
pub fn watch_status_view(
    file: &WatchStatusFile,
    account_id: &str,
    enabled: bool,
) -> (&'static str, String) {
    if !enabled {
        return ("dim", "已停用".into());
    }
    if !file.fresh() {
        return ("fail", "监听未运行".into());
    }
    let Some(status) = file.accounts.get(account_id) else {
        return ("dim", "状态未知".into());
    };
    match status.state.as_str() {
        "idle" => ("ok", "IDLE 监听中".into()),
        "polling" => ("ok", "轮询中".into()),
        "connecting" => (
            "warn",
            if status.detail.is_empty() { "连接中".into() } else { status.detail.clone() },
        ),
        "error" => (
            "fail",
            if status.detail.is_empty() { "连接失败".into() } else { status.detail.clone() },
        ),
        _ => ("dim", "状态未知".into()),
    }
}

/// watch → 主程序的消息。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum WatchMessage {
    /// 新邮件横幅。
    Notice(NoticePayload),
    /// 某个账号的未读数（主程序汇总给胶囊芯片）。
    Unread { account_id: String, count: usize },
    /// 账号连通状态（可选，设置页/胶囊展示）。
    Status {
        account_id: String,
        state: String,
        detail: String,
    },
    /// watch 进程就绪（主程序可据此确认链路通了）。
    Ready { pid: u32 },
}

/// mail-app → 主程序的消息。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum AppMessage {
    /// 应用内复制了邮件正文，主程序要吞掉下一次剪贴板历史采集。
    ClipboardSuppress,
    /// 把某封邮件标为已读的请求（watch 不在时由主程序转给 watch）。
    MarkRead { account_id: String, uid: u32 },
    /// mail-app 就绪。
    Ready { pid: u32 },
}

/// 统一信封：管道里流的是它，主程序按 kind 分流。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Envelope {
    Watch(WatchMessage),
    App(AppMessage),
}

impl Envelope {
    pub fn to_line(&self) -> String {
        let mut s = serde_json::to_string(self).unwrap_or_default();
        s.push('\n');
        s
    }

    pub fn from_line(line: &str) -> Option<Self> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        serde_json::from_str(line).ok()
    }
}

/// 唤起 mail-app 的命令行参数（UTF-16 原样作为单个参数传递，避免 shell 拆分）。
/// 用法：mail-app.exe --open <base64url(account_id)> <uid>
pub fn open_arguments(account_id: &str, uid: u32) -> [String; 3] {
    [
        "--open".to_string(),
        base64url_encode(account_id.as_bytes()),
        uid.to_string(),
    ]
}

/// 极简 base64url 编码（无 padding），命令行里不含空格/引号，免得被拆开。
pub fn base64url_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4 + 2) / 3);
    let mut i = 0;
    while i + 3 <= bytes.len() {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | bytes[i + 2] as u32;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
        out.push(T[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = bytes.len() - i;
    if rem == 1 {
        let n = (bytes[i] as u32) << 16;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
    } else if rem == 2 {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8);
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
    }
    out
}

pub fn base64url_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len() * 3 / 4);
    let mut i = 0;
    while i + 4 <= b.len() {
        let a = val(b[i])? << 18 | val(b[i + 1])? << 12 | val(b[i + 2])? << 6 | val(b[i + 3])?;
        out.push((a >> 16) as u8);
        out.push((a >> 8) as u8);
        out.push(a as u8);
        i += 4;
    }
    let rem = b.len() - i;
    if rem == 2 {
        let a = val(b[i])? << 18 | val(b[i + 1])? << 12;
        out.push((a >> 16) as u8);
    } else if rem == 3 {
        let a = val(b[i])? << 18 | val(b[i + 1])? << 12 | val(b[i + 2])? << 6;
        out.push((a >> 16) as u8);
        out.push((a >> 8) as u8);
    } else if rem == 1 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_roundtrip() {
        for s in ["", "a", "ab", "abc", "mail-123", "账号-id"] {
            let enc = base64url_encode(s.as_bytes());
            let dec = base64url_decode(&enc).unwrap();
            assert_eq!(String::from_utf8(dec).unwrap(), s);
        }
    }

    #[test]
    fn envelope_line_roundtrip() {
        let e = Envelope::Watch(WatchMessage::Notice(NoticePayload {
            id: "a:1".into(),
            title: "123456".into(),
            line: "验证码".into(),
            footer: "点击打开".into(),
            account_id: "a".into(),
            uid: 1,
            accent: 0xFF_FFC857,
        }));
        let line = e.to_line();
        let back = Envelope::from_line(&line).unwrap();
        match back {
            Envelope::Watch(WatchMessage::Notice(n)) => assert_eq!(n.title, "123456"),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn watch_status_expires_without_heartbeat() {
        let mut file = WatchStatusFile::default();
        assert!(!file.fresh());
        file.updated_at = unix_now();
        assert!(file.fresh());
        file.updated_at = unix_now() - WATCH_STALE_SECS - 1;
        assert!(!file.fresh());
    }

    #[test]
    fn watch_status_view_never_claims_listening_when_stale() {
        let mut file = WatchStatusFile::default();
        file.accounts.insert("a".into(), WatchAccountStatus {
            state: "idle".into(),
            detail: "IDLE 监听中".into(),
            last_uid: 1,
        });
        let (class, text) = watch_status_view(&file, "a", true);
        assert_eq!(class, "fail");
        assert_eq!(text, "监听未运行");

        file.updated_at = unix_now();
        let (class, text) = watch_status_view(&file, "a", true);
        assert_eq!(class, "ok");
        assert_eq!(text, "IDLE 监听中");

        let (class, text) = watch_status_view(&file, "missing", true);
        assert_eq!(class, "dim");
        assert_eq!(text, "状态未知");

        let (class, text) = watch_status_view(&file, "a", false);
        assert_eq!(class, "dim");
        assert_eq!(text, "已停用");
    }
}

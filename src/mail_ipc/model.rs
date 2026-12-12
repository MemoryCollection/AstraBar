//! 跨进程消息定义。watch / mail-app 发，主程序收。
//! 一行一条 JSON，以 \n 结尾；避免流式粘包处理。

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
}

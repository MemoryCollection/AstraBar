//! 底层模块共用的持久化配置结构（UI 无关，从 LuminaBar config.rs 抽取）。

use serde::{Deserialize, Serialize};

/// 一个邮箱账号（可内置服务商预设，也可自定义 IMAP 服务器）。
///
/// 密码字段存 QQ 邮箱授权码 / 应用专用密码；由调用方决定落盘位置。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailAccount {
    /// 稳定 id：后台线程与 UI 用它关联状态，改名不影响。
    pub id: String,
    /// 设置页与邮箱面板显示的别名。
    pub label: String,
    pub email: String,
    /// IMAP 登录用户名；留空时回退 email。
    pub username: String,
    pub password: String,
    /// 服务商 key（qq/163/gmail/...），custom 表示完全自定义。
    pub provider: String,
    pub imap_host: String,
    pub imap_port: u16,
    /// true = 直连 SSL/TLS（993）；false = 明文 + STARTTLS（143）。
    pub imap_ssl: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_ssl: bool,
    /// 监听的邮箱文件夹，默认 INBOX。
    pub mailbox: String,
    pub enabled: bool,
}

impl Default for MailAccount {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            email: String::new(),
            username: String::new(),
            password: String::new(),
            provider: "custom".into(),
            imap_host: String::new(),
            imap_port: 993,
            imap_ssl: true,
            smtp_host: String::new(),
            smtp_port: 465,
            smtp_ssl: true,
            mailbox: "INBOX".into(),
            enabled: true,
        }
    }
}

impl MailAccount {
    /// 新账号的临时 id。
    pub fn new_id() -> String {
        use std::time::{SystemTime, UNIX_EPOCH};
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        format!("mail-{millis:x}")
    }

    /// 用户可辨识的名称：别名优先，其次邮箱地址。
    pub fn display_name(&self) -> String {
        let label = self.label.trim();
        if !label.is_empty() {
            return label.to_string();
        }
        let email = self.email.trim();
        if email.is_empty() {
            "未命名账号".into()
        } else {
            email.split('@').next().unwrap_or(email).to_string()
        }
    }

    /// IMAP 登录名：未单独填写时用完整邮箱地址。
    pub fn login_name(&self) -> String {
        let name = self.username.trim();
        if name.is_empty() { self.email.trim().to_string() } else { name.to_string() }
    }

    /// 是否有足够信息发起连接。
    pub fn is_ready(&self) -> bool {
        !self.imap_host.trim().is_empty()
            && self.imap_port > 0
            && !self.login_name().is_empty()
            && !self.password.is_empty()
    }
}

/// 托盘图标的目标像素尺寸（物理像素）。
/// 由 UI 层在启动时设置；默认 40（与原 LuminaBar 一致）。
static TRAY_ICON_SIZE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(40);

pub fn tray_icon_size() -> u32 {
    TRAY_ICON_SIZE.load(std::sync::atomic::Ordering::Relaxed).max(16)
}

pub fn set_tray_icon_size(size: u32) {
    TRAY_ICON_SIZE.store(size.max(16), std::sync::atomic::Ordering::Relaxed);
}

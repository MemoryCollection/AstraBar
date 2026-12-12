use super::*;

/// 内置邮箱服务器预设。`key` 写进配置，用户也可选 custom 后自己填。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MailProvider {
    pub key: &'static str,
    pub name: &'static str,
    pub imap_host: &'static str,
    pub imap_port: u16,
    pub imap_ssl: bool,
    pub smtp_host: &'static str,
    pub smtp_port: u16,
    pub smtp_ssl: bool,
    pub hint: &'static str,
}

/// 设置页预设按钮展示顺序（自定义放最后，点击后清空主机让玩家自己填）。
pub const MAIL_PROVIDERS: [MailProvider; 9] = [
    MailProvider { key: "qq", name: "QQ邮箱", imap_host: "imap.qq.com", imap_port: 993, imap_ssl: true, smtp_host: "smtp.qq.com", smtp_port: 465, smtp_ssl: true, hint: "设置 → 账户 → IMAP/SMTP 服务 → 生成授权码" },
    MailProvider { key: "163", name: "163邮箱", imap_host: "imap.163.com", imap_port: 993, imap_ssl: true, smtp_host: "smtp.163.com", smtp_port: 465, smtp_ssl: true, hint: "设置 → POP3/IMAP/SMTP → 新增授权密码" },
    MailProvider { key: "126", name: "126邮箱", imap_host: "imap.126.com", imap_port: 993, imap_ssl: true, smtp_host: "smtp.126.com", smtp_port: 465, smtp_ssl: true, hint: "设置 → POP3/IMAP/SMTP → 新增授权密码" },
    MailProvider { key: "foxmail", name: "Foxmail", imap_host: "imap.foxmail.com", imap_port: 993, imap_ssl: true, smtp_host: "smtp.foxmail.com", smtp_port: 465, smtp_ssl: true, hint: " Foxmail 账户设置 → 生成客户端授权码" },
    MailProvider { key: "outlook", name: "Outlook", imap_host: "outlook.office365.com", imap_port: 993, imap_ssl: true, smtp_host: "smtp.office365.com", smtp_port: 587, smtp_ssl: false, hint: "账户安全 → 高级安全设置 → 应用密码" },
    MailProvider { key: "gmail", name: "Gmail", imap_host: "imap.gmail.com", imap_port: 993, imap_ssl: true, smtp_host: "smtp.gmail.com", smtp_port: 587, smtp_ssl: false, hint: "Google 账户 → 安全性 → 应用专用密码" },
    MailProvider { key: "139", name: "139邮箱", imap_host: "imap.139.com", imap_port: 993, imap_ssl: true, smtp_host: "smtp.139.com", smtp_port: 465, smtp_ssl: true, hint: "设置 → 客户端授权码" },
    MailProvider { key: "sina", name: "新浪邮箱", imap_host: "imap.sina.com", imap_port: 993, imap_ssl: true, smtp_host: "smtp.sina.com", smtp_port: 465, smtp_ssl: true, hint: "邮箱设置 → 客户端授权码" },
    MailProvider { key: "custom", name: "自定义", imap_host: "", imap_port: 993, imap_ssl: true, smtp_host: "", smtp_port: 465, smtp_ssl: true, hint: "自行填写 IMAP 主机、端口与登录名" },
];

/// 按 key 找预设；未知 key 回落到自定义。
pub fn provider_for(key: &str) -> &'static MailProvider {
    MAIL_PROVIDERS
        .iter()
        .find(|p| p.key.eq_ignore_ascii_case(key.trim()))
        .unwrap_or(&MAIL_PROVIDERS[MAIL_PROVIDERS.len() - 1])
}

/// 用预设填充账号的服务器字段（保留已有的别名/邮箱/凭据）。
pub fn apply_provider(account: &mut MailAccount, key: &str) {
    let p = provider_for(key);
    account.provider = p.key.to_string();
    account.imap_host = p.imap_host.to_string();
    account.imap_port = p.imap_port;
    account.imap_ssl = p.imap_ssl;
    account.smtp_host = p.smtp_host.to_string();
    account.smtp_port = p.smtp_port;
    account.smtp_ssl = p.smtp_ssl;
}

/// 账号连通状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MailState {
    Disabled,
    #[default]
    Waiting,
    Connecting,
    Idle,
    Polling,
    Testing,
    Error,
}

impl MailState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "已停用",
            Self::Waiting => "等待连接",
            Self::Connecting => "连接中",
            Self::Idle => "IDLE 监听中",
            Self::Polling => "轮询中",
            Self::Testing => "测试中",
            Self::Error => "连接失败",
        }
    }
}

/// 一个账号此刻的状态（线程写，设置页与邮箱面板读）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountStatus {
    pub state: MailState,
    pub detail: String,
}

impl AccountStatus {
    pub fn new(state: MailState, detail: impl Into<String>) -> Self {
        Self { state, detail: detail.into() }
    }
    /// 设置页状态徽标文案。
    pub fn label(&self) -> String {
        if self.detail.is_empty() {
            self.state.label().to_string()
        } else {
            format!("{} · {}", self.state.label(), self.detail)
        }
    }
}

/// 全部账号状态与最近邮件；用 Mutex 包住，主线程只在消息到达时整体克隆。
#[derive(Clone, Debug, Default)]
pub struct MailSnapshot {
    pub statuses: HashMap<String, AccountStatus>,
    pub messages: Vec<MailMessage>,
    /// 最近一次自动抽取的验证码（供横幅/胶囊提示复用）。
    pub latest_code: Option<String>,
    /// 用户已点开、但服务端 STORE 尚未确认的邮件；重新拉取时保留本地已读态。
    pub pending_read: Vec<(String, u32)>,
    /// 用户手工标为未读、但服务端 STORE 尚未确认的邮件；重新拉取时保留本地未读态。
    pub pending_unread: Vec<(String, u32)>,
}

impl MailSnapshot {
    pub fn status_of(&self, id: &str) -> AccountStatus {
        self.statuses
            .get(id)
            .cloned()
            .unwrap_or_else(|| AccountStatus::new(MailState::Waiting, "尚未连接"))
    }

    /// 未读邮件数（按账号过滤时传 id）。
    pub fn unread(&self, account_id: Option<&str>) -> usize {
        self.messages
            .iter()
            .filter(|m| m.unread && account_id.map_or(true, |id| m.account_id == id))
            .count()
    }

    pub fn replace_messages(&mut self, account_id: &str, mut fresh: Vec<MailMessage>) {
        if let Some(code) = fresh.iter().rev().find_map(|m| m.code.clone()) {
            self.latest_code = Some(code);
        }
        // 已读/未读回写是异步的；服务端确认前再次拉取时不要把本地状态改回去。
        for message in &mut fresh {
            if self.pending_read.iter().any(|(id, uid)| id == account_id && *uid == message.uid) {
                message.unread = false;
            }
            if self.pending_unread.iter().any(|(id, uid)| id == account_id && *uid == message.uid) {
                message.unread = true;
            }
        }
        self.messages.retain(|m| m.account_id != account_id);
        self.messages.append(&mut fresh);
        self.messages.sort_by(|a, b| b.uid.cmp(&a.uid));
        if self.messages.len() > MAX_MESSAGES * MAX_ACCOUNTS {
            self.messages.truncate(MAX_MESSAGES * MAX_ACCOUNTS);
        }
    }
}

/// 面板里的一封邮件。正文按段保存，绘制时逐段折行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailMessage {
    pub account_id: String,
    pub account_label: String,
    pub uid: u32,
    pub from_name: String,
    pub from_addr: String,
    pub subject: String,
    pub preview: String,
    pub body: String,
    pub date: String,
    pub code: Option<String>,
    pub validity: String,
    pub label: String,
    pub unread: bool,
}

impl MailMessage {
    /// 列表左栏的标题：发件人显示名优先，其次邮箱前缀。
    pub fn sender(&self) -> String {
        if !self.from_name.is_empty() {
            return self.from_name.clone();
        }
        if self.from_addr.is_empty() {
            return "未知发件人".into();
        }
        self.from_addr.split('@').next().unwrap_or(&self.from_addr).to_string()
    }

    /// 正文首行摘要（列表用）。
    pub fn summary(&self) -> String {
        if let Some(code) = &self.code {
            return format!("验证码 {code} {}", self.preview);
        }
        self.preview.clone()
    }
}

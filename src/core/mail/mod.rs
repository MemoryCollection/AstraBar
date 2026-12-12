//! 邮箱数据层：IMAP IDLE 收信、验证码抽取、账号预设（不含绘制）。

pub mod mail;

pub use crate::core::config::MailAccount;
pub use mail::{
    apply_provider, connect, extract_code, fetch_since, mark_read_locally,
    mark_unread_locally, provider_for, set_seen, spawn_accounts, test_account, MailMessage, MailNotify,
    MailReadQueue, MailSnapshot, MailState, MailUnreadQueue, NewMailHint, MAX_ACCOUNTS,
    MAX_MESSAGES, MAIL_PROVIDERS,
};

#![allow(unused_imports)]
//! @file       mail.rs
//! @role      邮箱账号后台：多服务商预设 / IMAP IDLE 实时收信 / 验证码抽取 / 连通状态
//! @functions
//!   - MailProvider / MAIL_PROVIDERS / provider_for  内置邮箱服务器预设与自定义回落
//!   - MailState / AccountStatus / MailSnapshot     账号连通状态与收件快照（线程写、主线程读）
//!   - MailMessage                                 一条邮件（含抽取出的验证码）
//!   - extract_code / extract_validity / category_for  正文验证码与标签抽取（纯函数，带单测）
//!   - parse_message                               RFC822 原文 → MailMessage
//!   - test_account                                后台连通性测试（连接/登录/SELECT）
//!   - spawn_accounts                              每个启用账号一个 IMAP IDLE 监听线程
//!   - MailNotify                                  后台 → UI 的通知回调（UI 无关）
//! @depends    imap, mail-parser, native-tls, windows, config::MailAccount
//! @state      IMAP over SSL/TLS（993）与 STARTTLS（143）都支持；IDLE 不可用时降级为 30 秒轮询；
//!             所有网络操作在独立线程，UI 帧只读 Arc<Mutex<MailSnapshot>>，授权码不写日志

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use imap::extensions::idle::SetReadTimeout;
use imap::types::Flag;
use imap::Session;
use mail_parser::MessageParser;
use native_tls::TlsConnector;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::core::config::MailAccount;

/// 后台 → UI 的通知回调（UI 无关：任意框架用 channel / 信号槽 / 消息循环都能接）。
pub type MailNotify = Arc<dyn Fn() + Send + Sync>;
/// UI → 后台的「标记已读」请求队列：(账号 id, UID)。
pub type MailReadQueue = Arc<Mutex<Vec<(String, u32)>>>;
/// UI → 后台的「标记未读」请求队列：(账号 id, UID)。
pub type MailUnreadQueue = Arc<Mutex<Vec<(String, u32)>>>;
/// 设置页账号数量上限（命中码段也按它预留）。
pub const MAX_ACCOUNTS: usize = 16;
/// 每个账号保留的最新邮件数量（IMAP UID 倒序取）。
pub const MAX_MESSAGES: usize = 40;
/// 连接 / 登录超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
/// IDLE 单次等待上限：到点检查退出标记，避免退出时卡在 29 分钟 keepalive 上。
const IDLE_WAIT: Duration = Duration::from_secs(20);
/// IDLE 不可用时的轮询间隔。
const POLL_INTERVAL: Duration = Duration::from_secs(30);

// ---- split modules ----
mod model;
mod parse;
mod runtime;
mod session;
mod sync;
pub mod watch;
#[cfg(test)]
mod tests;

pub use watch::NewMailHint;
pub use model::*;
pub use parse::*;
pub use runtime::*;
pub use session::*;
pub use sync::*;

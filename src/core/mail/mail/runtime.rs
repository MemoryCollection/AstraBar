use super::*;

/// 仅调试日志：授权码等敏感信息绝不写盘。
pub fn debug_log(text: &str) {
    if std::env::var_os("ASTRABAR_DEBUG").is_some() {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true).append(true).open("target/mail-read.txt")
        {
            let _ = writeln!(f, "{text}");
        }
    }
}

/// 后台测试账号连通性：连接 + 登录 + SELECT，返回可读摘要。
pub fn test_account(account: &MailAccount) -> Result<String, String> {
    if !account.is_ready() {
        return Err("服务器 / 用户名 / 授权码未填完整".into());
    }
    connect(account).and_then(|s| test_session(s, account))
}

pub fn test_session<S: Read + Write>(mut session: Session<S>, account: &MailAccount) -> Result<String, String> {
    let mailbox = session
        .select(&account.mailbox)
        .map_err(|e| format!("打开 {} 失败: {e}", account.mailbox))?;
    let _ = session.noop();
    let _ = session.logout();
    Ok(format!(
        "{}:{} · {} · {} 封邮件 · 协议 IMAP{}",
        account.imap_host,
        account.imap_port,
        account.mailbox,
        mailbox.exists,
        if account.imap_ssl { " over SSL" } else { " over STARTTLS" }
    ))
}

/// 为每个启用且配置完整的账号启动一个 IDLE 线程；返回停止标记供退出时置位。
pub fn spawn_accounts(
    accounts: &[MailAccount],
    snapshot: Arc<Mutex<MailSnapshot>>,
    notify: MailNotify,
    read_queue: MailReadQueue,
    unread_queue: MailUnreadQueue,
) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    for account in accounts.iter().filter(|a| a.enabled && a.is_ready()).cloned() {
        let snapshot = snapshot.clone();
        let stop = stop.clone();
        let read_queue = read_queue.clone();
        let unread_queue = unread_queue.clone();
        let notify = notify.clone();
        let name = format!("mail-idle-{}", account.id);
        let _ = std::thread::Builder::new().name(name).spawn(move || {
            if !account.imap_ssl && account.imap_port == 993 {
                set_status(&snapshot, &account.id, MailState::Error, "993 应配 SSL/TLS，STARTTLS 用 143");
                notify();
                return;
            }
            set_status(&snapshot, &account.id, MailState::Connecting, "正在连接服务器");
            notify();
            match connect(&account) {
                Ok(session) => run_session(session, &account, &snapshot, &stop, &notify, &read_queue, &unread_queue),
                Err(e) => {
                    set_status(&snapshot, &account.id, MailState::Error, e);
                    notify();
                }
            }
        });
    }
    stop
}

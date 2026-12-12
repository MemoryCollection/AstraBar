use super::*;

/// 建立连接并登录。
pub fn login<S: Read + Write + SetReadTimeout>(
    client: imap::Client<S>,
    account: &MailAccount,
) -> Result<Session<S>, String> {
    client
        .login(account.login_name(), &account.password)
        .map_err(|(e, _)| format!("登录失败: {e}"))
}

/// 按账号配置连接 IMAP：imap_ssl=true 走 SSL(993)，false 走 STARTTLS(143)。
/// 两种模式最终都是加密连接，凭据绝不在明文里发送。
pub fn connect(account: &MailAccount) -> Result<Session<native_tls::TlsStream<TcpStream>>, String> {
    let addrs: Vec<_> = (account.imap_host.as_str(), account.imap_port)
        .to_socket_addrs()
        .map_err(|e| format!("解析主机失败: {e}"))?
        .collect();
    let addr = *addrs.first().ok_or_else(|| "主机没有可用地址".to_string())?;
    let tcp = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
        .map_err(|e| format!("连接 {}:{} 失败: {e}", account.imap_host, account.imap_port))?;
    tcp.set_read_timeout(Some(CONNECT_TIMEOUT)).ok();
    let tls = TlsConnector::builder()
        .build()
        .map_err(|e| format!("TLS 初始化失败: {e}"))?;

    if account.imap_ssl {
        let stream = tls
            .connect(&account.imap_host, tcp)
            .map_err(|e| format!("TLS 握手失败: {e}"))?;
        let mut client = imap::Client::new(stream);
        client.read_greeting().map_err(|e| format!("服务器问候失败: {e}"))?;
        login(client, account)
    } else {
        // 明文先问候 → STARTTLS 协商 → 升级为 TLS → 再登录；凭据不会走明文。
        let mut client = imap::Client::new(tcp);
        client.read_greeting().map_err(|e| format!("服务器问候失败: {e}"))?;
        let secure = client
            .secure(&account.imap_host, &tls)
            .map_err(|e| format!("STARTTLS 升级失败: {e}"))?;
        login(secure, account)
    }
}

/// 取最近 N 封邮件（UID 倒序），用 PEEK 不写回 \Seen。
pub fn fetch_recent<S: Read + Write>(
    session: &mut Session<S>,
    account: &MailAccount,
    limit: usize,
) -> Result<Vec<MailMessage>, String> {
    session.select(&account.mailbox).map_err(|e| format!("打开文件夹失败: {e}"))?;
    let all = session.uid_search("ALL").map_err(|e| format!("搜索邮件失败: {e}"))?;
    let mut uids: Vec<u32> = all.into_iter().collect();
    uids.sort_unstable();
    let take = uids.len().min(limit);
    let picked: Vec<String> = uids.into_iter().rev().take(take).map(|u| u.to_string()).collect();
    if picked.is_empty() {
        return Ok(Vec::new());
    }
    let fetches = session
        .uid_fetch(picked.join(","), "(UID FLAGS BODY.PEEK[])")
        .map_err(|e| format!("读取邮件失败: {e}"))?;
    let mut out = Vec::new();
    for f in fetches.iter() {
        let uid = f.uid.unwrap_or(0);
        let unread = !f.flags().iter().any(|flag| matches!(flag, Flag::Seen));
        out.push(parse_message(f.body().unwrap_or_default(), account, uid, unread));
    }
    out.sort_by(|a, b| b.uid.cmp(&a.uid));
    Ok(out)
}

/// 按天数拉取历史邮件（UID 倒序），用 PEEK 不写 \Seen。
/// 默认只取最近 days 天，limit 控制单次上限；邮箱窗口用它避免全量拉取。
pub fn fetch_since<S: Read + Write>(
    session: &mut Session<S>,
    account: &MailAccount,
    days: i64,
    limit: usize,
) -> Result<Vec<MailMessage>, String> {
    session.select(&account.mailbox).map_err(|e| format!("打开文件夹失败: {e}"))?;
    let since = (chrono::Local::now() - chrono::Duration::days(days))
        .format("%d-%b-%Y")
        .to_string();
    let all = session
        .uid_search(format!("SINCE {since}"))
        .map_err(|e| format!("搜索邮件失败: {e}"))?;
    let mut uids: Vec<u32> = all.into_iter().collect();
    uids.sort_unstable();
    let picked: Vec<String> = uids
        .into_iter()
        .rev()
        .take(limit)
        .map(|u| u.to_string())
        .collect();
    if picked.is_empty() {
        return Ok(Vec::new());
    }
    let fetches = session
        .uid_fetch(picked.join(","), "(UID FLAGS BODY.PEEK[])")
        .map_err(|e| format!("读取邮件失败: {e}"))?;
    let mut out = Vec::new();
    for f in fetches.iter() {
        let uid = f.uid.unwrap_or(0);
        let unread = !f.flags().iter().any(|flag| matches!(flag, Flag::Seen));
        out.push(parse_message(f.body().unwrap_or_default(), account, uid, unread));
    }
    out.sort_by(|a, b| b.uid.cmp(&a.uid));
    Ok(out)
}

/// 把指定 UID 的 \Seen 状态回写到服务器。邮箱窗口的「已读/未读」按钮直接调用。
pub fn set_seen<S: Read + Write>(
    session: &mut Session<S>,
    uid: u32,
    seen: bool,
) -> Result<(), String> {
    let flags = if seen { "+FLAGS (\\Seen)" } else { "-FLAGS (\\Seen)" };
    session
        .uid_store(uid.to_string(), flags)
        .map(|_| ())
        .map_err(|e| format!("回写已读状态失败: {e}"))
}

/// 通用 IDLE 循环：先全量取最近邮件，再长连接等服务端推送。
pub fn run_session<S: Read + Write + SetReadTimeout>(
    mut session: Session<S>,
    account: &MailAccount,
    snapshot: &Arc<Mutex<MailSnapshot>>,
    stop: &Arc<AtomicBool>,
    notify: &MailNotify,
    read_queue: &MailReadQueue,
    unread_queue: &MailUnreadQueue,
) {
    match fetch_recent(&mut session, account, MAX_MESSAGES) {
        Ok(messages) => {
            set_status(snapshot, &account.id, MailState::Idle, "已同步最近邮件");
            if let Ok(mut s) = snapshot.lock() {
                s.replace_messages(&account.id, messages);
            }
            notify();
        }
        Err(e) => {
            set_status(snapshot, &account.id, MailState::Error, e);
            notify();
            return;
        }
    }

    drain_reads(&mut session, account, read_queue, snapshot, notify);
    drain_unreads(&mut session, account, unread_queue, snapshot, notify);

    let mut idle_ok = true;
    while !stop.load(Ordering::Relaxed) {
        drain_reads(&mut session, account, read_queue, snapshot, notify);
        drain_unreads(&mut session, account, unread_queue, snapshot, notify);
        if idle_ok {
            let changed = match session.idle() {
                Ok(mut handle) => {
                    handle.set_keepalive(IDLE_WAIT);
                    match handle.wait_with_timeout(IDLE_WAIT) {
                        Ok(_) => true,
                        Err(e) => {
                            set_status(snapshot, &account.id, MailState::Error, format!("IDLE 中断: {e}"));
                            notify();
                            break;
                        }
                    }
                }
                Err(e) => {
                    // 服务端不支持 IDLE 时不要停摆，退化成低频轮询。
                    idle_ok = false;
                    set_status(snapshot, &account.id, MailState::Polling, format!("IDLE 不可用({e})，30 秒轮询"));
                    notify();
                    false
                }
            };
            if stop.load(Ordering::Relaxed) {
                break;
            }
            if changed {
                match fetch_recent(&mut session, account, MAX_MESSAGES) {
                    Ok(messages) => {
                        set_status(snapshot, &account.id, MailState::Idle, "IDLE 已同步");
                        if let Ok(mut s) = snapshot.lock() {
                            s.replace_messages(&account.id, messages);
                        }
                        notify();
                    }
                    Err(e) => {
                        set_status(snapshot, &account.id, MailState::Error, e);
                        notify();
                    }
                }
            }
        } else {
            std::thread::sleep(POLL_INTERVAL);
            if stop.load(Ordering::Relaxed) {
                break;
            }
            match fetch_recent(&mut session, account, MAX_MESSAGES) {
                Ok(messages) => {
                    set_status(snapshot, &account.id, MailState::Polling, "轮询已同步");
                    if let Ok(mut s) = snapshot.lock() {
                        s.replace_messages(&account.id, messages);
                    }
                    notify();
                }
                Err(e) => {
                    set_status(snapshot, &account.id, MailState::Error, e);
                    notify();
                }
            }
        }
    }
    let _ = session.logout();
}

/// 写一个账号状态并通知主线程。
pub fn set_status(
    snapshot: &Arc<Mutex<MailSnapshot>>,
    id: &str,
    state: MailState,
    detail: impl Into<String>,
) {
    if let Ok(mut s) = snapshot.lock() {
        s.statuses.insert(id.to_string(), AccountStatus::new(state, detail));
    }
}

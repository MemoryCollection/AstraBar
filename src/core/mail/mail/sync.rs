use super::*;

/// 设置页点「测试连通」时把对应账号标成测试中。
pub fn mark_testing(snapshot: &Arc<Mutex<MailSnapshot>>, id: &str) {
    set_status(snapshot, id, MailState::Testing, "正在测试连通");
}

/// 重启线程前把停用账号标成「已停用」，避免设置页继续显示旧状态。
pub fn mark_disabled(snapshot: &Arc<Mutex<MailSnapshot>>, accounts: &[MailAccount]) {
    for account in accounts.iter().filter(|a| !a.enabled) {
        set_status(snapshot, &account.id, MailState::Disabled, "账号已停用");
    }
}

/// 点开邮件：本地立即置已读，并把 UID 放进后台回写队列。
pub fn mark_read_locally(
    snapshot: &Arc<Mutex<MailSnapshot>>,
    queue: &MailReadQueue,
    account_id: &str,
    uid: u32,
) {
    if let Ok(mut s) = snapshot.lock() {
        if !s.pending_read.iter().any(|(id, u)| id == account_id && *u == uid) {
            s.pending_read.push((account_id.to_string(), uid));
        }
        for message in &mut s.messages {
            if message.account_id == account_id && message.uid == uid {
                message.unread = false;
            }
        }
    }
    if let Ok(mut q) = queue.lock() {
        if !q.iter().any(|(id, u)| id == account_id && *u == uid) {
            q.push((account_id.to_string(), uid));
        }
    }
    debug_log(&format!("mark-read queued {account_id}:{uid}"));
}

/// 点「标记未读」：本地立即恢复未读，并把 UID 放进后台回写队列。
pub fn mark_unread_locally(
    snapshot: &Arc<Mutex<MailSnapshot>>,
    queue: &MailUnreadQueue,
    account_id: &str,
    uid: u32,
) {
    if let Ok(mut s) = snapshot.lock() {
        if !s.pending_unread.iter().any(|(id, u)| id == account_id && *u == uid) {
            s.pending_unread.push((account_id.to_string(), uid));
        }
        s.pending_read.retain(|(id, u)| !(id == account_id && *u == uid));
        for message in &mut s.messages {
            if message.account_id == account_id && message.uid == uid {
                message.unread = true;
            }
        }
    }
    if let Ok(mut q) = queue.lock() {
        if !q.iter().any(|(id, u)| id == account_id && *u == uid) {
            q.push((account_id.to_string(), uid));
        }
    }
    debug_log(&format!("mark-unread queued {account_id}:{uid}"));
}

/// 后台会话在 IDLE 间隙把队列里的 UID 写成 \Seen；失败保留队列等待下次重试。
pub fn drain_reads<S: Read + Write>(
    session: &mut Session<S>,
    account: &MailAccount,
    queue: &MailReadQueue,
    snapshot: &Arc<Mutex<MailSnapshot>>,
    notify: &MailNotify,
) {
    let pending: Vec<u32> = queue.lock().ok().map(|mut q| {
        let mut mine = Vec::new();
        let mut i = 0;
        while i < q.len() {
            if q[i].0 == account.id {
                mine.push(q.remove(i).1);
            } else {
                i += 1;
            }
        }
        mine
    }).unwrap_or_default();
    if pending.is_empty() {
        return;
    }
    let uid_set = pending.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
    match session.uid_store(&uid_set, "+FLAGS (\\Seen)") {
        Ok(_) => {
            if let Ok(mut s) = snapshot.lock() {
                s.pending_read.retain(|(id, uid)| {
                    !(id == &account.id && pending.contains(uid))
                });
                for message in &mut s.messages {
                    if message.account_id == account.id && pending.contains(&message.uid) {
                        message.unread = false;
                    }
                }
            }
            debug_log(&format!("mark-read stored {}:{}", account.id, uid_set));
            notify();
        }
        Err(e) => {
            // 不把已读请求丢掉；下次 IDLE 间隙重试。
            if let Ok(mut q) = queue.lock() {
                for uid in &pending {
                    q.push((account.id.clone(), *uid));
                }
            }
            debug_log(&format!("mark-read failed {}:{} {e}", account.id, uid_set));
        }
    }
}

/// 后台会话在 IDLE 间隙把队列里的 UID 清掉 \Seen；失败保留队列等待下次重试。
pub fn drain_unreads<S: Read + Write>(
    session: &mut Session<S>,
    account: &MailAccount,
    queue: &MailUnreadQueue,
    snapshot: &Arc<Mutex<MailSnapshot>>,
    notify: &MailNotify,
) {
    let pending: Vec<u32> = queue.lock().ok().map(|mut q| {
        let mut mine = Vec::new();
        let mut i = 0;
        while i < q.len() {
            if q[i].0 == account.id {
                mine.push(q.remove(i).1);
            } else {
                i += 1;
            }
        }
        mine
    }).unwrap_or_default();
    if pending.is_empty() {
        return;
    }
    let uid_set = pending.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(",");
    match session.uid_store(&uid_set, "-FLAGS (\\Seen)") {
        Ok(_) => {
            if let Ok(mut s) = snapshot.lock() {
                s.pending_unread.retain(|(id, uid)| {
                    !(id == &account.id && pending.contains(uid))
                });
                for message in &mut s.messages {
                    if message.account_id == account.id && pending.contains(&message.uid) {
                        message.unread = true;
                    }
                }
            }
            debug_log(&format!("mark-unread stored {}:{}", account.id, uid_set));
            notify();
        }
        Err(e) => {
            if let Ok(mut q) = queue.lock() {
                for uid in &pending {
                    q.push((account.id.clone(), *uid));
                }
            }
            debug_log(&format!("mark-unread failed {}:{} {e}", account.id, uid_set));
        }
    }
}

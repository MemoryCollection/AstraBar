//! 轻量监听专用的取件逻辑：只取「新邮件提示」所需的最小数据。
//! 与 fetch_recent 的区别：不构造完整 MailMessage、不写快照、抓完即丢。
//! 正文只抓一次用于抽验证码；UIDVALIDITY 变化由调用方落盘判断。

use super::*;

/// 一封新邮件的最小提示。watch 进程抽完就通过 IPC 发给主程序，随即丢弃。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewMailHint {
    pub uid: u32,
    pub from: String,
    pub subject: String,
    /// 抽到的验证码；没有则空。
    pub code: String,
    pub validity: String,
    pub unread: bool,
}

/// SELECT 当前邮箱，返回 UIDVALIDITY。
pub fn select_uidvalidity<S: Read + Write>(session: &mut Session<S>, mailbox: &str) -> Result<u32, String> {
    let m = session.select(mailbox).map_err(|e| format!("打开文件夹失败: {e}"))?;
    Ok(m.uid_validity.unwrap_or(0))
}

/// 抓取指定 UID 的最小提示：UID/FLAGS + 头部 + 正文（仅用于抽码）。
/// 用 BODY.PEEK[] 全程不写 \Seen。抽完正文即丢，不缓存。
pub fn fetch_hint<S: Read + Write>(
    session: &mut Session<S>,
    uid: u32,
    account: &MailAccount,
) -> Result<NewMailHint, String> {
    let fetches = session
        .uid_fetch(uid.to_string(), "(UID FLAGS BODY.PEEK[])")
        .map_err(|e| format!("读取邮件失败: {e}"))?;
    let mut out = NewMailHint { uid, ..Default::default() };
    for f in fetches.iter() {
        if f.uid.unwrap_or(0) != uid {
            continue;
        }
        out.unread = !f.flags().iter().any(|flag| matches!(flag, Flag::Seen));
        let raw = f.body().unwrap_or_default();
        // 复用现有解析：从 RFC822 原文抽发件人/主题/正文。
        let msg = parse_message(raw, account, uid, out.unread);
        out.from = msg.sender();
        out.subject = msg.subject.clone();
        let text = format!("{}\n{}", msg.subject, msg.body);
        out.code = extract_code(&text).unwrap_or_default();
        out.validity = extract_validity(&text);
        break;
    }
    Ok(out)
}

/// 按 UID 抓完整一封（mail-app 打开时用）。用 PEEK 不写 \Seen，
/// 由调用方在展示后决定是否回写已读。返回完整 MailMessage，正文现抓现用不缓存。
pub fn fetch_one<S: Read + Write>(
    session: &mut Session<S>,
    uid: u32,
    account: &MailAccount,
) -> Result<Option<MailMessage>, String> {
    let fetches = session
        .uid_fetch(uid.to_string(), "(UID FLAGS BODY.PEEK[])")
        .map_err(|e| format!("读取邮件失败: {e}"))?;
    for f in fetches.iter() {
        if f.uid.unwrap_or(0) == uid {
            let unread = !f.flags().iter().any(|flag| matches!(flag, Flag::Seen));
            let msg = parse_message(f.body().unwrap_or_default(), account, uid, unread);
            return Ok(Some(msg));
        }
    }
    Ok(None)
}

/// 列出最近 limit 个 UID（升序），用于首次基线/重连补扫。
pub fn list_recent_uids<S: Read + Write>(
    session: &mut Session<S>,
    limit: usize,
) -> Result<Vec<u32>, String> {
    let all = session.uid_search("ALL").map_err(|e| format!("搜索邮件失败: {e}"))?;
    let mut uids: Vec<u32> = all.into_iter().collect();
    uids.sort_unstable();
    let take = uids.len().min(limit);
    Ok(uids.into_iter().rev().take(take).collect())
}

/// 与服务端保持 IDLE 的等待封装：返回是否发生了邮箱变化。
/// 复用 imap 的 idle；IDLE 不可用由调用方降级轮询。
pub fn wait_change<S: Read + Write + SetReadTimeout>(
    session: &mut Session<S>,
    timeout: Duration,
) -> Result<bool, String> {
    match session.idle() {
        Ok(mut handle) => {
            handle.set_keepalive(timeout);
            // 保守处理：超时和变化都返回 true，让调用方多扫一次（幂等，state 会去重）。
            match handle.wait_with_timeout(timeout) {
                Ok(_) => Ok(true),
                Err(e) => Err(format!("IDLE 中断: {e}")),
            }
        }
        Err(e) => Err(format!("IDLE 不可用: {e}")),
    }
}

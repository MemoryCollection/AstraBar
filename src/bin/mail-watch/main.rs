#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! 星坞邮箱轻量监听进程。
//! 常驻、无窗口、零 GDI+；只保持 IMAP IDLE 连接，发现新邮件抓最小提示（含验证码）发给主程序弹横幅，
//! 正文抓完即丢，不进任何快照、不缓存。用户点横幅后由主程序按需拉起 mail-app.exe。

mod state;

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use astrabar::core::config::MailAccount;
use astrabar::core::mail::mail::watch::{
    fetch_hint, list_recent_uids, select_uidvalidity, wait_change,
};
use astrabar::core::mail::{connect, NewMailHint};
use astrabar::core::support::data_path;
use astrabar::mail_ipc::{
    post_watch, unix_now, NoticePayload, WatchAccountStatus, WatchMessage, WatchStatusFile,
    IPC_ADDR, IPC_PORT, WATCH_HEARTBEAT_SECS,
};
use imap::Session;
use state::WatchState;

const IDLE_WAIT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_secs(30);
const SCAN_LIMIT: usize = 40;
/// 首次连接失败后的退避起点与上限。
const INITIAL_RETRY_DELAY: Duration = Duration::from_secs(2);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);
/// 长连接即使没报错也定期换新，避免服务端静默丢连接后一直空等。
const RECONNECT_INTERVAL: Duration = Duration::from_secs(30 * 60);

type WatchSession = Session<native_tls::TlsStream<std::net::TcpStream>>;

fn main() {
    let accounts = load_accounts();
    if accounts.is_empty() {
        return;
    }
    let active: Vec<MailAccount> = accounts
        .iter()
        .filter(|a| a.enabled && a.is_ready())
        .cloned()
        .collect();
    let stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Mutex::new(WatchState::load()));
    let status = Arc::new(Mutex::new(WatchStatusFile::load()));

    // 本次启动先覆盖上一次运行留下的状态：心跳没到之前，子进程不能看到旧的“监听中”。
    {
        if let Ok(mut file) = status.lock() {
            file.pid = std::process::id();
            file.updated_at = unix_now();
            file.accounts.clear();
            for account in &accounts {
                let (state, detail) = if !account.enabled {
                    ("disabled", "已停用")
                } else if !account.is_ready() {
                    ("error", "配置不完整，未启动监听")
                } else {
                    ("connecting", "正在连接")
                };
                file.accounts.insert(
                    account.id.clone(),
                    WatchAccountStatus {
                        state: state.into(),
                        detail: detail.into(),
                        ..Default::default()
                    },
                );
            }
            file.save();
        }
    }

    // 心跳线程：状态文件是子进程判断“是否真的在监听”的唯一依据。
    {
        let status = status.clone();
        let stop = stop.clone();
        let _ = std::thread::Builder::new()
            .name("watch-status-heartbeat".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    sleep_or_stop(Duration::from_secs(WATCH_HEARTBEAT_SECS), &stop);
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut file) = status.lock() {
                        file.updated_at = unix_now();
                        file.save();
                    }
                }
                // 退出即作废，避免子进程在进程死后还显示监听中。
                if let Ok(mut file) = status.lock() {
                    file.updated_at = 0;
                    file.save();
                }
            });
    }

    // 守护线程：主程序 IPC 端口消失即退出（主程序关闭后 watch 不自留）。
    {
        let stop = stop.clone();
        let _ = std::thread::Builder::new().name("watch-parent-guard".into()).spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(3));
                if std::net::TcpStream::connect((IPC_ADDR, IPC_PORT)).is_err() {
                    stop.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });
    }

    for account in active {
        let stop = stop.clone();
        let state = state.clone();
        let status = status.clone();
        let name = format!("watch-{}", account.id);
        let _ = std::thread::Builder::new().name(name).spawn(move || {
            run_account(account, stop, state, status);
        });
    }

    // 常驻：进程随主程序退出或被主程序 kill。这里只阻塞主线程。
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }

    if let Ok(s) = state.lock() {
        s.save();
    };
}

fn load_accounts() -> Vec<MailAccount> {
    let path = data_path("mail-accounts.json");
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    serde_json::from_str(&text).unwrap_or_default()
}

/// 可被停止标记打断的等待：进程退出时不必等满重连/轮询间隔。
fn sleep_or_stop(duration: Duration, stop: &AtomicBool) {
    const STEP: Duration = Duration::from_millis(250);
    let mut left = duration;
    while left > Duration::ZERO && !stop.load(Ordering::Relaxed) {
        let slice = left.min(STEP);
        std::thread::sleep(slice);
        left = left.saturating_sub(slice);
    }
}

fn next_delay(delay: Duration) -> Duration {
    (delay * 2u32).min(MAX_RETRY_DELAY)
}

/// 把真实运行状态写进共用状态文件；last_uid=None 表示保留原值。
fn update_status(
    status: &Arc<Mutex<WatchStatusFile>>,
    account_id: &str,
    state: &'static str,
    detail: impl Into<String>,
    last_uid: Option<u32>,
) {
    let Ok(mut file) = status.lock() else { return };
    let entry = file.accounts.entry(account_id.to_string()).or_default();
    entry.state = state.to_string();
    entry.detail = detail.into();
    if let Some(uid) = last_uid {
        entry.last_uid = uid;
    }
    file.updated_at = unix_now();
    file.save();
}

fn set_runtime_status(
    status: &Arc<Mutex<WatchStatusFile>>,
    account_id: &str,
    idle_ok: bool,
    last_uid: Option<u32>,
) {
    if idle_ok {
        update_status(status, account_id, "idle", "IDLE 监听中", last_uid);
    } else {
        update_status(status, account_id, "polling", "轮询中", last_uid);
    }
}

/// 连接失败不再让账号线程退出：按指数退避重试，直到成功或收到停止标记。
fn connect_with_retry(
    account: &MailAccount,
    stop: &Arc<AtomicBool>,
    retry_delay: &mut Duration,
    status: &Arc<Mutex<WatchStatusFile>>,
) -> Option<WatchSession> {
    loop {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match connect_secure(account) {
            Ok(session) => {
                *retry_delay = INITIAL_RETRY_DELAY;
                return Some(session);
            }
            Err(e) => {
                let detail = format!("连接失败，{} 秒后重试: {e}", retry_delay.as_secs());
                eprintln!("[watch] {} {detail}", account.id);
                update_status(status, &account.id, "error", detail, None);
                sleep_or_stop(*retry_delay, stop);
                *retry_delay = next_delay(*retry_delay);
            }
        }
    }
}

/// 旧会话直接丢弃：IDLE 结束会清掉读超时，坏连接上 LOGOUT 可能卡住进程退出。
fn replace_session(
    account: &MailAccount,
    stop: &Arc<AtomicBool>,
    session: &mut WatchSession,
    retry_delay: &mut Duration,
    connected_at: &mut Instant,
    status: &Arc<Mutex<WatchStatusFile>>,
) -> bool {
    match connect_with_retry(account, stop, retry_delay, status) {
        Some(next) => {
            *session = next;
            *connected_at = Instant::now();
            true
        }
        None => false,
    }
}

fn reconnect_after_error(
    account: &MailAccount,
    stop: &Arc<AtomicBool>,
    session: &mut WatchSession,
    retry_delay: &mut Duration,
    connected_at: &mut Instant,
    status: &Arc<Mutex<WatchStatusFile>>,
) -> bool {
    sleep_or_stop(*retry_delay, stop);
    *retry_delay = next_delay(*retry_delay);
    replace_session(account, stop, session, retry_delay, connected_at, status)
}

fn run_account(
    account: MailAccount,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<WatchState>>,
    status: Arc<Mutex<WatchStatusFile>>,
) {
    let mut retry_delay = INITIAL_RETRY_DELAY;
    let mut session = match connect_with_retry(&account, &stop, &mut retry_delay, &status) {
        Some(session) => session,
        None => return,
    };
    let mut connected_at = Instant::now();
    let mut idle_ok = true;
    set_runtime_status(&status, &account.id, idle_ok, None);

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if connected_at.elapsed() >= RECONNECT_INTERVAL {
            if !replace_session(
                &account, &stop, &mut session, &mut retry_delay, &mut connected_at, &status,
            ) {
                break;
            }
            set_runtime_status(&status, &account.id, idle_ok, None);
        }

        match scan(&mut session, &account, &state) {
            Ok(changed) => {
                let last_uid = state.lock().ok().map(|s| s.mark(&account.id).last_uid);
                set_runtime_status(&status, &account.id, idle_ok, last_uid);
                if changed {
                    // 变化已处理，继续等下一次；IMAP 变化频繁时避免空转。
                    continue;
                }
            }
            Err(e) => {
                eprintln!("[watch] {} 扫描失败，重连中: {e}", account.id);
                update_status(&status, &account.id, "error", format!("扫描失败，重连中: {e}"), None);
                if !reconnect_after_error(
                    &account, &stop, &mut session, &mut retry_delay, &mut connected_at, &status,
                ) {
                    break;
                }
                set_runtime_status(&status, &account.id, idle_ok, None);
                continue;
            }
        }

        if idle_ok {
            if let Err(e) = wait_change(&mut session, IDLE_WAIT) {
                if e.contains("IDLE 不可用") {
                    idle_ok = false;
                    eprintln!("[watch] {} {e}，改用 {} 秒轮询", account.id, POLL_INTERVAL.as_secs());
                    update_status(
                        &status,
                        &account.id,
                        "polling",
                        format!("IDLE 不可用，{} 秒轮询", POLL_INTERVAL.as_secs()),
                        None,
                    );
                } else {
                    eprintln!("[watch] {} IDLE 中断，重连中: {e}", account.id);
                    update_status(&status, &account.id, "error", format!("IDLE 中断，重连中: {e}"), None);
                    if !reconnect_after_error(
                        &account, &stop, &mut session, &mut retry_delay, &mut connected_at, &status,
                    ) {
                        break;
                    }
                    set_runtime_status(&status, &account.id, idle_ok, None);
                    continue;
                }
            }
        }
        if !idle_ok {
            sleep_or_stop(POLL_INTERVAL, &stop);
        }
    }
    // 退出时只 Drop 会话，理由同 replace_session。
}

/// SSL(993) 与 STARTTLS(143) 统一由 core 的 connect 处理，都是加密连接。
fn connect_secure(account: &MailAccount) -> Result<WatchSession, String> {
    if !account.imap_ssl && account.imap_port == 993 {
        return Err("993 应配 SSL/TLS，STARTTLS 用 143".into());
    }
    connect(account)
}

/// 扫描一次：取 UIDVALIDITY + 新 UID，逐个抓提示并发 IPC。
/// 返回是否处理了变化（用于避免 IDLE 空转）。
fn scan<S: Read + Write>(
    session: &mut Session<S>,
    account: &MailAccount,
    state: &Arc<Mutex<WatchState>>,
) -> Result<bool, String> {
    let validity = select_uidvalidity(session, &account.mailbox)?;
    let uids = list_recent_uids(session, SCAN_LIMIT)?;
    if uids.is_empty() {
        return Ok(false);
    }

    let mut any = false;
    // 先在本地状态里过一遍，挑出真正的新 UID，避免对每封历史邮件都发 FETCH。
    let candidates: Vec<u32> = {
        let st = state.lock().map_err(|e| e.to_string())?;
        uids.iter()
            .copied()
            .filter(|uid| {
                let m = st.mark(&account.id);
                // 未基线或 UIDVALIDITY 变化时，consume 会建基线不弹；这里仍让它跑一次以建立基线。
                !m.baselined || m.uidvalidity != validity || *uid > m.last_uid
            })
            .collect()
    };

    // 按 UID 升序处理，保证验证码按时间顺序弹出。
    let mut sorted = candidates;
    sorted.sort_unstable();
    for uid in sorted {
        let hint: NewMailHint = fetch_hint(session, uid, account)?;
        let should_notify = {
            let mut st = state.lock().map_err(|e| e.to_string())?;
            st.consume(&account.id, validity, uid)
        };
        if should_notify {
            emit_notice(account, &hint);
            any = true;
        }
    }

    // 未读数是轻量查询，直接按状态里的 last_uid 粗算；精确未读由 mail-app 自行统计。
    if any {
        if let Ok(st) = state.lock() {
            let mark = st.mark(&account.id);
            let unread = uids.iter().filter(|uid| **uid > mark.last_uid).count();
            let _ = post_watch(WatchMessage::Unread {
                account_id: account.id.clone(),
                count: unread,
            });
        }
    }

    if any {
        state.lock().map_err(|e| e.to_string())?.save();
    }
    Ok(any)
}

fn emit_notice(account: &MailAccount, hint: &NewMailHint) {
    let code = hint.code.trim();
    let (title, line) = if !code.is_empty() {
        (code.to_string(), format!("{} · {}", account.display_name(), hint.subject))
    } else {
        (hint.from.clone(), hint.subject.clone())
    };
    let payload = NoticePayload {
        id: format!("{}:{}", account.id, hint.uid),
        title,
        line,
        footer: "点击打开邮箱".into(),
        account_id: account.id.clone(),
        uid: hint.uid,
        accent: if code.is_empty() { 0 } else { 0xFF_FFC857 },
    };
    let _ = post_watch(WatchMessage::Notice(payload));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_delay_doubles_until_cap() {
        assert_eq!(next_delay(INITIAL_RETRY_DELAY), Duration::from_secs(4));
        assert_eq!(next_delay(MAX_RETRY_DELAY), MAX_RETRY_DELAY);
    }

    #[test]
    fn sleep_or_stop_returns_immediately_when_stopped() {
        let stop = AtomicBool::new(true);
        let start = Instant::now();
        sleep_or_stop(Duration::from_secs(5), &stop);
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! 星坞邮箱轻量监听进程。
//! 常驻、无窗口、零 GDI+；只保持 IMAP IDLE 连接，发现新邮件抓最小提示（含验证码）发给主程序弹横幅，
//! 正文抓完即丢，不进任何快照、不缓存。用户点横幅后由主程序按需拉起 mail-app.exe。

mod state;

use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use astrabar::core::config::MailAccount;
use astrabar::core::mail::mail::watch::{
    fetch_hint, list_recent_uids, select_uidvalidity, wait_change,
};
use astrabar::core::mail::{connect, NewMailHint};
use astrabar::core::support::data_path;
use astrabar::mail_ipc::{post_watch, NoticePayload, WatchMessage, IPC_ADDR, IPC_PORT};
use imap::Session;
use state::WatchState;

const IDLE_WAIT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const SCAN_LIMIT: usize = 40;

fn main() {
    let accounts = load_accounts();
    if accounts.is_empty() {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Mutex::new(WatchState::load()));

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

    for account in accounts.into_iter().filter(|a| a.enabled && a.is_ready()) {
        let stop = stop.clone();
        let state = state.clone();
        let name = format!("watch-{}", account.id);
        let _ = std::thread::Builder::new().name(name).spawn(move || {
            run_account(account, stop, state);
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

fn run_account(account: MailAccount, stop: Arc<AtomicBool>, state: Arc<Mutex<WatchState>>) {
    let session = match connect_secure(&account) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[watch] {} 连接失败: {e}", account.id);
            return;
        }
    };
    let mut session = session;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match scan(&mut session, &account, &state) {
            Ok(changed) => {
                if changed {
                    // 变化已处理，继续等下一次；IMAP 变化频繁时避免空转。
                    continue;
                }
            }
            Err(e) => {
                eprintln!("[watch] {} 扫描失败: {e}", account.id);
                // 连接可能已坏，重连。
                std::thread::sleep(CONNECT_TIMEOUT.min(Duration::from_secs(2)));
                match connect_secure(&account) {
                    Ok(s) => session = s,
                    Err(_) => continue,
                }
            }
        }

        if wait_change(&mut session, IDLE_WAIT).is_err() {
            // IDLE 不可用或中断：降级为轮询。
            std::thread::sleep(POLL_INTERVAL);
        }
    }
    let _ = session.logout();
}

/// SSL(993) 与 STARTTLS(143) 统一由 core 的 connect 处理，都是加密连接。
fn connect_secure(account: &MailAccount) -> Result<Session<native_tls::TlsStream<std::net::TcpStream>>, String> {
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

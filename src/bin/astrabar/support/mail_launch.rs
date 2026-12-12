//! 邮箱跨进程接入：起 IPC 监听、拉起 mail-app.exe、watch 进程的启停。
//! 主程序只保留横幅；邮件正文/IMAP/凭据都在独立进程里。

use super::*;
use std::path::PathBuf;

use astrabar::mail_ipc::{
    open_arguments, NoticePayload, WatchMessage, Envelope, start_server, IpcStop,
};

/// 兄弟 exe 路径：优先主程序同目录（部署态），开发期回退到各子 crate 的 target/release。
fn sibling_exe(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let candidate = dir.join(name);
    if candidate.exists() {
        return Some(candidate);
    }
    // 开发期：mail-app 是独立 workspace，产物在 mail-app/target/release；
    // watch/guard 已并入根 crate，产物在根 target。
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent()?.to_path_buf();
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    let dev_app = root.join("mail-app").join("target").join(profile).join(name);
    if dev_app.exists() {
        return Some(dev_app);
    }
    let dev = root.join("target").join(profile).join(name);
    dev.exists().then_some(dev)
}

/// 点横幅：唤起 mail-app.exe 并定位到账号/UID。
pub fn open_mail_app(account_id: &str, uid: u32) {
    let Some(exe) = sibling_exe("astrabar-mail-app.exe") else {
        diag::log("mail", "mail-app.exe 不存在，无法打开邮件");
        return;
    };
    let args = open_arguments(account_id, uid);
    let params = format!("{} {} {}", args[0], args[1], args[2]);
    shell_open(&exe.to_string_lossy(), Some(&params));
}

/// 点胶囊邮箱芯片：没有具体邮件，只拉起邮箱窗口（由 mail-app 显示引导）。
pub fn open_mail_app_hint() {
    let Some(exe) = sibling_exe("astrabar-mail-app.exe") else {
        diag::log("mail", "mail-app.exe 不存在，无法打开邮箱");
        return;
    };
    shell_open(&exe.to_string_lossy(), None);
}

/// watch 消息 → 主程序 UiEvent 的桥接句柄。
pub struct MailBridge {
    pub ipc_stop: IpcStop,
}

impl MailBridge {
    /// 启动 IPC 监听 + 拉起 watch 进程。返回句柄供退出时停止。
    pub fn start(tx: mpsc::Sender<crate::UiEvent>) -> Option<Self> {
        // 只在启用了邮箱模块时监听，避免无谓进程与端口占用。
        if !crate::support::load_modules().contains(&crate::CapsuleModule::Mail) {
            return None;
        }
        let ipc_tx = tx.clone();
        let stop = match start_server(move |env| {
            let event = match env {
                Envelope::Watch(WatchMessage::Notice(p)) => Some(crate::UiEvent::Notice(notice_from(p))),
                Envelope::Watch(WatchMessage::Unread { count, .. }) => {
                    Some(crate::UiEvent::MailUnread(count))
                }
                Envelope::Watch(WatchMessage::Status { .. }) => None,
                Envelope::Watch(WatchMessage::Ready { .. }) => None,
                Envelope::App(_) => None,
            };
            if let Some(e) = event {
                let _ = ipc_tx.send(e);
            }
        }) {
            Ok(s) => s,
            Err(e) => {
                diag::log("mail", format!("IPC 监听启动失败: {e}"));
                return None;
            }
        };

        spawn_watch();
        Some(Self { ipc_stop: stop })
    }

    pub fn stop(&self) {
        self.ipc_stop.stop();
    }
}

fn notice_from(p: NoticePayload) -> crate::banner::Notice {
    let action = crate::banner::NoticeAction::Mail {
        account_id: p.account_id,
        uid: p.uid,
    };
    let mut n = crate::banner::Notice::new(p.id, crate::banner::NoticeIcon::Mail, p.accent, p.title);
    if !p.line.is_empty() {
        n = n.line(p.line);
    }
    n.footer(p.footer).action(action)
}

fn spawn_watch() {
    let Some(exe) = sibling_exe("astrabar-mail-watch.exe") else {
        diag::log("mail", "mail-watch.exe 不存在");
        return;
    };
    // 用 CREATE_NO_WINDOW，避免控制台一闪；watch 无窗口，不抢占焦点。
    use windows::Win32::System::Threading::{
        CreateProcessW, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW,
    };
    let mut cmd: Vec<u16> = format!("\"{}\"\0", exe.to_string_lossy()).encode_utf16().collect();
    let mut si = STARTUPINFOW::default();
    let mut pi = PROCESS_INFORMATION::default();
    let ok = unsafe {
        CreateProcessW(
            None,
            Some(windows::core::PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_NO_WINDOW,
            None,
            None,
            &si,
            &mut pi,
        )
    };
    if ok.is_ok() {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(pi.hThread);
            let _ = windows::Win32::Foundation::CloseHandle(pi.hProcess);
        }
    }
}

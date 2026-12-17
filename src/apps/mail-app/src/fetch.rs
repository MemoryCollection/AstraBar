//! 邮箱窗口的数据层：账号、历史列表、单封邮件、已读状态、翻译。
//! 正文只在窗口存活期间驻留；进程退出即释放。凭据从 data/mail-accounts.json 读。

use astrabar::core::config::MailAccount;
use astrabar::core::mail::mail::watch::select_uidvalidity;
use astrabar::core::mail::{connect, fetch_since, set_seen, MailMessage};
use astrabar::core::support::{data_path, source_data_path};
use astrabar::core::translate::{translate, TranslateConfig};
use astrabar::mail_ipc::WatchStatusFile;

/// 默认只拉最近 3 天；点「加载更多」才扩大范围。
pub const DEFAULT_DAYS: i64 = 3;
/// 单次抓取上限，防止单次请求过大。
const PAGE_LIMIT: usize = 300;

/// 打开邮件后需要异步回写服务器的任务；UI 线程只负责投递，不阻塞渲染。
#[derive(Clone)]
pub struct ReadSyncJob {
    pub account: MailAccount,
    pub uid: u32,
}

/// 翻译任务：UI 线程只组装，网络请求交给 blocking 线程，长邮件不卡渲染。
#[derive(Clone)]
pub struct TranslateJob {
    pub source: String,
    pub from: String,
    pub to: String,
    pub cfg: TranslateConfig,
}

/// 邮箱窗口的全部可变状态。Dioxus 用 Signal<MailStore> 驱动重新渲染。
#[derive(Clone, Default)]
pub struct MailStore {
    pub accounts: Vec<MailAccount>,
    pub account_id: String,
    pub messages: Vec<MailMessage>,
    pub selected_uid: Option<u32>,
    /// 当前拉取范围（天）。默认 3 天，手动扩大。
    pub days: i64,
    /// 列表只显示未读邮件（手动开启，不影响已拉取范围）。
    pub unread_only: bool,
    pub status: String,
    /// watch 进程写出的真实监听状态；进程退出后心跳过期，不能显示成“监听中”。
    pub watch_status: WatchStatusFile,
    pub error: String,
    pub translated: String,
    /// 译文是否占据正文位置；关掉后仍可看原文。
    pub show_translation: bool,
    pub translate_status: String,
    /// 复制验证码的结果反馈；WebView 内静默失败时用户也能看到。
    pub copy_status: String,
    /// UI 挂载/点击时取走并投递到后台线程的已读同步任务。
    pub pending_sync: Option<ReadSyncJob>,
    /// 点击翻译时投递到后台线程的翻译任务。
    pub pending_translate: Option<TranslateJob>,
}

impl MailStore {
    pub fn err_msg(msg: impl Into<String>) -> Self {
        Self {
            error: msg.into(),
            days: DEFAULT_DAYS,
            watch_status: WatchStatusFile::load(),
            ..Default::default()
        }
    }

    pub fn ok(&self) -> bool {
        self.error.is_empty()
    }

    /// UI 定时调用：重读 watch 心跳文件，心跳过期时状态会自动变成“监听未运行”。
    pub fn refresh_watch_status(&mut self) {
        self.watch_status = WatchStatusFile::load();
    }

    pub fn account(&self) -> Option<&MailAccount> {
        self.accounts.iter().find(|a| a.id == self.account_id)
    }

    pub fn selected(&self) -> Option<&MailMessage> {
        let uid = self.selected_uid?;
        self.messages.iter().find(|m| m.uid == uid)
    }

    pub fn unread_count(&self) -> usize {
        self.messages.iter().filter(|m| m.unread).count()
    }

    /// 当前筛选条件下应显示的邮件。
    pub fn visible_messages(&self) -> impl Iterator<Item = &MailMessage> {
        self.messages
            .iter()
            .filter(move |m| !self.unread_only || m.unread)
    }

    /// 切换「仅看未读」，并保证当前选中项仍然可见。
    pub fn toggle_unread_filter(&mut self) {
        self.unread_only = !self.unread_only;
        self.ensure_selection_visible();
    }

    /// 筛选或已读状态变化后，把选中项收敛到可见列表。
    fn ensure_selection_visible(&mut self) {
        let visible = self.visible_messages().map(|m| m.uid).collect::<Vec<_>>();
        if self.selected_uid.is_some() && visible.contains(&self.selected_uid.unwrap()) {
            return;
        }
        self.selected_uid = visible.first().copied();
    }

    /// 启动入口（纯拉取，不改服务端状态）：按账号 id + UID 定位；无参数时取第一个启用账号的最新邮件。
    pub fn load(account_id: Option<&str>, uid: Option<u32>) -> Self {
        let accounts: Vec<MailAccount> = load_accounts()
            .into_iter()
            .filter(|a| a.enabled && a.is_ready())
            .collect();
        if accounts.is_empty() {
            return Self::err_msg("没有可用的邮箱账号，请先在设置里添加账号");
        }
        let chosen_id = account_id
            .and_then(|id| accounts.iter().find(|a| a.id == id))
            .or_else(|| accounts.first())
            .map(|a| a.id.clone())
            .expect("accounts 非空");
        let mut store = Self {
            accounts,
            account_id: chosen_id,
            days: DEFAULT_DAYS,
            watch_status: WatchStatusFile::load(),
            ..Default::default()
        };
        store.reload(Some(DEFAULT_DAYS));
        if store.ok() {
            if let Some(uid) = uid {
                if store.messages.iter().any(|m| m.uid == uid) {
                    store.selected_uid = Some(uid);
                }
            }
            if store.selected_uid.is_none() {
                store.selected_uid = store.messages.first().map(|m| m.uid);
            }
        }
        store
    }

    /// 窗口启动入口：在 load 基础上把默认/定位到的邮件当作「已打开」处理。
    pub fn opened(account_id: Option<&str>, uid: Option<u32>) -> Self {
        let mut store = Self::load(account_id, uid);
        if let Some(uid) = store.selected_uid {
            store.open_message(uid);
        }
        store
    }

    /// 打开一封邮件：先切过去并乐观清除本地未读标记，不等待网络。
    /// 返回需要后台回写服务器的任务（如有），由 UI 投递到线程池。
    pub fn open_message(&mut self, uid: u32) {
        let was_unread = self
            .messages
            .iter()
            .find(|m| m.uid == uid)
            .map(|m| m.unread)
            .unwrap_or(false);
        self.selected_uid = Some(uid);
        // 译文跟随邮件：换邮件就作废，避免旧译文串到新邮件上。
        self.translated.clear();
        self.show_translation = false;
        self.translate_status.clear();
        self.copy_status.clear();
        self.pending_translate = None;
        if !was_unread {
            return;
        }
        if let Some(message) = self.messages.iter_mut().find(|m| m.uid == uid) {
            message.unread = false;
        }
        self.status = "正在同步已读状态…".into();
        self.pending_sync = self.account().cloned().map(|account| ReadSyncJob { account, uid });
    }

    /// 后台同步完成：成功只更新状态；失败回滚本地未读标记并提示。
    pub fn finish_read_sync(&mut self, uid: u32, result: Result<(), String>) {
        match result {
            Ok(()) => self.status = "已同步已读状态".into(),
            Err(e) => {
                if let Some(message) = self.messages.iter_mut().find(|m| m.uid == uid) {
                    message.unread = true;
                }
                self.status = format!("已读状态同步失败：{e}");
            }
        }
    }

    /// 重新拉取当前账号的历史邮件。days=None 沿用当前范围。
    pub fn reload(&mut self, days: Option<i64>) {
        if let Some(days) = days {
            self.days = days.max(1);
        }
        let Some(account) = self.account().cloned() else {
            self.error = "找不到当前账号".into();
            return;
        };
        self.status = "正在拉取邮件…".into();
        self.error.clear();
        self.translated.clear();
        self.show_translation = false;
        self.translate_status.clear();
        self.copy_status.clear();
        self.pending_translate = None;

        let result = (|| -> Result<Vec<MailMessage>, String> {
            let mut session = connect(&account)
                .map_err(|e| format!("连接 {} 失败: {e}", account.display_name()))?;
            let _ = select_uidvalidity(&mut session, &account.mailbox);
            let messages = fetch_since(&mut session, &account, self.days, PAGE_LIMIT)?;
            let _ = session.logout();
            Ok(messages)
        })();

        match result {
            Ok(messages) => {
                let keep = self.selected_uid.filter(|uid| messages.iter().any(|m| m.uid == *uid));
                self.selected_uid = keep.or_else(|| messages.first().map(|m| m.uid));
                self.messages = messages;
                self.ensure_selection_visible();
                self.status = format!("已拉取最近 {} 天 · {} 封", self.days, self.messages.len());
            }
            Err(e) => {
                self.error = e;
                self.status.clear();
            }
        }
    }

    /// 切换账号后重新拉取。
    pub fn switch_account(&mut self, account_id: String) {
        if self.account_id == account_id {
            return;
        }
        self.account_id = account_id;
        self.selected_uid = None;
        self.days = DEFAULT_DAYS;
        self.reload(Some(DEFAULT_DAYS));
    }

    /// 手动扩大拉取范围：3 → 7 → 30 天。
    pub fn load_more(&mut self) {
        let next = match self.days {
            0..=3 => 7,
            4..=7 => 30,
            _ => self.days,
        };
        if next != self.days {
            self.reload(Some(next));
        }
    }

    /// 手动回写 \Seen（按钮走同步路径，用户点完立刻看到结果）。
    pub fn set_read_state(&mut self, uid: u32, read: bool) {
        let Some(account) = self.account().cloned() else { return };
        let result = mark_seen_remote(&account, uid, read);
        match result {
            Ok(()) => {
                if let Some(message) = self.messages.iter_mut().find(|m| m.uid == uid) {
                    message.unread = !read;
                }
                // 仅未读模式下标已读会让当前邮件从列表消失，自动选中下一封未读。
                if !read {
                    self.selected_uid = Some(uid);
                }
                self.ensure_selection_visible();
                self.status = if read { "已标记为已读" } else { "已标记为未读" }.into();
            }
            Err(e) => self.status = e,
        }
    }

    /// 准备当前邮件的翻译任务；真正的网络请求由 UI 投递到 blocking 线程。
    pub fn translate_selected(&mut self) {
        if self.translate_status == "翻译中…" {
            return;
        }
        let Some(message) = self.selected().cloned() else {
            self.translate_status = "请先选择一封邮件".into();
            return;
        };
        let cfg = match TranslateConfig::load() {
            Ok(cfg) => cfg,
            Err(e) => {
                self.translate_status = format!("翻译不可用：{e}");
                return;
            }
        };
        let source = format!("{}\n{}", message.subject, message.body);
        let (from, to) = if chinese_ratio(&source) > 0.12 {
            ("auto", "en")
        } else {
            ("auto", "zh")
        };
        self.translated.clear();
        self.translate_status = "翻译中…".into();
        self.pending_translate = Some(TranslateJob {
            source,
            from: from.into(),
            to: to.into(),
            cfg,
        });
    }

    /// 后台翻译完成：只在这里写 UI 状态，成功后直接用译文替换正文显示。
    pub fn finish_translate(&mut self, to: &str, result: Result<String, String>) {
        match result {
            Ok(text) => {
                self.translate_status = if text.is_empty() {
                    "没有可翻译的内容".into()
                } else {
                    format!("已翻译为{}", if to == "zh" { "中文" } else { "英文" })
                };
                self.translated = text;
                self.show_translation = !self.translated.is_empty();
            }
            Err(e) => {
                self.translated.clear();
                self.show_translation = false;
                self.translate_status = e;
            }
        }
    }

    /// 在译文与原文之间切换；没有译文时不改变状态。
    pub fn toggle_translation_view(&mut self) {
        if !self.translated.is_empty() {
            self.show_translation = !self.show_translation;
        }
    }

    /// 直接写系统剪贴板：WebView 的 Clipboard API 在异步回调里会被静默拒绝。
    pub fn copy_code(&mut self, code: &str) {
        self.copy_status = match astrabar::core::clipboard::set_text(code) {
            Ok(()) => "已复制".into(),
            Err(e) => format!("复制失败：{e}"),
        };
    }
}

/// 后台线程用的纯网络操作：按 UTF-8 边界分块，逐块翻译后按原顺序拼接。
pub(crate) fn translate_text(job: TranslateJob) -> Result<String, String> {
    let mut pieces = Vec::new();
    for chunk in chunk_utf8(&job.source, 5000) {
        pieces.push(translate(&chunk, &job.from, &job.to, &job.cfg)?);
    }
    Ok(pieces.join("\n"))
}

/// 后台线程用的纯网络操作：不碰 UI 状态。
pub(crate) fn mark_seen_remote(account: &MailAccount, uid: u32, read: bool) -> Result<(), String> {
    let mut session = connect(account)
        .map_err(|e| format!("连接 {} 失败: {e}", account.display_name()))?;
    let _ = select_uidvalidity(&mut session, &account.mailbox);
    set_seen(&mut session, uid, read)?;
    let _ = session.logout();
    Ok(())
}

fn load_accounts() -> Vec<MailAccount> {
    let path = data_path("mail-accounts.json");
    let text = std::fs::read_to_string(&path).or_else(|_| {
        // 开发期 exe 在 target/ 下，没有同目录 data；回退到源码根。
        match source_data_path("mail-accounts.json") {
            Some(source) => std::fs::read_to_string(source),
            None => std::fs::read_to_string(&path),
        }
    });
    let Ok(text) = text else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn chinese_ratio(text: &str) -> f32 {
    let total = text.chars().filter(|c| !c.is_whitespace()).count().max(1);
    let chinese = text
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .count();
    chinese as f32 / total as f32
}

/// 按 UTF-8 字节切块，不切断字符；百度通用翻译单块上限 6000 字节，这里留余量。
fn chunk_utf8(text: &str, max_bytes: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    for ch in text.chars() {
        if !buf.is_empty() && buf.len() + ch.len_utf8() > max_bytes {
            out.push(std::mem::take(&mut buf));
        }
        buf.push(ch);
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(uid: u32, unread: bool) -> MailMessage {
        MailMessage {
            account_id: "a".into(),
            account_label: "A".into(),
            uid,
            from_name: "sender".into(),
            from_addr: "sender@example.com".into(),
            subject: "subject".into(),
            preview: "preview".into(),
            body: "body".into(),
            date: "12:00".into(),
            code: None,
            validity: String::new(),
            label: "收件箱".into(),
            unread,
        }
    }

    #[test]
    fn unread_filter_hides_read_mail_and_moves_selection() {
        let mut store = MailStore {
            messages: vec![sample(1, false), sample(2, true), sample(3, true)],
            selected_uid: Some(1),
            ..Default::default()
        };
        assert_eq!(store.visible_messages().count(), 3);
        store.toggle_unread_filter();
        assert!(store.unread_only);
        assert_eq!(store.visible_messages().count(), 2);
        assert_eq!(store.selected_uid, Some(2));

        store.messages[1].unread = false;
        store.ensure_selection_visible();
        assert_eq!(store.selected_uid, Some(3));
        store.toggle_unread_filter();
        assert!(!store.unread_only);
        assert_eq!(store.visible_messages().count(), 3);
    }

    #[test]
    fn chunk_utf8_never_splits_chinese() {
        let parts = chunk_utf8("你好世界abc中文", 7);
        assert_eq!(parts.concat(), "你好世界abc中文");
        assert!(parts.iter().all(|p| p.len() <= 9));
    }

    /// 真机探针：ASTRABAR_MAIL_LIVE=1 时验证「打开即已读」并回写服务器。
    /// 会把最近 3 天的第一封未读邮件标为已读，仅用于受控验证。
    #[test]
    fn live_open_marks_read_and_syncs() {
        if std::env::var_os("ASTRABAR_MAIL_LIVE").is_none() {
            return;
        }
        let mut store = MailStore::load(None, None);
        assert!(store.ok(), "拉取失败：{}", store.error);
        let Some(uid) = store.messages.iter().find(|m| m.unread).map(|m| m.uid) else {
            println!("最近 3 天没有未读邮件，跳过");
            return;
        };
        store.open_message(uid);
        assert_eq!(store.selected_uid, Some(uid));
        assert!(
            !store.messages.iter().find(|m| m.uid == uid).unwrap().unread,
            "打开后本地未读标记未清除"
        );
        // UI 会取走 pending_sync 丢后台；这里同步执行同一任务验证回写。
        let job = store.pending_sync.take().expect("未读邮件应产生同步任务");
        mark_seen_remote(&job.account, job.uid, true).expect("服务器回写失败");
        // 重新拉取，确认服务器 \Seen 已同步。
        store.reload(None);
        assert!(store.ok(), "二次拉取失败：{}", store.error);
        let synced = store.messages.iter().find(|m| m.uid == uid).unwrap();
        assert!(!synced.unread, "服务器未同步已读状态");
    }

    /// 真机探针：ASTRABAR_MAIL_LIVE=1 时验证默认只拉 3 天历史。
    #[test]
    fn live_history_defaults_to_three_days() {
        if std::env::var_os("ASTRABAR_MAIL_LIVE").is_none() {
            return;
        }
        let store = MailStore::load(None, None);
        assert!(store.ok(), "拉取失败：{}", store.error);
        assert_eq!(store.days, DEFAULT_DAYS);
        assert!(!store.messages.is_empty(), "最近 3 天应有邮件");
        assert!(store.selected_uid.is_some());
    }
}

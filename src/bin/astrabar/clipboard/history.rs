use super::*;

/// 连续 Ctrl+C 时把多次全量 JSON 写盘合并成一次。
/// 写盘由「首次变更立即写 + 窗口内合并 + 退出 flush」三段组成。
const SAVE_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(800);

/// 历史本体。poll 由 UI 的 200ms 定时器驱动；只在序号变化时读剪贴板。
pub struct History {
    pub entries: Vec<Entry>,
    pub path: std::path::PathBuf,
    pub last_seq: u32,
    pub seq_ready: bool,
    /// 有未落盘的变更。
    dirty: bool,
    /// 上次真正写盘的时间；None 表示还没写过。
    last_write: Option<std::time::Instant>,
}

impl History {
    pub fn load() -> Self {
        let path = crate::support::config_path_for("clipboard.json");
        let mut entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<Entry>>(&text).ok())
            .unwrap_or_default();
        entries.retain(|e| !e.text.trim().is_empty());
        entries.truncate(MAX_ITEMS);
        Self {
            entries,
            path,
            last_seq: 0,
            seq_ready: false,
            dirty: false,
            last_write: None,
        }
    }

    /// 标记有变更；首次立即写盘，之后 800ms 内的连续变更合并到下次 flush。
    pub fn save(&mut self) {
        self.dirty = true;
        let due = self
            .last_write
            .map(|t| t.elapsed() >= SAVE_DEBOUNCE)
            .unwrap_or(true);
        if due {
            self.flush();
        }
    }

    /// 强制落盘（退出、窗口关闭时调用）。无变更时零 I/O。
    pub fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.entries) {
            if astrabar::core::support::atomic_write_text(&self.path, &text).is_ok() {
                self.dirty = false;
                self.last_write = Some(std::time::Instant::now());
            }
        }
    }

    /// 系统剪贴板有纯文本变化时插入（或移到）队首；返回是否变化。
    pub fn poll(&mut self) -> bool {
        let seq = unsafe { GetClipboardSequenceNumber() };
        if self.seq_ready && seq == self.last_seq {
            return false;
        }
        self.last_seq = seq;
        self.seq_ready = true;
        let text = match clipboard_text() {
            Some(text) => text,
            None => return false,
        };
        if SUPPRESS_NEXT.swap(false, std::sync::atomic::Ordering::Relaxed) {
            return false;
        }
        self.insert(text)
    }

    pub fn insert(&mut self, text: String) -> bool {
        let text: String = text.trim().chars().take(MAX_CHARS).collect();
        if text.is_empty() {
            return false;
        }
        if let Some(pos) = self.entries.iter().position(|e| e.text == text) {
            if pos == 0 {
                return false;
            }
            let mut entry = self.entries.remove(pos);
            entry.ts = now_secs();
            self.entries.insert(0, entry);
        } else {
            self.entries.insert(
                0,
                Entry { text, ts: now_secs(), pinned: false },
            );
        }
        // 新条目插到置顶项之后，保持「置顶永远在前」。
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.pinned));
        self.entries.truncate(MAX_ITEMS);
        self.save();
        true
    }

    /// 点击已有条目：把内容写回剪贴板，并把它移到队首（不新增条目）。
    pub fn promote(&mut self, index: usize) -> Option<String> {
        if index >= self.entries.len() {
            return None;
        }
        let text = self.entries[index].text.clone();
        if index > 0 {
            let mut entry = self.entries.remove(index);
            entry.ts = now_secs();
            self.entries.insert(0, entry);
            self.entries.sort_by_key(|e| std::cmp::Reverse(e.pinned));
            self.save();
        }
        Some(text)
    }

    /// 右键条目切换置顶标记；置顶项始终排在前面。
    pub fn toggle_pin(&mut self, index: usize) {
        if index >= self.entries.len() {
            return;
        }
        self.entries[index].pinned = !self.entries[index].pinned;
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.pinned));
        self.save();
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }
}

impl Drop for History {
    fn drop(&mut self) {
        // 兜底：即使调用方忘了显式 flush，正常退出路径也不会丢最后一批变更。
        self.flush();
    }
}

pub fn now_secs() -> i64 {
    chrono::Local::now().timestamp()
}

/// CF_UNICODETEXT = 13；读到的内容限长，避免超大文本占满历史。
pub fn clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(13).ok()?;
            let pointer = GlobalLock(HGLOBAL(handle.0)) as *const u16;
            if pointer.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *pointer.add(len) != 0 && len < MAX_CHARS {
                len += 1;
            }
            Some(String::from_utf16_lossy(std::slice::from_raw_parts(pointer, len)))
        })();
        let _ = CloseClipboard();
        result
    }
}

/// 截图风格的时间标签：今天显示时分，昨天/本周显示中文，更早显示月日。
pub fn time_label(ts: i64, pinned: bool) -> String {
    if pinned {
        return "置顶".to_string();
    }
    let Some(dt) = chrono::Local.timestamp_opt(ts, 0).single() else {
        return String::new();
    };
    let now = chrono::Local::now();
    let days = now.date_naive().signed_duration_since(dt.date_naive()).num_days();
    match days {
        0 => dt.format("%H:%M").to_string(),
        1 => "昨天".to_string(),
        2..=7 => {
            let weekdays = ["一", "二", "三", "四", "五", "六", "日"];
            format!("周{}", weekdays[dt.weekday().num_days_from_monday() as usize])
        }
        _ => dt.format("%m-%d").to_string(),
    }
}

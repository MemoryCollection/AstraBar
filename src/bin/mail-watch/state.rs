//! 跨重启去重状态：每个账号记住 UIDVALIDITY + 已处理的最大 UID。
//! 落盘到 data/mail-watch-state.json，进程重启后不会把历史邮件当新的弹一遍。

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountMark {
    /// 邮箱重建（UIDVALIDITY 变化）时清零，重新建立基线。
    pub uidvalidity: u32,
    /// 已提示过的最大 UID；新邮件 UID 大于它才提示。
    pub last_uid: u32,
    /// 基线是否已建立。首次运行只记 UID 不弹（历史邮件不打扰）。
    pub baselined: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchState {
    pub accounts: HashMap<String, AccountMark>,
}

impl WatchState {
    fn path() -> PathBuf {
        astrabar::core::support::data_path("mail-watch-state.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(&path, text);
        }
    }

    /// 取账号标记；不存在则返回默认。
    pub fn mark(&self, account_id: &str) -> AccountMark {
        self.accounts.get(account_id).cloned().unwrap_or_default()
    }

    pub fn set(&mut self, account_id: &str, mark: AccountMark) {
        self.accounts.insert(account_id.to_string(), mark);
    }

    /// 判断某封邮件是否是需要提示的新邮件，并更新最大 UID。
    /// 返回 true 表示应当弹横幅。
    pub fn consume(&mut self, account_id: &str, uidvalidity: u32, uid: u32) -> bool {
        let mut m = self.mark(account_id);
        // UIDVALIDITY 变了说明邮箱重建，重新基线：本轮不弹。
        if m.uidvalidity != 0 && m.uidvalidity != uidvalidity {
            m.uidvalidity = uidvalidity;
            m.last_uid = uid;
            m.baselined = true;
            self.set(account_id, m);
            return false;
        }
        m.uidvalidity = uidvalidity;
        if !m.baselined {
            // 首次连接：只记基线，历史邮件不弹。
            m.last_uid = uid.max(m.last_uid);
            m.baselined = true;
            self.set(account_id, m);
            return false;
        }
        if uid > m.last_uid {
            m.last_uid = uid;
            self.set(account_id, m);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_is_baseline() {
        let mut s = WatchState::default();
        assert!(!s.consume("a", 100, 5)); // 首次：建基线不弹
        assert!(s.consume("a", 100, 6));  // 新邮件：弹
        assert!(!s.consume("a", 100, 6)); // 重复：不弹
        assert!(!s.consume("a", 100, 4)); // 旧的：不弹
    }

    #[test]
    fn uidvalidity_change_rebaselines() {
        let mut s = WatchState::default();
        s.consume("a", 100, 5);
        assert!(!s.consume("a", 200, 9)); // 邮箱重建：重新基线
        assert!(s.consume("a", 200, 10));
    }
}

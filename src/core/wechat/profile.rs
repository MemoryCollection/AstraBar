//! 一份账号快照的元数据与列表扫描。
//!
//! 目录结构：`data/wechat_accounts/<账号ID>/`
//! - 4 个凭据文件直接放根目录
//! - `avatar.jpg` 头像（只用于认人与快捷方式图标，不参与写回）
//! - `profile.json` 结构化元数据；`account.txt` 纯文本索引（人工查看用）
//!
//! 目录名 = `head_imgs\0` 下那个文件的名字 = 微信账号数字 ID，
//! 同一个账号重复备份只会更新同一份，不会越攒越多。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::launch::is_wechat_pid;
use super::{AVATAR_FILE, CREDENTIAL_FILES};

const PROFILE_FILE: &str = "profile.json";
const ACCOUNT_FILE: &str = "account.txt";
/// 临时目录超过这个时长还没动静才算中断残留（备份只花毫秒级）。
const STAGING_TTL: std::time::Duration = std::time::Duration::from_secs(600);

fn is_stale(path: &Path, ttl: std::time::Duration) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|time| time.elapsed().ok())
        .map(|age| age > ttl)
        .unwrap_or(true)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WeChatProfile {
    /// 账号数字 ID（= 快照目录名 = 快捷方式/命令行标识）。
    pub id: String,
    /// 备份时起的昵称。
    pub nickname: String,
    /// 备份时间（本机时间字符串，排序即按它）。
    pub backup_time: String,
    #[serde(default)]
    pub avatar_file: Option<String>,
    /// 本程序最近一次用这份快照拉起的微信 pid。
    #[serde(default)]
    pub last_pid: u32,
    /// 运行时字段，不写 JSON。
    #[serde(skip)]
    pub dir: PathBuf,
    #[serde(skip)]
    pub file_count: usize,
}

impl WeChatProfile {
    pub fn avatar_path(&self) -> Option<PathBuf> {
        let file = self.avatar_file.as_deref()?;
        if file.is_empty() || self.dir.as_os_str().is_empty() {
            return None;
        }
        Some(self.dir.join(file))
    }

    /// 记录的 pid 还活着并且确实是微信主程序，才算「这份快照正登录着」。
    pub fn is_logged_in(&self) -> bool {
        is_wechat_pid(self.last_pid)
    }

    pub fn summary(&self) -> String {
        let time = if self.backup_time.is_empty() { "未知时间" } else { &self.backup_time };
        format!("{} 个文件 · {}", self.file_count, time)
    }
}

/// 扫描快照目录；顺手清掉上次中断留下的 `.staging-*`。
/// 排序按备份时间从早到晚（最早的是 1 号）。
pub fn list_profiles(profiles_dir: &Path) -> Vec<WeChatProfile> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(profiles_dir) else {
        return out;
    };

    for entry in entries.filter_map(Result::ok) {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            // 上次中断的临时目录；刚建不久的可能是另一个进程正在备份，别碰。
            if is_stale(&dir, STAGING_TTL) {
                let _ = std::fs::remove_dir_all(&dir);
            }
            continue;
        }

        let mut profile = read_profile(&dir).unwrap_or_default();
        profile.id = name;
        profile.dir = dir.clone();
        if profile.nickname.is_empty() {
            profile.nickname = profile.id.clone();
        }
        if profile.avatar_file.is_none() && dir.join(AVATAR_FILE).is_file() {
            profile.avatar_file = Some(AVATAR_FILE.to_string());
        }
        profile.file_count = CREDENTIAL_FILES.iter().filter(|n| dir.join(n).is_file()).count()
            + usize::from(profile.avatar_file.is_some());
        out.push(profile);
    }

    out.sort_by(|a, b| {
        let ta = if a.backup_time.is_empty() { "9999-99-99" } else { a.backup_time.as_str() };
        let tb = if b.backup_time.is_empty() { "9999-99-99" } else { b.backup_time.as_str() };
        ta.cmp(tb).then_with(|| a.id.cmp(&b.id))
    });
    out
}

fn read_profile(dir: &Path) -> Option<WeChatProfile> {
    let json = dir.join(PROFILE_FILE);
    if let Ok(text) = std::fs::read_to_string(json) {
        if let Ok(profile) = serde_json::from_str::<WeChatProfile>(&text) {
            return Some(profile);
        }
    }
    let account = dir.join(ACCOUNT_FILE);
    let text = std::fs::read_to_string(account).ok()?;
    let mut profile = WeChatProfile::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        match key.trim() {
            "nickname" => profile.nickname = value.trim().to_string(),
            "account_id" => profile.id = value.trim().to_string(),
            "backup_time" => profile.backup_time = value.trim().to_string(),
            "pid" => profile.last_pid = value.trim().parse().unwrap_or(0),
            _ => {}
        }
    }
    Some(profile)
}

/// 同时写 profile.json 与 account.txt（后者给人工查看 / 其它实现互读）。
pub(super) fn write_profile(profile: &WeChatProfile) -> Result<(), String> {
    let dir = &profile.dir;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(profile).map_err(|e| e.to_string())?;
    crate::core::support::atomic_write_text(dir.join(PROFILE_FILE), &text)
        .map_err(|e| e.to_string())?;

    let mut account = format!(
        "nickname={}\naccount_id={}\nbackup_time={}\nnote=登录成功后的凭证快照；恢复=热替换回 all_users/config 后启动微信。\n",
        profile.nickname, profile.id, profile.backup_time
    );
    if profile.last_pid > 0 {
        account.push_str(&format!("pid={}\n", profile.last_pid));
    }
    crate::core::support::atomic_write_text(dir.join(ACCOUNT_FILE), &account)
        .map_err(|e| e.to_string())
}

/// 目录名必须是安全的账号 ID，不能带路径分隔符或跳级。
pub(super) fn is_safe_id(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty()
        && !id.starts_with('.')
        && !id.contains("..")
        && !id.contains('\\')
        && !id.contains('/')
        && !id.contains(':')
}

//! Dock 布局偏好：托盘图标的显示/隐藏、拖动顺序，以及固定在 Dock 上的程序。
//!
//! 落盘 `data/dock.json`（exe 同目录优先，开发期回退源码根）。这里的键必须是**稳定标识**：
//! 进程重启后 PID/HWND/UID 都会变，用它们当键会让用户排好的顺序和隐藏状态每次启动都失效。
//! 优先级沿用 Orbit-C# 的 TrayKeys：GUID > exe 全路径 > 标题。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use astrabar::core::tray::TrayIdentity;

use crate::support::config_path_for;

/// 设置页用的托盘行：包含被隐藏的项，取消隐藏后能回到原位置。
#[derive(Clone, Debug)]
pub struct TrayInfo {
    pub key: String,
    pub name: String,
    pub hidden: bool,
}

pub type TrayList = Arc<Mutex<Vec<TrayInfo>>>;

#[derive(Clone, Debug, Default)]
pub struct DockConfig {
    /// 稳定键的完整顺序；未在表里的新图标按通知顺序追加在末尾。
    pub order: Vec<String>,
    /// 被用户隐藏的稳定键。
    pub hidden: HashSet<String>,
    /// 固定在 Dock 上的程序 exe 全路径（数组顺序即显示顺序）。
    pub pinned: Vec<String>,
}

impl DockConfig {
    pub fn path() -> PathBuf {
        config_path_for("dock.json")
    }

    pub fn load() -> Self {
        let text = std::fs::read_to_string(Self::path()).unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        let strings = |key: &str| -> Vec<String> {
            value
                .get(key)
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default()
        };
        Self {
            order: strings("order"),
            hidden: strings("hidden").into_iter().collect(),
            pinned: strings("pinned"),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut hidden: Vec<String> = self.hidden.iter().cloned().collect();
        hidden.sort();
        let text = serde_json::to_string_pretty(&serde_json::json!({
            "order": self.order,
            "hidden": hidden,
            "pinned": self.pinned,
        }))
        .map_err(|e| e.to_string())?;
        // 原子替换，拖动排序时连续写盘不会留下半截 JSON。
        astrabar::core::support::atomic_write_text(path, &text).map_err(|e| e.to_string())
    }

    pub fn is_hidden(&self, key: &str) -> bool {
        self.hidden.contains(key)
    }

    /// 该稳定键在当前顺序中的位置；新图标返回 usize::MAX，稳定排序时自然追加末尾。
    pub fn rank(&self, key: &str) -> usize {
        self.order
            .iter()
            .position(|k| k == key)
            .unwrap_or(usize::MAX)
    }
}

/// GUID > exe 全路径 > 标题。刻意不用 UID：应用重注册后 UID 会变。
pub fn stable_key(identity: &TrayIdentity, exe: &str, tip: &str) -> String {
    if let Some(guid) = identity.guid {
        let mut hex = String::with_capacity(32);
        for b in guid {
            hex.push_str(&format!("{b:02x}"));
        }
        return format!("g:{hex}");
    }
    let exe = exe.trim();
    if !exe.is_empty() {
        return format!("p:{}", exe.to_lowercase());
    }
    format!("t:{}", tip.trim().to_lowercase())
}

/// 设置页列表的显示名：标题优先，其次 exe 文件名。
pub fn display_name(exe: &str, tip: &str) -> String {
    let tip = tip.trim();
    if !tip.is_empty() {
        return tip.to_string();
    }
    let path = exe.trim();
    if path.is_empty() {
        return "(未命名图标)".to_string();
    }
    PathBuf::from(path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

/// 托盘全量列表快照：主程序每次托盘刷新都写，Slint 设置子进程读它显示 Dock 页。
/// 这是跨进程唯一的状态通道；不写回，顺序/隐藏仍由 dock.json 决定。
pub fn write_tray_snapshot(list: &[TrayInfo]) {
    let value: Vec<serde_json::Value> = list
        .iter()
        .map(|r| serde_json::json!({"key": r.key, "name": r.name, "hidden": r.hidden}))
        .collect();
    if let Ok(text) = serde_json::to_string_pretty(&value) {
        let path = config_path_for("tray-list.json");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = astrabar::core::support::atomic_write_text(&path, &text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_key_prefers_guid() {
        let id = TrayIdentity { hwnd: 1, uid: 7, guid: Some([0; 16]) };
        assert_eq!(stable_key(&id, "C:\\WeChat.exe", "微信"), format!("g:{}", "00".repeat(16)));
    }

    #[test]
    fn stable_key_falls_back_to_exe_then_tip() {
        let id = TrayIdentity { hwnd: 1, uid: 7, guid: None };
        assert_eq!(stable_key(&id, "C:\\WeChat.EXE", "微信"), "p:c:\\wechat.exe");
        assert_eq!(stable_key(&id, "", " 音量 "), "t:音量");
    }

    #[test]
    fn unknown_rank_appends_at_end() {
        let cfg = DockConfig { order: vec!["a".into()], ..Default::default() };
        assert_eq!(cfg.rank("a"), 0);
        assert_eq!(cfg.rank("b"), usize::MAX);
    }
}

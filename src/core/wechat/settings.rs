//! 微信快照需要的路径配置与自检。
//!
//! 路径只存在本机 `data/settings.json`（键：wechat_data_dir / wechat_install_dir），
//! 源码与仓库不带任何机器路径。数据目录是微信自己的存储根（下面应有
//! `all_users\config` 与 `all_users\head_imgs`），安装目录里放主程序。

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::CREDENTIAL_FILES;

#[derive(Clone, Debug)]
pub struct WeChatSettings {
    /// 微信文件存储根目录（xwechat_files）。
    pub data_dir: String,
    /// 微信安装目录；也允许直接填到 exe。
    pub install_dir: String,
    /// 主程序文件名，新旧客户端不同，留成可改的。
    pub exe_name: String,
    /// 快照父目录（data/wechat_accounts）。
    pub profiles_dir: PathBuf,
}

impl Default for WeChatSettings {
    fn default() -> Self {
        Self {
            data_dir: String::new(),
            install_dir: String::new(),
            exe_name: "Weixin.exe".into(),
            profiles_dir: PathBuf::new(),
        }
    }
}

impl WeChatSettings {
    /// 从设置页写的 settings.json 读取；文件不存在时全空，由 UI 提示去填。
    pub fn load(settings_json: &Path, profiles_dir: PathBuf) -> Self {
        let value: Value = std::fs::read_to_string(settings_json)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .trim_matches('"')
                .to_string()
        };
        let exe_name = text("wechat_executable_name");
        Self {
            data_dir: text("wechat_data_dir"),
            install_dir: text("wechat_install_dir"),
            exe_name: if exe_name.is_empty() { "Weixin.exe".into() } else { exe_name },
            profiles_dir,
        }
    }

    pub fn config_dir(&self) -> PathBuf {
        join(&self.data_dir, &["all_users", "config"])
    }

    pub fn head_dir(&self) -> PathBuf {
        join(&self.data_dir, &["all_users", "head_imgs", "0"])
    }

    /// 填目录时拼出 exe；用户直接填了 .exe 就原样用。
    pub fn exe_path(&self) -> PathBuf {
        let value = self.install_dir.trim().trim_matches('"');
        if value.is_empty() {
            return PathBuf::new();
        }
        if value.to_ascii_lowercase().ends_with(".exe") {
            return PathBuf::from(value);
        }
        let name = if self.exe_name.trim().is_empty() { "Weixin.exe" } else { self.exe_name.trim() };
        PathBuf::from(value).join(name)
    }

    pub fn has_data_dir(&self) -> bool {
        !self.data_dir.trim().is_empty()
    }
}

fn join(root: &str, parts: &[&str]) -> PathBuf {
    let root = root.trim().trim_matches('"');
    if root.is_empty() {
        return PathBuf::new();
    }
    let mut path = PathBuf::from(root);
    for part in parts {
        path.push(part);
    }
    path
}

/// 设置页「微信配置情况」：凭据齐不齐、exe 在不在、头像有多少个。
#[derive(Clone, Debug)]
pub struct WeChatStatus {
    pub exe_found: bool,
    /// 缺口凭据；空表示 global_config 在。
    pub missing: Vec<String>,
    pub head_count: usize,
    pub message: String,
}

pub fn inspect(settings: &WeChatSettings) -> WeChatStatus {
    let all_missing = || CREDENTIAL_FILES.iter().map(|n| (*n).to_string()).collect::<Vec<_>>();
    if !settings.has_data_dir() {
        return WeChatStatus {
            exe_found: false,
            missing: all_missing(),
            head_count: 0,
            message: "还没填微信数据目录。".into(),
        };
    }

    let config = settings.config_dir();
    let exe = settings.exe_path();
    let exe_found = !exe.as_os_str().is_empty() && exe.is_file();

    if !config.join("global_config").is_file() {
        return WeChatStatus {
            exe_found,
            missing: all_missing(),
            head_count: 0,
            message: format!("找不到 global_config（数据目录下应有 {}）。", config.display()),
        };
    }

    let missing: Vec<String> = CREDENTIAL_FILES
        .iter()
        .filter(|name| !config.join(name).is_file())
        .map(|name| (*name).to_string())
        .collect();

    let head_count = std::fs::read_dir(settings.head_dir())
        .map(|iter| iter.filter_map(Result::ok).filter(|e| e.path().is_file()).count())
        .unwrap_or(0);

    let message = if !exe_found {
        format!(
            "凭据 {}/4 已就位，但找不到微信主程序（检查安装目录）。",
            CREDENTIAL_FILES.len() - missing.len()
        )
    } else {
        format!(
            "配置就绪：凭据 {}/4，头像 {} 个，微信主程序存在。",
            CREDENTIAL_FILES.len() - missing.len(),
            head_count
        )
    };

    WeChatStatus { exe_found, missing, head_count, message }
}

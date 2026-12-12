//! 邮箱相关配置文件读取：账号列表与胶囊模块开关。
//! 邮件正文/IMAP 已移到独立进程，本模块只负责设置页与主程序共用的配置入口。

use super::*;
use std::path::{Path, PathBuf};

/// 配置文件：exe 同目录 data/ 优先，开发期回退源码根 data/。
pub fn config_path_for(name: &str) -> PathBuf {
    let deployed = astrabar::core::support::data_path(name);
    if deployed.exists() {
        return deployed;
    }
    // Cargo.toml 就在仓库根：直接取 CARGO_MANIFEST_DIR/data。
    // （早期 src 在子 crate 里时用过 .parent()，收敛到根后那会指到上级目录去。）
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join(name);
    if dev.exists() {
        return dev;
    }
    deployed
}

/// 邮箱账号数组；配置缺失/损坏时返回空。
pub fn load_accounts() -> Vec<MailAccount> {
    let path = config_path_for("mail-accounts.json");
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    match serde_json::from_str::<Vec<MailAccount>>(&text) {
        Ok(accounts) => accounts,
        Err(e) => {
            eprintln!("mail accounts config invalid ({}): {e}", path.display());
            Vec::new()
        }
    }
}

/// 顶部胶囊的模块开关。缺省天气开、邮箱关；全关时强制保留天气，避免空胶囊。
pub fn load_modules() -> Vec<crate::CapsuleModule> {
    use crate::CapsuleModule;
    let path = config_path_for("modules.json");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let flag = |key: &str, default: bool| {
        value.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
    };
    let mut out = Vec::new();
    if flag("weather", true) {
        out.push(CapsuleModule::Weather);
    }
    if flag("mail", false) {
        out.push(CapsuleModule::Mail);
    }
    if flag("clipboard", true) {
        out.push(CapsuleModule::Clipboard);
    }
    if out.is_empty() {
        out.push(CapsuleModule::Weather);
    }
    out
}

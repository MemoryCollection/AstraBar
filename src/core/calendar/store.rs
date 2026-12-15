//! 日历凭据与缓存的落盘：统一在 exe 同目录 data/ 下，开发期回退源码根 data/。
//! 与天气/邮箱共用 core::support 的原子写，避免半截 JSON。

use super::model::{CalendarCache, FeishuConfig};
use crate::core::support::{atomic_write_text, data_path, source_data_path};
use std::path::PathBuf;

fn resolve(name: &str) -> PathBuf {
    let deployed = data_path(name);
    if deployed.exists() {
        return deployed;
    }
    source_data_path(name).unwrap_or(deployed)
}

pub fn config_path() -> PathBuf {
    resolve("feishu.json")
}

pub fn cache_path() -> PathBuf {
    resolve("calendar.json")
}

pub fn load_config() -> FeishuConfig {
    let Ok(text) = std::fs::read_to_string(config_path()) else {
        return FeishuConfig {
            remind_minutes: 10,
            ..Default::default()
        };
    };
    serde_json::from_str(&text).unwrap_or_else(|_| FeishuConfig {
        remind_minutes: 10,
        ..Default::default()
    })
}

/// 保存凭据。注意：调用方负责不要打印内容；这里也不记日志。
pub fn save_config(config: &FeishuConfig) -> Result<(), String> {
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    atomic_write_text(config_path(), &text).map_err(|e| e.to_string())
}

pub fn load_cache() -> CalendarCache {
    let Ok(text) = std::fs::read_to_string(cache_path()) else {
        return CalendarCache::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_cache(cache: &CalendarCache) -> Result<(), String> {
    let text = serde_json::to_string_pretty(cache).map_err(|e| e.to_string())?;
    atomic_write_text(cache_path(), &text).map_err(|e| e.to_string())
}

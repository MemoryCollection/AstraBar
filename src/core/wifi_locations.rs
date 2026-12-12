//! WiFi 名称 → 天气定位绑定。
//!
//! 设置页把「SSID → Location ID」写入 data/wifi-locations.json；主程序天气取数线程
//! 周期性检测当前连接的 WiFi，命中绑定时临时用绑定 location 取数，离开后恢复默认。
//! 本模块只做「检测 + 配置读写」，不绑定任何 GUI。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::core::support::{atomic_write_text, data_path};

/// 一条绑定：WiFi 名称 → 和风 Location ID。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiBinding {
    pub ssid: String,
    pub location: String,
    /// 城市/地点备注，仅用于设置页展示。
    #[serde(default)]
    pub label: String,
}

/// 绑定配置：是否启用 + 规则列表。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WifiLocationConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub bindings: Vec<WifiBinding>,
}

impl WifiLocationConfig {
    /// 配置文件落点：exe 同目录 data/ 优先，开发期回退源码根 data/。
    pub fn path() -> PathBuf {
        let deployed = data_path("wifi-locations.json");
        if deployed.exists() {
            return deployed;
        }
        let dev = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("wifi-locations.json");
        if dev.exists() {
            return dev;
        }
        deployed
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        atomic_write_text(&path, &text).map_err(|e| e.to_string())
    }

    /// 按 SSID 大小写不敏感查绑定 location。
    pub fn location_for(&self, ssid: &str) -> Option<&str> {
        self.bindings
            .iter()
            .find(|b| b.ssid.eq_ignore_ascii_case(ssid))
            .map(|b| b.location.as_str())
    }
}

/// 读取当前已连接的 WiFi 名称（SSID）。未连接或读取失败返回 None。
///
/// 走 `netsh wlan show interfaces` 而不是 WLAN API：无需额外 windows feature，
/// 且只解析英文关键字（chcp 65001 后 SSID/State 行固定为英文），不受系统语言影响。
pub fn current_ssid() -> Option<String> {
    let output = std::process::Command::new("cmd")
        .args(["/C", "chcp 65001 >nul && netsh wlan show interfaces"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_ssid(&text)
}

/// 从 netsh 输出解析已连接 SSID：要求 State=connected，取 SSID 行且排除 BSSID。
fn parse_ssid(text: &str) -> Option<String> {
    let mut connected = false;
    let mut ssid = None;
    for raw in text.lines() {
        let line = raw.trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key.eq_ignore_ascii_case("State") {
            connected = value.eq_ignore_ascii_case("connected");
        } else if key.eq_ignore_ascii_case("SSID") && !ssid.is_some() {
            ssid = Some(value.to_string());
        }
    }
    if connected {
        ssid.filter(|s| !s.is_empty())
    } else {
        None
    }
}

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(not(windows))]
const CREATE_NO_WINDOW: u32 = 0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_connected_ssid_and_skips_bssid() {
        let sample = "\
    系统上有 1 个接口: \n\n    \n        Name                   : WLAN\n        State                  : connected\n        SSID                   : Office-5G\n        BSSID                  : 98:97:cc:92:ef:44\n";
        assert_eq!(parse_ssid(sample).as_deref(), Some("Office-5G"));
    }

    #[test]
    fn no_ssid_when_disconnected() {
        let sample = "\
    Name                   : WLAN\n        State                  : disconnected\n        SSID                   : \n";
        assert_eq!(parse_ssid(sample), None);
    }

    #[test]
    fn binding_lookup_is_case_insensitive() {
        let config = WifiLocationConfig {
            enabled: true,
            bindings: vec![WifiBinding {
                ssid: "Office-5G".into(),
                location: "101010100".into(),
                label: "北京".into(),
            }],
        };
        assert_eq!(config.location_for("office-5g"), Some("101010100"));
        assert_eq!(config.location_for("Home"), None);
    }

    #[test]
    fn config_json_roundtrip() {
        let config = WifiLocationConfig {
            enabled: true,
            bindings: vec![WifiBinding {
                ssid: "Home".into(),
                location: "101020100".into(),
                label: "上海".into(),
            }],
        };
        let json = serde_json::to_string(&config).unwrap();
        let back: WifiLocationConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.enabled, true);
        assert_eq!(back.bindings, config.bindings);
    }
}

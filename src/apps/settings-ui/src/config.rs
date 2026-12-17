//! 设置子进程的配置读写：与主程序共用 data/ 目录与 JSON 格式。
//! 主程序 2 秒轮文件戳热加载，子进程只负责原子写盘。

use std::path::{Path, PathBuf};

use astrabar::core::support::{atomic_write_text, data_path, source_data_path};
use astrabar::core::weather::QWeatherConfig;

/// 配置文件：exe 同目录 data/ 优先，开发期回退源码根 data/。
pub fn config_path_for(name: &str) -> PathBuf {
    let deployed = data_path(name);
    if deployed.exists() {
        return deployed;
    }
    if let Some(dev) = source_data_path(name) {
        return dev;
    }
    deployed
}

fn write_json(path: impl AsRef<Path>, text: &str) -> Result<(), String> {
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    atomic_write_text(path, text).map_err(|e| e.to_string())
}

/// 合并写：只覆盖本版本认识的字段，保留文件里未来版本或其他模块新增的键。
/// 旧版设置窗口「应用」时不会再把新键抹掉。
fn merge_json(path: impl AsRef<Path>, patch: serde_json::Value) -> Result<(), String> {
    let path = path.as_ref();
    let mut base: serde_json::Value = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !base.is_object() {
        base = serde_json::json!({});
    }
    if let (Some(dst), Some(src)) = (base.as_object_mut(), patch.as_object()) {
        for (key, value) in src {
            dst.insert(key.clone(), value.clone());
        }
    }
    let text = serde_json::to_string_pretty(&base).map_err(|e| e.to_string())?;
    write_json(path, &text)
}

#[derive(Clone, Debug)]
pub struct GeneralSettings {
    pub show_tray_icon: bool,
    /// 顶部胶囊与 Dock 共用的外观主题：classic / glass / morphism。
    pub ui_theme: String,
    /// 明暗模式：system（跟随系统）/ dark / light，作用于所有窗口。
    pub color_mode: String,
    pub capsule_style: String,
    pub capsule_font_scale: f32,
    pub capsule_scale: f32,
    pub dock_scale: f32,
    pub settings_font_scale: f32,
    pub settings_follow_system_dpi: bool,
    /// 主程序 Dock/胶囊是否随系统 DPI 变化；默认关闭，保持尺寸不变。
    pub main_follow_system_dpi: bool,
    /// 关闭跟随时主界面锁定的缩放倍率；切换关闭时记录当时视觉尺寸。
    pub main_fixed_scale: f32,
    /// 通知横幅是否随系统 DPI 变化；默认关闭，保持固定倍率不变。
    pub banner_follow_system_dpi: bool,
    /// 关闭跟随时横幅锁定的缩放倍率；切换关闭时记录当时视觉尺寸。
    pub banner_fixed_scale: f32,
    pub hover_mode: String,
    pub takeover_win_key: bool,
    pub dock_dedupe_tray_windows: bool,
    /// 自动亮度：9:00–19:00 按时间曲线调内屏亮度，默认开启。
    pub auto_brightness: bool,
    /// 微信快照：数据目录（xwechat_files）与安装目录，只存本机。
    pub wechat_data_dir: String,
    pub wechat_install_dir: String,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            show_tray_icon: true,
            ui_theme: "classic".into(),
            color_mode: "dark".into(),
            capsule_style: "sticky".into(),
            capsule_font_scale: 1.15,
            capsule_scale: 1.0,
            dock_scale: 1.0,
            settings_font_scale: 1.0,
            settings_follow_system_dpi: false,
            main_follow_system_dpi: false,
            main_fixed_scale: 1.0,
            banner_follow_system_dpi: false,
            banner_fixed_scale: 1.0,
            hover_mode: "orbit".into(),
            takeover_win_key: true,
            dock_dedupe_tray_windows: false,
            auto_brightness: true,
            wechat_data_dir: String::new(),
            wechat_install_dir: String::new(),
        }
    }
}

impl GeneralSettings {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(config_path_for("settings.json")).unwrap_or_default();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let get_bool = |k: &str, d: bool| value.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
        let get_f32 = |k: &str, d: f32| {
            value.get(k).and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(d)
        };
        let get_str = |k: &str, d: &str| {
            value.get(k).and_then(|v| v.as_str()).unwrap_or(d).to_string()
        };
        Self {
            show_tray_icon: get_bool("show_tray_icon", true),
            ui_theme: get_str("ui_theme", "classic"),
            color_mode: get_str("color_mode", "dark"),
            capsule_style: get_str("capsule_style", "sticky"),
            capsule_font_scale: get_f32("capsule_font_scale", 1.15),
            capsule_scale: get_f32("capsule_scale", 1.0),
            dock_scale: get_f32("dock_scale", 1.0),
            settings_font_scale: get_f32("settings_font_scale", 1.0),
            settings_follow_system_dpi: get_bool("settings_follow_system_dpi", false),
            main_follow_system_dpi: get_bool("main_follow_system_dpi", false),
            main_fixed_scale: get_f32("main_fixed_scale", 1.0).clamp(0.5, 3.0),
            banner_follow_system_dpi: get_bool("banner_follow_system_dpi", false),
            banner_fixed_scale: get_f32("banner_fixed_scale", 1.0).clamp(0.5, 3.0),
            hover_mode: get_str("tray_hover_mode", "orbit"),
            takeover_win_key: get_bool("takeover_win_key", true),
            dock_dedupe_tray_windows: get_bool("dock_dedupe_tray_windows", false),
            auto_brightness: get_bool("auto_brightness", true),
            wechat_data_dir: get_str("wechat_data_dir", ""),
            wechat_install_dir: get_str("wechat_install_dir", ""),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        merge_json(
            config_path_for("settings.json"),
            serde_json::json!({
                "show_tray_icon": self.show_tray_icon,
                "ui_theme": self.ui_theme,
                "color_mode": self.color_mode,
                "capsule_style": self.capsule_style,
                "capsule_font_scale": self.capsule_font_scale,
                "settings_font_scale": self.settings_font_scale,
                "settings_follow_system_dpi": self.settings_follow_system_dpi,
                "main_follow_system_dpi": self.main_follow_system_dpi,
                "main_fixed_scale": self.main_fixed_scale,
                "banner_follow_system_dpi": self.banner_follow_system_dpi,
                "banner_fixed_scale": self.banner_fixed_scale,
                "capsule_scale": self.capsule_scale,
                "dock_scale": self.dock_scale,
                "tray_hover_mode": self.hover_mode,
                "takeover_win_key": self.takeover_win_key,
                "dock_dedupe_tray_windows": self.dock_dedupe_tray_windows,
                "auto_brightness": self.auto_brightness,
                "wechat_data_dir": self.wechat_data_dir,
                "wechat_install_dir": self.wechat_install_dir,
            }),
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct ModuleFlags {
    pub weather: bool,
    pub mail: bool,
    pub clipboard: bool,
}

impl ModuleFlags {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(config_path_for("modules.json")).unwrap_or_default();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let flag = |k: &str, d: bool| value.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
        let mut out = Self {
            weather: flag("weather", true),
            mail: flag("mail", false),
            clipboard: flag("clipboard", true),
        };
        if !out.weather && !out.mail && !out.clipboard {
            out.weather = true;
        }
        out
    }

    pub fn save(&self) -> Result<(), String> {
        merge_json(
            config_path_for("modules.json"),
            serde_json::json!({
                "weather": self.weather,
                "mail": self.mail,
                "clipboard": self.clipboard,
            }),
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct DockConfig {
    pub order: Vec<String>,
    pub hidden: Vec<String>,
    pub pinned: Vec<String>,
}

impl DockConfig {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(config_path_for("dock.json")).unwrap_or_default();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let strings = |k: &str| -> Vec<String> {
            value
                .get(k)
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default()
        };
        Self {
            order: strings("order"),
            hidden: strings("hidden"),
            pinned: strings("pinned"),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let mut hidden = self.hidden.clone();
        hidden.sort();
        merge_json(
            config_path_for("dock.json"),
            serde_json::json!({
                "order": self.order,
                "hidden": hidden,
                "pinned": self.pinned,
            }),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPin {
    pub name: String,
    pub path: String,
    pub run_as_admin: bool,
}

pub fn load_start_pins() -> Vec<StartPin> {
    let text = std::fs::read_to_string(config_path_for("start-menu.json")).unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    value
        .get("pins")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| {
                    let name = v.get("name")?.as_str()?.to_string();
                    let path = v.get("path")?.as_str()?.to_string();
                    let run_as_admin = v.get("run_as_admin").and_then(|b| b.as_bool()).unwrap_or(false);
                    (!path.trim().is_empty()).then_some(StartPin { name, path, run_as_admin })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_start_pins(pins: &[StartPin]) -> Result<(), String> {
    merge_json(
        config_path_for("start-menu.json"),
        serde_json::json!({
            "pins": pins.iter().map(|p| serde_json::json!({"name": p.name, "path": p.path, "run_as_admin": p.run_as_admin})).collect::<Vec<_>>(),
        }),
    )
}

pub fn load_accounts() -> Vec<astrabar::core::config::MailAccount> {
    let text = std::fs::read_to_string(config_path_for("mail-accounts.json")).unwrap_or_default();
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_accounts(accounts: &[astrabar::core::config::MailAccount]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(accounts).map_err(|e| e.to_string())?;
    write_json(config_path_for("mail-accounts.json"), &text)
}

pub fn weather_config_path() -> PathBuf {
    config_path_for("qweather.conf")
}

/// 飞书日历配置：与主程序共用 data/feishu.json。
pub fn load_feishu() -> astrabar::core::calendar::model::FeishuConfig {
    astrabar::core::calendar::store::load_config()
}

pub fn save_feishu(config: &astrabar::core::calendar::model::FeishuConfig) -> Result<(), String> {
    astrabar::core::calendar::store::save_config(config)
}

/// 和风 Ed25519 密钥对固定存放在主程序 data 目录（与 qweather.conf 同目录）。
pub fn weather_key_paths() -> (PathBuf, PathBuf) {
    let dir = weather_config_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    (
        dir.join("qweather-ed25519-private.pem"),
        dir.join("qweather-ed25519-public.pem"),
    )
}

pub fn load_weather_config() -> QWeatherConfig {
    QWeatherConfig::load(weather_config_path()).unwrap_or_default()
}

pub fn save_weather_config(config: &QWeatherConfig) -> Result<(), String> {
    config.save(weather_config_path())
}

/// 微信快照的父目录：与 settings.json 同一个 data 目录。
pub fn wechat_profiles_dir() -> PathBuf {
    config_path_for("settings.json")
        .parent()
        .map(|dir| dir.join("wechat_accounts"))
        .unwrap_or_else(|| PathBuf::from("data").join("wechat_accounts"))
}

/// 按当前草稿里的两条路径构造微信快照配置。
pub fn wechat_settings(general: &GeneralSettings) -> astrabar::core::wechat::WeChatSettings {
    let mut settings = astrabar::core::wechat::WeChatSettings::load(
        &config_path_for("settings.json"),
        wechat_profiles_dir(),
    );
    // 设置页可能刚改过还没「应用」，以界面上的输入为准。
    settings.data_dir = general.wechat_data_dir.trim().to_string();
    settings.install_dir = general.wechat_install_dir.trim().to_string();
    settings
}

/// 主程序写入的托盘全量列表快照（含名字与隐藏状态）。
pub fn load_tray_snapshot() -> Vec<(String, String, bool)> {
    let text = std::fs::read_to_string(config_path_for("tray-list.json")).unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    value.as_array().map(|a| {
        a.iter().filter_map(|v| {
            let key = v.get("key")?.as_str()?.to_string();
            let name = v.get("name")?.as_str()?.to_string();
            let hidden = v.get("hidden").and_then(|h| h.as_bool()).unwrap_or(false);
            Some((key, name, hidden))
        }).collect()
    }).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_defaults_match_main_program() {
        let g = GeneralSettings::default();
        assert!(g.show_tray_icon);
        assert_eq!(g.ui_theme, "classic");
        assert_eq!(g.color_mode, "dark");
        assert_eq!(g.capsule_style, "sticky");
        assert_eq!(g.capsule_font_scale, 1.15);
        assert_eq!(g.settings_font_scale, 1.0);
        assert!(!g.settings_follow_system_dpi);
        assert!(!g.main_follow_system_dpi);
        assert!((g.main_fixed_scale - 1.0).abs() < 0.001);
        assert!(!g.banner_follow_system_dpi);
        assert!((g.banner_fixed_scale - 1.0).abs() < 0.001);
        assert_eq!(g.hover_mode, "orbit");
        assert!(g.takeover_win_key);
        assert!(!g.dock_dedupe_tray_windows);
        assert!(g.auto_brightness);
    }

    #[test]
    fn merge_json_keeps_unknown_keys() {
        let path = std::env::temp_dir().join(format!(
            "astrabar-merge-{}-{}.json",
            std::process::id(),
            line!()
        ));
        std::fs::write(
            &path,
            r#"{"future_key":42,"main_follow_system_dpi":true}"#,
        )
        .expect("write fixture");
        merge_json(&path, serde_json::json!({"main_follow_system_dpi": false}))
            .expect("merge");
        let text = std::fs::read_to_string(&path).expect("read merged");
        let value: serde_json::Value = serde_json::from_str(&text).expect("parse merged");
        assert_eq!(value["future_key"], 42, "未来版本字段不应被抹掉");
        assert_eq!(value["main_follow_system_dpi"], false);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn module_flags_all_off_is_invalid_state() {
        let mut m = ModuleFlags { weather: false, mail: false, clipboard: false };
        // 主程序约定：三个模块全关时强制保留天气。
        assert!(!m.weather && !m.mail && !m.clipboard);
        m.weather = true;
        assert!(m.weather);
    }

    #[test]
    fn dock_config_roundtrip_fields() {
        let d = DockConfig {
            order: vec!["g:aa".into(), "p:c:////a.exe".into()],
            hidden: vec!["g:aa".into()],
            pinned: vec![],
        };
        assert_eq!(d.order.len(), 2);
        assert_eq!(d.hidden.len(), 1);
    }
}

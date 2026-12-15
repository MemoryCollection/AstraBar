//! 明暗主题：配置项 `color_mode`（system / dark / light）与系统主题探测。
//!
//! 主程序和所有 Dioxus/WebView2 子应用共用这里，保证「所有窗口」读同一份
//! settings.json、得到同一个明暗结论。system 模式读 Windows 的
//! AppsUseLightTheme（注册表，无管理员权限），读不到时按深色兜底。

use std::path::Path;

use serde_json::Value;
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
};

/// 明暗模式配置值：跟随系统 / 强制深色 / 强制浅色。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    System,
    Dark,
    Light,
}

impl ColorMode {
    pub fn from_config(value: &str) -> Self {
        match value {
            "system" => Self::System,
            "light" => Self::Light,
            _ => Self::Dark,
        }
    }

    pub fn as_config(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// 结合配置与当前系统主题，得出实际该用浅色还是深色。
    pub fn is_light(self) -> bool {
        match self {
            Self::Light => true,
            Self::Dark => false,
            Self::System => system_uses_light_theme(),
        }
    }
}

/// 从 settings.json 读 `color_mode`，缺省深色（保持既有观感）。
pub fn load_color_mode(path: &Path) -> ColorMode {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or_default();
    let raw = value.get("color_mode").and_then(Value::as_str).unwrap_or("dark");
    ColorMode::from_config(raw)
}

/// 子应用专用：按 exe 同目录 data 优先、源码根 data 回退的顺序读 settings.json，
/// 得出当前该用浅色还是深色。子窗口都是按需拉起，启动时读一次即可。
pub fn load_is_light() -> bool {
    use super::support::{data_path, source_data_path};
    let deployed = data_path("settings.json");
    let path = if deployed.exists() { deployed } else { source_data_path("settings.json").unwrap_or(deployed) };
    load_color_mode(&path).is_light()
}

/// 读 HKCU\...\Themes\Personalize 的 AppsUseLightTheme：1 为浅色，其余按深色。
/// 读不到（键不存在 / 无权限 / 非 Windows）一律深色兜底，不让主题探测决定成败。
pub fn system_uses_light_theme() -> bool {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let wide: Vec<u16> = KEY.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()), None, KEY_READ, &mut key).is_err() {
            return false;
        }
        let name: Vec<u16> = "AppsUseLightTheme".encode_utf16().chain(std::iter::once(0)).collect();
        let mut value: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        let rc = RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(&mut value as *mut u32 as *mut u8),
            Some(&mut len),
        );
        let _ = RegCloseKey(key);
        rc.is_ok() && value == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_values_map_to_modes() {
        assert_eq!(ColorMode::from_config("system"), ColorMode::System);
        assert_eq!(ColorMode::from_config("light"), ColorMode::Light);
        assert_eq!(ColorMode::from_config("dark"), ColorMode::Dark);
        assert_eq!(ColorMode::from_config("unknown"), ColorMode::Dark);
    }

    #[test]
    fn explicit_modes_do_not_consult_system() {
        assert!(ColorMode::Light.is_light());
        assert!(!ColorMode::Dark.is_light());
    }

    #[test]
    fn config_roundtrip() {
        for mode in [ColorMode::System, ColorMode::Dark, ColorMode::Light] {
            assert_eq!(ColorMode::from_config(mode.as_config()), mode);
        }
    }
}

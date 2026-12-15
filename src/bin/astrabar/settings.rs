#![allow(dead_code)]
//! 设置配置读取：主程序只从这里读 settings.json 的显示参数。
//! 设置窗口是独立 Dioxus/WebView2 子进程（settings-ui/），本模块不再包含自绘窗口。

use std::path::PathBuf;

use astrabar::core::tray::HoverMode;
use serde_json::Value;

use crate::support::config_path_for;

/// 胶囊展开区字号倍率：默认 1.15，上限 2。
pub const CAPSULE_FONT_SCALE_DEFAULT: f32 = 1.15;
const CAPSULE_FONT_SCALE_MIN: f32 = 1.0;
const CAPSULE_FONT_SCALE_MAX: f32 = 2.0;

pub const UI_SCALE_DEFAULT: f32 = 1.0;
const UI_SCALE_MIN: f32 = 0.7;
const UI_SCALE_MAX: f32 = 2.0;

/// 顶部胶囊外形：吸顶贴边或普通悬空胶囊。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapsuleStyle {
    Sticky,
    Capsule,
}

impl CapsuleStyle {
    fn from_config(value: &str) -> Self {
        if value == "capsule" { Self::Capsule } else { Self::Sticky }
    }
}

/// 顶部胶囊与 Dock 共用的外观主题：经典为现有绘制，玻璃为圆角透亮的风格。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiTheme {
    Classic,
    Glass,
}

impl UiTheme {
    fn from_config(value: &str) -> Self {
        if value == "glass" { Self::Glass } else { Self::Classic }
    }
}

fn clamp_font_scale(value: f32) -> f32 {
    if value.is_finite() { value.clamp(CAPSULE_FONT_SCALE_MIN, CAPSULE_FONT_SCALE_MAX) }
    else { CAPSULE_FONT_SCALE_DEFAULT }
}

fn clamp_ui_scale(value: f32) -> f32 {
    if value.is_finite() { value.clamp(UI_SCALE_MIN, UI_SCALE_MAX) } else { UI_SCALE_DEFAULT }
}

fn load_string(key: &str, default: &str) -> String {
    let text = std::fs::read_to_string(config_path_for("settings.json")).unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or_default();
    value.get(key).and_then(Value::as_str).unwrap_or(default).to_string()
}

fn load_bool(key: &str, default: bool) -> bool {
    let text = std::fs::read_to_string(config_path_for("settings.json")).unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or_default();
    value.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn load_f32(key: &str, default: f32) -> f32 {
    let text = std::fs::read_to_string(config_path_for("settings.json")).unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or_default();
    value.get(key).and_then(Value::as_f64).map(|v| v as f32).unwrap_or(default)
}

pub fn load_capsule_style() -> CapsuleStyle {
    CapsuleStyle::from_config(&load_string("capsule_style", "sticky"))
}

pub fn load_ui_theme() -> UiTheme {
    UiTheme::from_config(&load_string("ui_theme", "classic"))
}

/// 明暗模式：与子应用共用 core 的三态解析，读同一份 settings.json。
pub fn load_color_mode() -> astrabar::core::color_mode::ColorMode {
    astrabar::core::color_mode::load_color_mode(&config_path_for("settings.json"))
}

pub fn load_capsule_font_scale() -> f32 {
    clamp_font_scale(load_f32("capsule_font_scale", CAPSULE_FONT_SCALE_DEFAULT))
}

pub fn load_hover_mode() -> HoverMode {
    HoverMode::from_config(&load_string("tray_hover_mode", "orbit"))
}

pub fn load_takeover_win_key() -> bool {
    load_bool("takeover_win_key", true)
}

pub fn load_dock_dedupe_tray_windows() -> bool {
    load_bool("dock_dedupe_tray_windows", false)
}

pub fn load_capsule_scale() -> f32 {
    clamp_ui_scale(load_f32("capsule_scale", UI_SCALE_DEFAULT))
}

pub fn load_dock_scale() -> f32 {
    clamp_ui_scale(load_f32("dock_scale", UI_SCALE_DEFAULT))
}

/// 设置窗口的配置路径（子进程写同一份），供日志/诊断使用。
pub fn settings_path() -> PathBuf {
    config_path_for("settings.json")
}

/// 微信快照的父目录：跟 settings.json 落在同一个 data 目录。
pub fn wechat_profiles_dir() -> PathBuf {
    config_path_for("settings.json")
        .parent()
        .map(|dir| dir.join("wechat_accounts"))
        .unwrap_or_else(|| PathBuf::from("data").join("wechat_accounts"))
}

/// 微信快照的路径配置（数据目录 / 安装目录），只读本机 settings.json。
pub fn load_wechat_settings() -> astrabar::core::wechat::WeChatSettings {
    astrabar::core::wechat::WeChatSettings::load(
        &config_path_for("settings.json"),
        wechat_profiles_dir(),
    )
}

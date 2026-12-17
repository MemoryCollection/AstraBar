//! 顶部胶囊页：外观、展开区字号、整体缩放、Dock 去重。

use dioxus::prelude::*;

use crate::components::{btn, hint, pct_box, section, toggle};
use crate::state::{parse_percent, SettingsState};

pub fn view() -> Element {
    let mut st = use_context::<Signal<SettingsState>>();
    let s = st.read();
    let theme = s.general.ui_theme.clone();
    let style = s.general.capsule_style.clone();
    let dedupe = s.general.dock_dedupe_tray_windows;
    let font_pct = s.pct[1];
    let scale_pct = s.pct[2];
    drop(s);

    rsx! {
        {section("入口与交互", rsx! {
            {hint("右键顶部胶囊打开设置窗口；点击芯片展开对应模块，点其他芯片直接切换。")}
        })}
        {section("外观主题", rsx! {
            {hint("经典为现有样式；玻璃是渐变底材加上沿高光的透亮风格；拟态在其上叠更强的彩色渐变与高光。三者同时作用于顶部胶囊与 Dock，点「应用」后约 2 秒生效。")}
            div { class: "row",
                {btn("经典", theme == "classic", false, move |_| st.write().general.ui_theme = "classic".into())}
                {btn("玻璃", theme == "glass", false, move |_| st.write().general.ui_theme = "glass".into())}
                {btn("拟态", theme == "morphism", false, move |_| st.write().general.ui_theme = "morphism".into())}
            }
        })}
        {section("胶囊外观", rsx! {
            {hint("吸顶贴边无间距；胶囊距顶 6px。修改后点「应用」生效。")}
            div { class: "row",
                {btn("吸顶（贴边）", style == "sticky", false, move |_| st.write().general.capsule_style = "sticky".into())}
                {btn("胶囊（距顶 6px）", style == "capsule", false, move |_| st.write().general.capsule_style = "capsule".into())}
            }
        })}
        {section("展开区字号", rsx! {
            {pct_box("字号倍率", "仅影响展开区，首行不变", font_pct, move |e| {
                let v = parse_percent(&e.value()).unwrap_or(100);
                let mut s = st.write();
                s.pct[1] = v;
                s.sync_percent();
            })}
        })}
        {section("整体缩放", rsx! {
            {pct_box("显示倍率", "收起态、展开面板与字体等比缩放", scale_pct, move |e| {
                let v = parse_percent(&e.value()).unwrap_or(100);
                let mut s = st.write();
                s.pct[2] = v;
                s.sync_percent();
            })}
        })}
        {section("Dock", rsx! {
            {toggle("托盘与运行图标去重", "按 PID 匹配，多开实例互不影响", dedupe,
                move |_| {
                    let mut s = st.write();
                    s.general.dock_dedupe_tray_windows = !s.general.dock_dedupe_tray_windows;
                })}
        })}
    }
}

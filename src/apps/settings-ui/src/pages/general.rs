//! 常规页：系统开关、胶囊模块、托盘协议、界面缩放。

use dioxus::prelude::*;

use crate::components::{btn, hint, section, toggle};
use crate::state::{system_dpi, system_scale, SettingsState};

pub fn view() -> Element {
    let mut st = use_context::<Signal<SettingsState>>();
    let s = st.read();
    let winkey = s.general.takeover_win_key;
    let auto_brightness = s.general.auto_brightness;
    let weather = s.modules.weather;
    let mail = s.modules.mail;
    let dpi = s.general.settings_follow_system_dpi;
    let main_dpi = s.general.main_follow_system_dpi;
    let banner_dpi = s.general.banner_follow_system_dpi;
    let hover = s.general.hover_mode.clone();
    let color_mode = s.general.color_mode.clone();
    drop(s);

    rsx! {
        {section("系统", rsx! {
            {toggle("接管 Win 键", "单独按 Win 打开开始菜单，组合键照常", winkey,
                move |_| { let mut s = st.write(); s.general.takeover_win_key = !s.general.takeover_win_key; })}
            {toggle("自动亮度", "9:00–19:00 按时间曲线调节内屏亮度，最低 75%；手动改过亮度后暂停 30 分钟。点「应用」生效", auto_brightness,
                move |_| { let mut s = st.write(); s.general.auto_brightness = !s.general.auto_brightness; })}
        })}
        {section("明暗主题", rsx! {
            {hint("作用于所有窗口：顶部胶囊、Dock、开始菜单、通知与各个子窗口。跟随系统会随 Windows 主题自动切换。点「应用」保存，约 2 秒后生效。")}
            div { class: "row",
                {btn("跟随系统", color_mode == "system", false, move |_| st.write().general.color_mode = "system".into())}
                {btn("深色", color_mode == "dark", false, move |_| st.write().general.color_mode = "dark".into())}
                {btn("浅色", color_mode == "light", false, move |_| st.write().general.color_mode = "light".into())}
            }
        })}
        {section("顶部胶囊模块", rsx! {
            {toggle("天气", "首行显示天气芯片", weather,
                move |_| { let mut s = st.write(); s.modules.weather = !s.modules.weather; })}
            {toggle("邮箱", "有未读时首行显示邮箱芯片", mail,
                move |_| { let mut s = st.write(); s.modules.mail = !s.modules.mail; })}
        })}
        {section("托盘悬停协议", rsx! {
            {hint("v3 无坐标；v4 带坐标并补发离开事件，默认 v4。微信 4.x 用 v4；Qt 微信浮窗异常时切回 v3。")}
            div { class: "row",
                {btn("v3", hover == "legacy", false, move |_| st.write().general.hover_mode = "legacy".into())}
                {btn("v4", hover == "orbit", false, move |_| st.write().general.hover_mode = "orbit".into())}
            }
        })}
        {section("界面缩放", rsx! {
            {toggle("主界面跟随系统 DPI", "开启后 Dock 与顶部胶囊随 Windows 显示缩放自动重算；关闭时锁定当前尺寸，重启或改缩放都不变。点「应用」后约 2 秒生效", main_dpi,
                move |_| {
                    let mut s = st.write();
                    s.general.main_follow_system_dpi = !s.general.main_follow_system_dpi;
                    if !s.general.main_follow_system_dpi {
                        s.general.main_fixed_scale = system_scale(system_dpi());
                    }
                })}
            {toggle("通知横幅跟随系统 DPI", "开启后通知卡片按 Windows 显示缩放重建；关闭时锁定当前尺寸，重启或改缩放都不变。点「应用」后约 2 秒生效", banner_dpi,
                move |_| {
                    let mut s = st.write();
                    s.general.banner_follow_system_dpi = !s.general.banner_follow_system_dpi;
                    if !s.general.banner_follow_system_dpi {
                        s.general.banner_fixed_scale = system_scale(system_dpi());
                    }
                })}
            {toggle("设置窗口跟随系统缩放", "开启后仅设置窗口内容按 Windows 显示缩放放大，不影响 Dock 与胶囊；关闭后固定设计尺寸。窗口尺寸需重新打开设置生效", dpi,
                move |_| { let mut s = st.write(); s.general.settings_follow_system_dpi = !s.general.settings_follow_system_dpi; s.refresh_dpi_zoom(); })}
        })}
        {section("关于", rsx! {
            {hint("星坞（AstraBar）· 低占用的桌面能力层。")}
        })}
    }
}

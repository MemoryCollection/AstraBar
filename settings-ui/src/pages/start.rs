//! 开始菜单页：固定应用列表与添加。

use dioxus::prelude::*;

use crate::actions;
use crate::components::{btn, hint, section};
use crate::state::SettingsState;

pub fn view() -> Element {
    let st = use_context::<Signal<SettingsState>>();
    let s = st.read();
    let pins: Vec<(usize, String, String)> = s.start_pins.iter().enumerate()
        .map(|(i, p)| (i, p.name.clone(), p.path.clone())).collect();
    let status = s.start_status.clone();
    drop(s);

    rsx! {
        {section("固定应用", rsx! {
            {hint("固定应用显示在菜单上半部分，无需重启。")}
            for (i, name, path) in pins {
                div { key: "start-{i}", class: "row",
                    span { class: "row-name", "{name}" }
                    span { class: "row-path", "{path}" }
                    {btn("↑", false, true, move |_| actions::move_pin(st, i, -1))}
                    {btn("↓", false, true, move |_| actions::move_pin(st, i, 1))}
                    {btn("移除", false, true, move |_| actions::remove_pin(st, i))}
                }
            }
        })}
        {section("添加应用", rsx! {
            {hint("点击「选择应用」从对话框挑 exe 或 .lnk；快捷方式会解析成目标程序保存。")}
            div { class: "row",
                {btn("选择应用", false, false, move |_| {
                    let path = crate::file_dialog::pick_file(
                        "选择要固定的应用（exe 或快捷方式）",
                        &[("程序与快捷方式", "*.exe;*.lnk"), ("程序", "*.exe"), ("快捷方式", "*.lnk")],
                    );
                    if let Some(path) = path {
                        actions::add_pin_path(st, path);
                    }
                })}
                span { class: "status", "{status}" }
            }
        })}
    }
}

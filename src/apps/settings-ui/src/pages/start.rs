//! 开始菜单页：固定应用列表与添加。

use dioxus::prelude::*;

use crate::actions;
use crate::components::{btn, hint, section, toggle};
use crate::state::SettingsState;

pub fn view() -> Element {
    let mut st = use_context::<Signal<SettingsState>>();
    let s = st.read();
    let pins: Vec<(usize, String, String, bool)> = s.start_pins.iter().enumerate()
        .map(|(i, p)| (i, p.name.clone(), p.path.clone(), p.run_as_admin)).collect();
    let status = s.start_status.clone();
    let admin_next = s.start_admin_next;
    drop(s);

    rsx! {
        {section("固定应用", rsx! {
            {hint("固定应用显示在菜单上半部分，无需重启。")}
            for (i, name, path, admin) in pins {
                div { key: "start-{i}", class: "row",
                    span { class: "row-name", "{name}" }
                    span { class: "row-path", "{path}" }
                    {btn("管理员", admin, true, move |_| actions::toggle_pin_admin(st, i))}
                    {btn("↑", false, true, move |_| actions::move_pin(st, i, -1))}
                    {btn("↓", false, true, move |_| actions::move_pin(st, i, 1))}
                    {btn("移除", false, true, move |_| actions::remove_pin(st, i))}
                }
            }
        })}
        {section("添加应用", rsx! {
            {hint("点击「选择应用」挑 exe / .lnk / .py；快捷方式解析成目标程序保存，.py 固定后点击会用本机 Python 解释器执行。")}
            {toggle("以管理员身份运行", "新添加的应用点击时弹 UAC 提权；已有项可用上方「管理员」按钮单独切换", admin_next,
                move |_| {
                    let mut s = st.write();
                    s.start_admin_next = !s.start_admin_next;
                })}
            div { class: "row",
                {btn("选择应用 / 脚本", false, false, move |_| {
                    let path = crate::file_dialog::pick_file(
                        "选择要固定的应用或 Python 脚本",
                        &[
                            ("程序、快捷方式与脚本", "*.exe;*.lnk;*.py;*.pyw"),
                            ("程序", "*.exe"),
                            ("快捷方式", "*.lnk"),
                            ("Python 脚本", "*.py;*.pyw"),
                        ],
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

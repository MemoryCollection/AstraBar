//! Dock 页：显示缩放、托盘图标显隐、固定项移除。

use dioxus::prelude::*;

use crate::components::{btn, hint, pct_box, section};
use crate::state::{parse_percent, SettingsState};

pub fn view() -> Element {
    let mut st = use_context::<Signal<SettingsState>>();
    let s = st.read();
    let scale_pct = s.pct[3];
    let tray: Vec<(usize, String, bool)> = s.tray_rows.iter().enumerate()
        .map(|(i, r)| (i, r.name.clone(), r.hidden)).collect();
    let pins: Vec<(usize, String)> = s.dock.pinned.iter().enumerate()
        .map(|(i, p)| {
            let name = std::path::Path::new(p).file_stem()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.clone());
            (i, name)
        })
        .collect();
    drop(s);

    rsx! {
        {section("显示缩放", rsx! {
            {pct_box("Dock 倍率", "高度、槽位与图标等比缩放", scale_pct, move |e| {
                let v = parse_percent(&e.value()).unwrap_or(100);
                let mut s = st.write();
                s.pct[3] = v;
                s.sync_percent();
            })}
        })}
        {section("托盘图标", rsx! {
            {hint("顺序请在 Dock 上拖动调整；此处可显示或隐藏单个图标。")}
            for (i, name, hidden) in tray {
                div { key: "tray-{i}", class: "row",
                    span { class: "row-name", "{name}" }
                    {btn(if hidden { "显示" } else { "隐藏" }, false, true, move |_| {
                        let mut s = st.write();
                        if let Some(r) = s.tray_rows.get_mut(i) { r.hidden = !r.hidden; }
                    })}
                }
            }
            div { class: "row",
                {btn("全部显示", false, false, move |_| {
                    let mut s = st.write();
                    for r in &mut s.tray_rows { r.hidden = false; }
                })}
                {btn("重置顺序", false, false, move |_| st.write().tray_rows.clear())}
            }
        })}
        {section("固定在 Dock", rsx! {
            {hint("右键运行程序格固定；未运行时点击启动。")}
            for (i, name) in pins {
                div { key: "pin-{i}", class: "row",
                    span { class: "row-name", "{name}" }
                    {btn("移除", false, true, move |_| {
                        let mut s = st.write();
                        if i < s.dock.pinned.len() { s.dock.pinned.remove(i); }
                    })}
                }
            }
        })}
    }
}

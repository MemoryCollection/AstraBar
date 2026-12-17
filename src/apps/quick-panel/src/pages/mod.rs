//! 面板共用的小图形：Wi-Fi 图标与信号条。
//! 用内联 SVG 而不是 ▂▃▄ / 📶 这类字符——方块字符在小字号下会连成一坨，
//! emoji 又是彩色位图，两者放到深色 UI 里都显脏。

use dioxus::prelude::*;

pub mod home;

/// 信号强度（0~100）对应的格数：共 4 格，低于 2 格用琥珀色提示。
fn level_of(percent: u32) -> usize {
    match percent {
        85.. => 4,
        60..=84 => 3,
        35..=59 => 2,
        12..=34 => 1,
        _ => 0,
    }
}

/// 4 格信号条。
#[component]
pub fn SignalIcon(percent: u32) -> Element {
    let level = level_of(percent);
    let color = if level <= 1 { "var(--ab-warning)" } else { "var(--ab-signal-bar)" };
    rsx! {
        svg {
            class: "sig",
            view_box: "0 0 15 12", width: "15", height: "12",
            for i in 0..4usize {
                rect {
                    x: "{i * 4}",
                    y: "{12 - (4 + i * 2)}",
                    width: "3",
                    height: "{4 + i * 2}",
                    rx: "1",
                    fill: if i < level { color } else { "var(--ab-line-strong)" },
                }
            }
        }
    }
}

/// Wi-Fi 弧形图标，替代彩色 emoji 📶。
#[component]
pub fn WifiGlyph() -> Element {
    rsx! {
        svg {
            class: "wifi-glyph",
            view_box: "0 0 20 16", width: "17", height: "14",
            fill: "none", stroke: "var(--ab-signal-bar)", stroke_width: "1.7",
            stroke_linecap: "round",
            path { d: "M1.6 6.4 A 12 12 0 0 1 18.4 6.4" }
            path { d: "M4.8 10.1 A 7.4 7.4 0 0 1 15.2 10.1" }
            path { d: "M8.2 13.3 A 3.4 3.4 0 0 1 11.8 13.3" }
        }
    }
}

//! 快速设置面板（单页）：亮度、音量、电源模式，下面是可直接操作的 Wi-Fi 列表。

use dioxus::prelude::*;

use astrabar::core::system::power::PowerMode;

use crate::actions;
use crate::pages::{SignalIcon, WifiGlyph};
use crate::state::PanelState;

pub fn view() -> Element {
    let mut st = use_context::<Signal<PanelState>>();
    let s = st.read();
    let brightness = s.brightness;
    let volume = s.volume;
    let mode = s.power.mode;
    let on_ac = s.power.on_ac;
    let battery = s.power.battery_percent;
    let battery_available = s.power.battery_available;
    let wifi = s.wifi.clone();
    let password_for = s.password_for.clone();
    let password = s.password.clone();
    let notice = s.notice.clone();
    let scanning = s.scanning;
    drop(s);

    // rsx 只有「文本节点 / 属性值」里的字面量会做插值，`if` 分支里的字面量是普通 &str，
    // 所以这里先拼好标签，避免直接写 "{battery}%" 结果原样显示。
    let power_label = if battery_available {
        if on_ac {
            format!("已接电源 · {battery}%")
        } else {
            format!("电池 · {battery}%")
        }
    } else if on_ac {
        "已接电源".to_string()
    } else {
        "电池".to_string()
    };

    let connected = wifi.connected_ssid.clone();
    let wifi_label = if connected.is_empty() {
        "未连接".to_string()
    } else {
        connected.clone()
    };
    let wifi_signal = wifi.networks.iter().find(|n| n.connected).map(|n| n.signal);

    // 未配置 profile 的网络排后面，方便先看已知网络。
    let mut networks = wifi.networks.clone();
    networks.sort_by_key(|n| !n.has_profile);

    let modes = [
        (PowerMode::BestEfficiency, "最佳能效"),
        (PowerMode::Balanced, "平衡"),
        (PowerMode::BestPerformance, "最佳性能"),
    ];

    rsx! {
        div { class: "grid",
            div { class: "card",
                div { class: "card-head",
                    span { class: "icon", "☀" }
                    b { "亮度" }
                    span { class: "value", "{brightness.percent}%" }
                }
                input {
                    r#type: "range", min: "0", max: "100", step: "1",
                    value: "{brightness.percent}",
                    disabled: !brightness.available,
                    oninput: move |e| {
                        if let Ok(v) = e.value().parse::<u8>() {
                            actions::set_brightness(st, v);
                        }
                    },
                }
            }
            div { class: "card",
                div { class: "card-head",
                    button {
                        class: if volume.muted { "icon toggle muted" } else { "icon toggle" },
                        title: if volume.muted { "取消静音" } else { "静音" },
                        onclick: move |_| actions::toggle_mute(st),
                        if volume.muted { "🔇" } else { "🔊" }
                    }
                    b { "音量" }
                    span { class: "value",
                        if volume.muted {
                            span { class: "muted-tag", "静音" }
                        }
                        "{(volume.level * 100.0).round() as u8}%"
                    }
                }
                input {
                    r#type: "range", min: "0", max: "100", step: "1",
                    value: "{(volume.level * 100.0).round() as u8}",
                    oninput: move |e| {
                        if let Ok(v) = e.value().parse::<f32>() {
                            actions::set_volume(st, v / 100.0);
                        }
                    },
                }
            }
            div { class: "card wide",
                div { class: "card-head",
                    span { class: "icon", "⚡" }
                    b { "电源模式" }
                    span { class: "value", "{power_label}" }
                }
                div { class: "seg",
                    for (value, label) in modes {
                        button {
                            key: "{label}",
                            class: if mode == value { "on" } else { "" },
                            onclick: move |_| actions::set_power_mode(st, value),
                            "{label}"
                        }
                    }
                }
            }
        }
        div { class: "card wide wifi-card",
            div { class: "card-head",
                WifiGlyph {}
                b { "Wi-Fi" }
                span { class: "value",
                    if let Some(sig) = wifi_signal {
                        SignalIcon { percent: sig }
                    }
                    "{wifi_label}"
                }
                button {
                    class: "icon-btn",
                    title: "扫描附近的 Wi-Fi",
                    onclick: move |_| actions::scan_wifi(st),
                    if scanning { "…" } else { "⟳" }
                }
            }
            if let Some(ssid) = password_for {
                div { class: "pwd-box",
                    div { class: "sub", "连接到 {ssid}" }
                    div { class: "input-row",
                        input {
                            r#type: "password", placeholder: "输入 Wi-Fi 密码",
                            value: "{password}",
                            oninput: move |e| st.write().password = e.value(),
                        }
                        button {
                            class: "btn primary",
                            onclick: move |_| {
                                let s = st.read();
                                let name = s.password_for.clone().unwrap_or_default();
                                let pwd = s.password.clone();
                                drop(s);
                                if name.is_empty() { return; }
                                actions::connect_wifi(st, name, Some(pwd));
                            },
                            "连接"
                        }
                        button { class: "btn", onclick: move |_| {
                            let mut s = st.write();
                            s.password_for = None;
                            s.password.clear();
                        }, "取消" }
                    }
                }
            }
            if !wifi.error.is_empty() {
                div { class: "sub", "{wifi.error}" }
            }
            if networks.is_empty() {
                div { class: "empty",
                    if scanning { "正在扫描 Wi-Fi…" } else { "没有发现可用网络，点右上角 ⟳ 重试" }
                }
            }
            div { class: "net-list",
                for net in networks {
                    div {
                        key: "{net.ssid}",
                        class: if net.connected { "net connected" } else { "net" },
                        onclick: move |_| {
                            if net.connected {
                                actions::disconnect_wifi(st);
                            } else if net.has_profile {
                                actions::connect_wifi(st, net.ssid.clone(), None);
                            } else {
                                let mut s = st.write();
                                s.password_for = Some(net.ssid.clone());
                                s.password.clear();
                            }
                        },
                        SignalIcon { percent: net.signal }
                        span { class: "net-name", "{net.ssid}" }
                        if net.connected {
                            span { class: "tag", "已连接" }
                        } else if net.secured {
                            span { class: "tag", "🔒" }
                        }
                        span { class: "tag", "{net.signal}%" }
                    }
                }
            }
        }
        div { class: "foot",
            span { class: "notice", "{notice}" }
        }
    }
}

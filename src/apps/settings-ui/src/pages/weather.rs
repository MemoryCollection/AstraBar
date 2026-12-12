//! 天气页：和风凭据、密钥、连通测试、城市定位与 WiFi 自动切换。

use dioxus::prelude::*;

use crate::actions;
use crate::components::{btn, field, hint, section, status, toggle};
use crate::state::SettingsState;

pub fn view() -> Element {
    let mut st = use_context::<Signal<SettingsState>>();

    // 进入天气页时检测当前 WiFi，并把待绑定定位初始化为当前 location。
    use_hook(|| {
        actions::detect_wifi(st);
        let mut s = st.write();
        if s.wifi_bind_location.is_empty() {
            s.wifi_bind_location = s.weather.location.clone();
        }
    });

    let s = st.read();
    let kid = s.weather.kid.clone();
    let sub = s.weather.sub.clone();
    let host = s.weather.host.clone();
    let location = s.weather.location.clone();
    let search = s.city_search.clone();
    let msg = s.weather_status.clone();
    let cities: Vec<(String, String)> = s.city_rows.iter().map(|(l, i)| (i.clone(), l.clone())).collect();
    let ssid = s.current_ssid.clone();
    let bind_location = s.wifi_bind_location.clone();
    let wifi_enabled = s.wifi.enabled;
    let bindings: Vec<(usize, String, String)> = s.wifi.bindings.iter().enumerate()
        .map(|(i, b)| {
            let display = if b.label.is_empty() {
                b.location.clone()
            } else {
                format!("{} · {}", b.label, b.location)
            };
            (i, b.ssid.clone(), display)
        })
        .collect();
    drop(s);

    rsx! {
        {section("和风天气凭据", rsx! {
            div { class: "grid2",
                {field("凭据 ID（kid）", kid, false, move |e| st.write().weather.kid = e.value())}
                {field("项目 ID（sub）", sub, false, move |e| st.write().weather.sub = e.value())}
            }
            div { class: "grid2",
                {field("API Host", host, false, move |e| st.write().weather.host = e.value())}
                {field("Location ID", location, false, move |e| st.write().weather.location = e.value())}
            }
            {hint("密钥对固定保存在主程序 data 目录，无需填写路径；生成后复制公钥上传和风控制台。")}
            div { class: "row",
                {btn("生成密钥对", false, false, move |_| actions::generate_keys(st))}
                {btn("复制公钥", false, false, move |_| actions::copy_public_key(st))}
                {btn("测试连接", false, false, move |_| actions::test_weather(st))}
            }
            {status(&msg)}
        })}
        {section("定位", rsx! {
            div { class: "field",
                span { class: "label", "搜索城市 / 拼音 / LocationID" }
                div { class: "locate-row",
                    input {
                        r#type: "text",
                        value: "{search}",
                        oninput: move |e| st.write().city_search = e.value(),
                    }
                    {btn("搜索", false, false, move |_| actions::search_city(st))}
                    {btn("自动定位", false, false, move |_| actions::auto_locate(st))}
                }
            }
            for (id, label) in cities {
                div {
                    key: "city-{id}",
                    class: "row",
                    onclick: move |_| {
                        let mut s = st.write();
                        s.weather.location = id.clone();
                        s.wifi_bind_location = id.clone();
                        s.weather_status = "已选择城市，点「应用」保存".into();
                    },
                    span { class: "row-name", "{label}  ·  {id}" }
                }
            }
            {hint("按 IP 粗定位后反查 Location ID。")}
        })}
        {section("按 WiFi 自动切换定位", rsx! {
            {toggle("启用", "连到已绑定的 WiFi 时自动用该定位，离开后恢复默认", wifi_enabled,
                move |_| actions::toggle_wifi_auto(st))}
            div { class: "row",
                span { class: "row-name", "当前 WiFi：{ssid}" }
                {btn("刷新", false, true, move |_| actions::detect_wifi(st))}
            }
            div { class: "field",
                span { class: "label", "WiFi 名（SSID）" }
                div { class: "locate-row",
                    input {
                        r#type: "text",
                        value: "{ssid}",
                        oninput: move |e| st.write().current_ssid = e.value(),
                    }
                }
            }
            div { class: "field",
                span { class: "label", "绑定到定位（Location ID）" }
                div { class: "locate-row",
                    input {
                        r#type: "text",
                        value: "{bind_location}",
                        oninput: move |e| st.write().wifi_bind_location = e.value(),
                    }
                    {btn("绑定当前 WiFi", false, false, move |_| {
                        let (ssid, location) = {
                            let s = st.read();
                            (s.current_ssid.clone(), s.wifi_bind_location.clone())
                        };
                        actions::bind_wifi(st, ssid, location);
                    })}
                }
            }
            for (i, bssid, display) in bindings {
                div {
                    key: "wifi-bind-{i}",
                    class: "row",
                    span { class: "row-name", "{bssid}  →  {display}" }
                    {btn("删除", false, true, move |_| actions::remove_wifi_binding(st, i))}
                }
            }
            {hint("同名 WiFi 只保留一条绑定；绑定即时生效，无需点「应用」。未启用或离开已绑定 WiFi 时用上方默认 Location ID。")}
        })}
    }
}

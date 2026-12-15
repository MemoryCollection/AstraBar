//! 复用型 UI 片段：卡片、按钮、开关、输入框、百分比控件。
//! 接受普通闭包并在内部包成 Dioxus Callback，调用点写法更轻。

use astrabar_ui_style::slider::Slider;
use dioxus::prelude::*;

pub fn section(title: &str, children: Element) -> Element {
    rsx! {
        div { class: "section",
            h3 { "{title}" }
            {children}
        }
    }
}

pub fn hint(text: &str) -> Element {
    rsx! { div { class: "hint", "{text}" } }
}

pub fn status(text: &str) -> Element {
    rsx! { div { class: "status", "{text}" } }
}

pub fn btn<F: FnMut(()) + 'static>(
    label: &str,
    active: bool,
    compact: bool,
    onclick: F,
) -> Element {
    let mut onclick = onclick;
    let cb = Callback::new(move |_| onclick(()));
    let class = if active {
        if compact { "btn compact active" } else { "btn active" }
    } else if compact {
        "btn compact"
    } else {
        "btn"
    };
    rsx! {
        button { class: "{class}", onclick: move |_| cb.call(()), "{label}" }
    }
}

pub fn toggle<F: FnMut(()) + 'static>(
    title: &str,
    desc: &str,
    checked: bool,
    onclick: F,
) -> Element {
    let mut onclick = onclick;
    let cb = Callback::new(move |_| onclick(()));
    let class = if checked { "switch on" } else { "switch" };
    rsx! {
        div { class: "toggle", onclick: move |_| cb.call(()),
            div { class: "{class}" }
            div { class: "toggle-text",
                b { "{title}" }
                span { "{desc}" }
            }
        }
    }
}

pub fn field<F: FnMut(FormEvent) + 'static>(
    label: &str,
    value: String,
    secret: bool,
    oninput: F,
) -> Element {
    let mut oninput = oninput;
    let cb = Callback::new(move |e: FormEvent| oninput(e));
    let typ = if secret { "password" } else { "text" };
    rsx! {
        div { class: "field",
            span { class: "label", "{label}" }
            input {
                r#type: "{typ}",
                value: "{value}",
                oninput: move |e| cb.call(e),
            }
        }
    }
}

pub fn pct_box<F: FnMut(FormEvent) + 'static>(
    title: &str,
    desc: &str,
    value: i32,
    oninput: F,
) -> Element {
    let mut oninput = oninput;
    let cb = Callback::new(move |e: FormEvent| oninput(e));
    rsx! {
        div { class: "field",
            div { class: "pct-row",
                span { class: "label", "{title}" }
                span { class: "hint", "{desc}" }
            }
            div { class: "pct-row",
                Slider {
                    value: value, min: 70, max: 200,
                    oninput: move |e: FormEvent| cb.call(e),
                }
                input {
                    r#type: "number", min: "70", max: "200", step: "5",
                    value: "{value}",
                    oninput: move |e| cb.call(e),
                }
            }
        }
    }
}

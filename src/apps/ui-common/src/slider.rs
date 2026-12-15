//! 通用滑块：所有 Dioxus/WebView2 子窗口的 range 输入统一走这里。
//!
//! 默认一格 ±5（step=5）：拖动或键盘方向键每次增减 5，避免各处重复写 step。
//! 事件接口与原生 `<input type="range">` 一致（回调里用 `e.value()` 读新值），
//! 外观仍由各窗口自己的 CSS（input[type=range]）决定，这里只统一交互行为。

use dioxus::prelude::*;

#[derive(Props, Clone, PartialEq)]
pub struct SliderProps {
    /// 当前值。
    pub value: i32,
    /// 最小值，默认 0。
    #[props(default = 0)]
    pub min: i32,
    /// 最大值，默认 100。
    #[props(default = 100)]
    pub max: i32,
    /// 每格步长，默认 5：拖动或方向键一次增减 5。
    #[props(default = 5)]
    pub step: i32,
    /// 是否禁用，默认否。
    #[props(default)]
    pub disabled: bool,
    /// 值变化回调，参数与原生 input 事件一致（用 `e.value()` 取新值）。
    pub oninput: Callback<FormEvent>,
}

/// 通用滑块组件。渲染原生 range 输入并把事件原样透传给 oninput。
#[component]
pub fn Slider(props: SliderProps) -> Element {
    rsx! {
        input {
            r#type: "range",
            min: "{props.min}",
            max: "{props.max}",
            step: "{props.step}",
            value: "{props.value}",
            disabled: props.disabled,
            oninput: move |e| props.oninput.call(e),
        }
    }
}

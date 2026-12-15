//! 通用自绘标题栏：拖动、最小化、关闭、标题与状态显示。
//! 各 Dioxus 子程序隐藏原生标题栏（with_decorations(false)）后统一使用本组件。

use dioxus::desktop::tao::platform::windows::WindowExtWindows;
use dioxus::prelude::*;

#[derive(Props, Clone, PartialEq)]
pub struct TitleBarProps {
    /// 窗口标题。
    pub title: String,
    /// 状态栏文字（如同步信息），可为空。
    #[props(default)]
    pub status: String,
    /// 状态指示点是否为「在线/正常」。
    #[props(default = true)]
    pub online: bool,
}

/// 通用标题栏组件。放在根节点最上方，下面的内容区用 flex:1 容器承载。
#[component]
pub fn TitleBar(props: TitleBarProps) -> Element {
    rsx! {
        div {
            class: "titlebar",
            // 整条可拖动；双击最大化/还原（补回原生 caption 的行为）；
            // 按钮上单独 stop_propagation 避免误拖动/误最大化。
            onmousedown: move |_| dioxus::desktop::window().drag(),
            ondoubleclick: move |_| toggle_maximize(),
            span { class: "tb-title", "{props.title}" }
            if !props.status.is_empty() {
                span { class: "tb-status",
                    i { class: if props.online { "status-dot" } else { "status-dot off" } }
                    "{props.status}"
                }
            }
            span { class: "tb-spacer" }
            button {
                class: "tb-btn", title: "最小化",
                onmousedown: move |e| e.stop_propagation(),
                ondoubleclick: move |e| e.stop_propagation(),
                onclick: move |_| minimize(),
                "─"
            }
            button {
                class: "tb-btn close", title: "关闭",
                onmousedown: move |e| e.stop_propagation(),
                ondoubleclick: move |e| e.stop_propagation(),
                onclick: move |_| dioxus::desktop::window().close(),
                "×"
            }
        }
    }
}

/// 供自绘顶栏复用（邮箱窗口直接用顶栏承担标题栏职责）。
pub fn minimize() {
    let hwnd = dioxus::desktop::window().hwnd();
    if hwnd == 0 {
        return;
    }
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_MINIMIZE};
    unsafe {
        let _ = ShowWindow(HWND(hwnd as *mut std::ffi::c_void), SW_MINIMIZE);
    }
}

/// 双击标题栏：最大化 / 还原切换，补回隐藏原生 caption 后丢失的行为。
/// 供自绘顶栏复用。
pub fn toggle_maximize() {
    let hwnd = dioxus::desktop::window().hwnd();
    if hwnd == 0 {
        return;
    }
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsZoomed, ShowWindow, SW_MAXIMIZE, SW_RESTORE,
    };
    unsafe {
        let h = HWND(hwnd as *mut std::ffi::c_void);
        let cmd = if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE };
        let _ = ShowWindow(h, cmd);
    }
}

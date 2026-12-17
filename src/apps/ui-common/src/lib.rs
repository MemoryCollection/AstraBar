//! 星坞 Dioxus/WebView2 子程序共享的基础样式与通用自绘标题栏。
//!
//! 视觉取值来自 `tokens`：所有窗口共用同一份明暗双套设计令牌，避免同一语义
//! 在不同窗口写成不同色。这里放所有窗口都需要的通用规则：滚动条、输入控件
//! 重置、选区颜色、自绘标题栏。注入顺序必须是「令牌变量 + 共享样式在前，
//! 窗口样式在后」，这样各窗口仍可用更具体的选择器覆盖基础规则。
//!
//! 自绘标题栏用法：窗口 `.with_decorations(false)`，在根节点顶部放
//! `titlebar::TitleBar { title, status, online }`，内容区用一个 flex:1 的容器承载。

/// 所有 Dioxus/WebView2 窗口共用的基础 CSS。颜色与圆角只引用 `tokens` 变量。
pub const COMMON_STYLE: &str = r#"
/* —— 通用重置 —— */
* { box-sizing: border-box; }
html, body { margin: 0; }
button, input, textarea { font-family: inherit; font-size: inherit; color: inherit; }
input, textarea { user-select: text; caret-color: var(--ab-signal-bar); }
textarea { resize: vertical; }
::selection { background: var(--ab-selection); color: var(--ab-text); }

/* —— 滚动条 —— */
/* 标准属性：Firefox 与新版 Chromium；WebKit 伪元素：WebView2/旧版 Chromium。 */
*, *::before, *::after {
    scrollbar-width: thin;
    scrollbar-color: var(--ab-scroll-thumb) transparent;
}
::-webkit-scrollbar { width: 10px; height: 10px; }
::-webkit-scrollbar-track { background: transparent; }
::-webkit-scrollbar-thumb {
    background: var(--ab-scroll-thumb);
    border: 2px solid transparent;
    border-radius: var(--ab-r-md);
    background-clip: padding-box;
}
::-webkit-scrollbar-thumb:hover {
    background: var(--ab-scroll-thumb-hover);
    border: 2px solid transparent;
    background-clip: padding-box;
}
::-webkit-scrollbar-thumb:active {
    background: var(--ab-signal-bar);
    border: 2px solid transparent;
    background-clip: padding-box;
}
::-webkit-scrollbar-corner { background: transparent; }

/* 多行输入里的滚动条更窄，避免挤占本来就不宽的编辑区。 */
textarea::-webkit-scrollbar { width: 8px; height: 8px; }
textarea::-webkit-scrollbar-thumb { background: var(--ab-scroll-thumb-hover); }
textarea::-webkit-scrollbar-thumb:hover { background: var(--ab-signal-line); }

/* —— 通用自绘标题栏 —— */
.titlebar {
    height: 36px; flex: 0 0 36px; display: flex; align-items: center;
    padding-left: 12px; background: var(--ab-surface-alt);
    border-bottom: 1px solid var(--ab-line);
    user-select: none;
}
.tb-title { font-size: 12px; font-weight: 600; color: var(--ab-text); white-space: nowrap; }
.tb-status {
    margin-left: 14px; min-width: 0; display: flex; align-items: center; gap: 6px;
    font-size: 11px; color: var(--ab-text-subtle); white-space: nowrap;
    overflow: hidden; text-overflow: ellipsis;
}
.tb-spacer { flex: 1; }
.tb-btn {
    width: 36px; height: 36px; flex: 0 0 36px; border: 0; background: transparent;
    color: var(--ab-text-muted); cursor: default; font-size: 14px; line-height: 1;
    display: flex; align-items: center; justify-content: center;
}
.tb-btn:hover { background: var(--ab-surface-hover); color: var(--ab-text); }
.tb-btn.close:hover { background: var(--ab-danger-hover); color: var(--ab-on-signal); }
.status-dot { width: 6px; height: 6px; border-radius: 50%; background: var(--ab-success); flex: 0 0 6px; }
.status-dot.off { background: var(--ab-status-dim); }
"#;

pub mod slider;
pub mod theme;
pub mod titlebar;
pub mod window_fit;

/// 设计令牌实现在零依赖的 `astrabar-tokens` crate 中；此处 re-export 保持
/// `astrabar_ui_style::tokens::*` 的旧路径可用，调用方无需改动。
pub use astrabar_tokens as tokens;

/// 把令牌变量、共享样式放在窗口自身样式之前，返回可直接注入 `<style>` 的字符串。
/// 后注入的窗口样式优先级更高，仍可覆盖这里的通用规则。深色为默认主题。
pub fn with_local(local: &str) -> String {
    format!("{}\n{}\n{}", tokens::css_variables(false), COMMON_STYLE, local)
}

/// 明暗感知版本：按 `light` 注入对应的一套令牌变量，不再对整段 CSS 做 hex 翻转。
/// 每个子应用的样式表自身不区分明暗，只写 `var(--ab-*)`。
pub fn with_local_mode(local: &str, light: bool) -> String {
    format!("{}\n{}\n{}", tokens::css_variables(light), COMMON_STYLE, local)
}

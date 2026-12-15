//! 星坞 Dioxus/WebView2 子程序共享的基础样式与通用自绘标题栏。
//!
//! 各窗口仍有自己的深色主题与布局样式；这里放所有窗口都需要的通用规则：
//! 深色滚动条、输入控件重置、选区颜色、自绘标题栏。注入顺序必须是
//! 「共享样式在前，窗口样式在后」，这样各窗口仍可用更具体的选择器覆盖基础规则。
//!
//! 自绘标题栏用法：窗口 `.with_decorations(false)`，在根节点顶部放
//! `titlebar::TitleBar { title, status, online }`，内容区用一个 flex:1 的容器承载。

/// 所有 Dioxus/WebView2 窗口共用的基础 CSS。
pub const COMMON_STYLE: &str = r#"
/* —— 通用重置 —— */
* { box-sizing: border-box; }
html, body { margin: 0; }
:root { color-scheme: dark; }
button, input, textarea { font-family: inherit; font-size: inherit; color: inherit; }
input, textarea { user-select: text; caret-color: #8ab4f8; }
textarea { resize: vertical; }
::selection { background: #3d5aa8; color: #fff; }

/* —— 深色滚动条 —— */
/* 标准属性：Firefox 与新版 Chromium；WebKit 伪元素：WebView2/旧版 Chromium。 */
*, *::before, *::after {
    scrollbar-width: thin;
    scrollbar-color: #4a5062 transparent;
}
::-webkit-scrollbar { width: 10px; height: 10px; }
::-webkit-scrollbar-track { background: transparent; }
::-webkit-scrollbar-thumb {
    background: #4a5062;
    border: 2px solid transparent;
    border-radius: 8px;
    background-clip: padding-box;
}
::-webkit-scrollbar-thumb:hover {
    background: #666d85;
    border: 2px solid transparent;
    background-clip: padding-box;
}
::-webkit-scrollbar-thumb:active {
    background: #8ab4f8;
    border: 2px solid transparent;
    background-clip: padding-box;
}
::-webkit-scrollbar-corner { background: transparent; }

/* 多行输入里的滚动条更窄，避免挤占本来就不宽的编辑区。 */
textarea::-webkit-scrollbar { width: 8px; height: 8px; }
textarea::-webkit-scrollbar-thumb { background: #565d73; }
textarea::-webkit-scrollbar-thumb:hover { background: #75809b; }

/* —— 通用自绘标题栏 —— */
.titlebar {
    height: 36px; flex: 0 0 36px; display: flex; align-items: center;
    padding-left: 12px; background: #202430; border-bottom: 1px solid #31374a;
    user-select: none;
}
.tb-title { font-size: 12px; font-weight: 600; color: #cfd4e6; white-space: nowrap; }
.tb-status {
    margin-left: 14px; min-width: 0; display: flex; align-items: center; gap: 6px;
    font-size: 11px; color: #7b8198; white-space: nowrap;
    overflow: hidden; text-overflow: ellipsis;
}
.tb-spacer { flex: 1; }
.tb-btn {
    width: 36px; height: 36px; flex: 0 0 36px; border: 0; background: transparent;
    color: #9aa0b5; cursor: default; font-size: 14px; line-height: 1;
    display: flex; align-items: center; justify-content: center;
}
.tb-btn:hover { background: #2c3244; color: #e6e8f0; }
.tb-btn.close:hover { background: #c42b1c; color: #fff; }
.status-dot { width: 6px; height: 6px; border-radius: 50%; background: #4fd18b; flex: 0 0 6px; }
.status-dot.off { background: #5c6379; }
"#;

pub mod slider;
pub mod titlebar;
pub mod window_fit;

/// 把共享样式放在窗口自身样式之前，返回可直接注入 `<style>` 的字符串。
/// 后注入的窗口样式优先级更高，仍可覆盖这里的通用规则。
/// 深色原样输出，保持既有观感。
pub fn with_local(local: &str) -> String {
    format!("{COMMON_STYLE}\n{local}")
}

/// 明暗感知版本：浅色时对整段 CSS 做一次颜色映射——中性深底翻成不带色偏的浅灰、
/// 浅字翻深字；彩色按明暗分层保住对比；含白字的规则块锁定深底与白字。
/// 各子应用的样式表完全不用改，启动时按 color_mode 选 with_local / with_local_mode。
pub fn with_local_mode(local: &str, light: bool) -> String {
    let css = format!("{COMMON_STYLE}\n{local}");
    if light { theme::to_light_css(&css) } else { css }
}

pub mod theme;

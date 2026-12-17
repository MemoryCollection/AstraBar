//! 快速设置面板内联 CSS：紧凑卡片布局，深色主题，WebView2 负责字体渲染。

pub const STYLE: &str = r#"
    * { box-sizing: border-box; }
    html, body { margin: 0; height: 100%; overflow: hidden; }
    body {
        font-family: "Microsoft YaHei UI", "Segoe UI", sans-serif;
        font-size: 13px; line-height: 1.4; color: var(--ab-text);
        background: var(--ab-frame); user-select: none;
    }
    .app { display: flex; flex-direction: column; height: 100vh; padding: 14px 16px 12px; gap: 12px; }
    .title-row { display: flex; align-items: center; gap: 10px; }
    .title { font-size: 16px; font-weight: 600; flex: 1; }
    .sub { color: var(--ab-text-subtle); font-size: 11px; }
    .close {
        width: 26px; height: 26px; border: 0; border-radius: 6px; cursor: pointer;
        background: var(--ab-surface-2); color: var(--ab-text-muted); font-size: 15px; line-height: 26px; text-align: center;
    }
    .close:hover { background: var(--ab-surface-hover); }
    .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; flex: 0 0 auto; }
    .card {
        background: var(--ab-surface); border: 1px solid var(--ab-line); border-radius: 10px;
        padding: 10px 12px; display: flex; flex-direction: column; gap: 7px;
    }
    .card.wide { grid-column: 1 / -1; }
    /* 一级面板下方的 Wi-Fi 卡片吃掉剩余高度，列表在卡片内滚动。 */
    .wifi-card { flex: 1 1 auto; min-height: 0; overflow: hidden; }
    .icon-btn {
        width: 22px; height: 22px; padding: 0; flex: none;
        border: 0; border-radius: 6px; background: transparent;
        color: var(--ab-info-text); font-size: 14px; line-height: 22px; text-align: center;
        cursor: pointer; font-family: inherit;
    }
    .icon-btn:hover { background: var(--ab-line-strong); color: var(--ab-text); }
    .pwd-box {
        background: var(--ab-surface-2); border-radius: 7px; padding: 8px 9px;
        display: flex; flex-direction: column; gap: 6px; flex: none;
    }
    .card-head { display: flex; align-items: center; gap: 8px; }
    .card-head b { font-size: 13px; font-weight: 500; }
    .card-head .value {
        margin-left: auto; color: var(--ab-signal-bar); font-size: 12px;
        display: flex; align-items: center; gap: 5px;
        min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    }
    .sig, .wifi-glyph { flex: none; display: block; }
    .icon { font-size: 15px; width: 18px; text-align: center; }
    /* 卡片头上的图标可以点：音量那个点一下切静音。 */
    .icon.toggle {
        flex: none; padding: 0; border: 0; background: transparent;
        color: inherit; font-family: inherit; line-height: 18px;
        border-radius: 5px; cursor: pointer;
    }
    .icon.toggle:hover { background: var(--ab-line-strong); }
    .icon.toggle.muted { background: var(--ab-line-strong); }
    .muted-tag { color: var(--ab-warning); font-size: 11px; }
    input[type=range] {
        -webkit-appearance: none; appearance: none; width: 100%; height: 4px;
        border-radius: 2px; background: var(--ab-line-strong); outline: none; margin: 6px 0 2px;
    }
    input[type=range]::-webkit-slider-thumb {
        -webkit-appearance: none; appearance: none; width: 14px; height: 14px;
        border-radius: 50%; background: var(--ab-signal-bar); cursor: pointer; border: 0;
    }
    .seg { display: flex; gap: 5px; }
    .seg button {
        flex: 1; padding: 7px 2px; border: 1px solid var(--ab-line-strong); border-radius: 6px;
        background: var(--ab-surface-2); color: var(--ab-text-muted); font-size: 12px; cursor: pointer; white-space: nowrap;
    }
    .seg button:hover { background: var(--ab-surface-hover); }
    .seg button.on { background: var(--ab-signal); border-color: var(--ab-signal-hover); color: var(--ab-on-signal); }
    .net-list {
        display: flex; flex-direction: column; gap: 5px;
        flex: 1 1 auto; min-height: 0;
        overflow-y: auto; overscroll-behavior: contain;
        scrollbar-gutter: stable;
        padding: 1px 2px 1px 1px;
    }
    .net-list::-webkit-scrollbar { width: 8px; }
    .net-list::-webkit-scrollbar-track { background: transparent; }
    .net-list::-webkit-scrollbar-thumb {
        background: var(--ab-scroll-thumb); border-radius: 4px;
        border: 2px solid transparent; background-clip: content-box;
        min-height: 32px;
    }
    .net-list::-webkit-scrollbar-thumb:hover { background: var(--ab-scroll-thumb-hover); background-clip: content-box; }
    .net-list::-webkit-scrollbar-thumb:active { background: var(--ab-signal-bar); background-clip: content-box; }
    .net-list::-webkit-scrollbar-corner { background: transparent; }
    .net-list:empty { display: none; }
    .net {
        flex: none;
        display: flex; align-items: center; gap: 9px; padding: 9px 10px;
        background: var(--ab-surface-2); border-radius: 7px; cursor: pointer;
    }
    .net:hover { background: var(--ab-surface-hover); }
    .net.connected { border-left: 3px solid var(--ab-signal); }
    .net-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .tag { color: var(--ab-text-subtle); font-size: 11px; }
    .input-row { display: flex; gap: 6px; align-items: center; }
    input[type=password], input[type=text] {
        flex: 1; min-width: 0; background: var(--ab-input); color: var(--ab-text);
        border: 1px solid var(--ab-line-strong); border-radius: 5px; padding: 6px 8px; font-size: 13px;
        font-family: inherit;
    }
    .btn {
        background: var(--ab-surface-2); border: 1px solid var(--ab-line-strong); border-radius: 5px;
        padding: 6px 10px; color: var(--ab-text); cursor: pointer; font-size: 12px; white-space: nowrap;
    }
    .btn:hover { background: var(--ab-surface-hover); }
    .btn.primary { background: var(--ab-signal); border-color: var(--ab-signal-hover); color: var(--ab-on-signal); }
    .notice { color: var(--ab-info-text); font-size: 11px; min-height: 15px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .empty {
        color: var(--ab-text-subtle); font-size: 12px; text-align: center;
        flex: 1 1 0; display: flex; align-items: center; justify-content: center;
    }
    .foot { display: flex; align-items: center; gap: 8px; margin-top: auto; }
    .foot .notice { flex: 1; }
"#;

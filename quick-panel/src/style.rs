//! 快速设置面板内联 CSS：紧凑卡片布局，深色主题，WebView2 负责字体渲染。

pub const STYLE: &str = r#"
    * { box-sizing: border-box; }
    html, body { margin: 0; height: 100%; overflow: hidden; }
    body {
        font-family: "Microsoft YaHei UI", "Segoe UI", sans-serif;
        font-size: 13px; line-height: 1.4; color: #f2f2f6;
        background: #1e2027; user-select: none;
    }
    .app { display: flex; flex-direction: column; height: 100vh; padding: 14px 16px 12px; gap: 12px; }
    .title-row { display: flex; align-items: center; gap: 10px; }
    .title { font-size: 16px; font-weight: 600; flex: 1; }
    .sub { color: #92929c; font-size: 11px; }
    .close {
        width: 26px; height: 26px; border: 0; border-radius: 6px; cursor: pointer;
        background: #2d3140; color: #c9c9d2; font-size: 15px; line-height: 26px; text-align: center;
    }
    .close:hover { background: #40465a; }
    .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; flex: 0 0 auto; }
    .card {
        background: #252832; border: 1px solid #333745; border-radius: 10px;
        padding: 10px 12px; display: flex; flex-direction: column; gap: 7px;
    }
    .card.wide { grid-column: 1 / -1; }
    /* 一级面板下方的 Wi-Fi 卡片吃掉剩余高度，列表在卡片内滚动。 */
    .wifi-card { flex: 1 1 auto; min-height: 0; overflow: hidden; }
    .icon-btn {
        width: 22px; height: 22px; padding: 0; flex: none;
        border: 0; border-radius: 6px; background: transparent;
        color: #b9c7e8; font-size: 14px; line-height: 22px; text-align: center;
        cursor: pointer; font-family: inherit;
    }
    .icon-btn:hover { background: #3a4054; color: #fff; }
    .pwd-box {
        background: #2d3140; border-radius: 7px; padding: 8px 9px;
        display: flex; flex-direction: column; gap: 6px; flex: none;
    }
    .card-head { display: flex; align-items: center; gap: 8px; }
    .card-head b { font-size: 13px; font-weight: 500; }
    .card-head .value {
        margin-left: auto; color: #8ab4f8; font-size: 12px;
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
    .icon.toggle:hover { background: #3a4054; }
    .icon.toggle.muted { background: #3a4054; }
    .muted-tag { color: #e0a33a; font-size: 11px; }
    input[type=range] {
        -webkit-appearance: none; appearance: none; width: 100%; height: 4px;
        border-radius: 2px; background: #4a5062; outline: none; margin: 6px 0 2px;
    }
    input[type=range]::-webkit-slider-thumb {
        -webkit-appearance: none; appearance: none; width: 14px; height: 14px;
        border-radius: 50%; background: #8ab4f8; cursor: pointer; border: 0;
    }
    .seg { display: flex; gap: 5px; }
    .seg button {
        flex: 1; padding: 7px 2px; border: 1px solid #4a5062; border-radius: 6px;
        background: #2d3140; color: #c9c9d2; font-size: 12px; cursor: pointer; white-space: nowrap;
    }
    .seg button:hover { background: #40465a; }
    .seg button.on { background: #4c8df6; border-color: #6aa3ff; color: #fff; }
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
        background: #4f5670; border-radius: 4px;
        border: 2px solid transparent; background-clip: content-box;
        min-height: 32px;
    }
    .net-list::-webkit-scrollbar-thumb:hover { background: #5c647c; background-clip: content-box; }
    .net-list::-webkit-scrollbar-thumb:active { background: #8ab4f8; background-clip: content-box; }
    .net-list::-webkit-scrollbar-corner { background: transparent; }
    .net-list:empty { display: none; }
    .net {
        flex: none;
        display: flex; align-items: center; gap: 9px; padding: 9px 10px;
        background: #2d3140; border-radius: 7px; cursor: pointer;
    }
    .net:hover { background: #363b4d; }
    .net.connected { border-left: 3px solid #4c8df6; }
    .net-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .tag { color: #92929c; font-size: 11px; }
    .input-row { display: flex; gap: 6px; align-items: center; }
    input[type=password], input[type=text] {
        flex: 1; min-width: 0; background: #1a1c22; color: #f2f2f6;
        border: 1px solid #4a5062; border-radius: 5px; padding: 6px 8px; font-size: 13px;
        font-family: inherit;
    }
    .btn {
        background: #343849; border: 1px solid #4a5062; border-radius: 5px;
        padding: 6px 10px; color: #dcdce4; cursor: pointer; font-size: 12px; white-space: nowrap;
    }
    .btn:hover { background: #40465a; }
    .btn.primary { background: #4c8df6; border-color: #6aa3ff; color: #fff; }
    .notice { color: #b9c7e8; font-size: 11px; min-height: 15px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .empty {
        color: #92929c; font-size: 12px; text-align: center;
        flex: 1 1 0; display: flex; align-items: center; justify-content: center;
    }
    .foot { display: flex; align-items: center; gap: 8px; margin-top: auto; }
    .foot .notice { flex: 1; }
"#;

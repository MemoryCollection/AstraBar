//! 设置窗口内联 CSS：深色主题配色，WebView2 负责字体与输入。

pub const STYLE: &str = r#"
    * { box-sizing: border-box; }
    html, body { margin: 0; height: 100%; }
    body {
        font-family: "Microsoft YaHei", "Segoe UI", sans-serif;
        font-size: 13px; line-height: 1.5; color: var(--ab-text);
        background: var(--ab-frame); overflow: hidden;
    }
    /* 外壳纵向排：自绘标题栏固定高，下面的内容区吃掉剩余高度。 */
    .shell { display: flex; flex-direction: column; height: 100vh; }
    .app { display: flex; flex: 1; min-height: 0; }
    .sidebar {
        width: 190px; flex: 0 0 190px; padding: 14px 12px;
        background: var(--ab-frame-alt); display: flex; flex-direction: column; gap: 7px;
    }
    .brand { font-size: 20px; font-weight: 700; padding: 0 4px 6px; }
    .nav {
        text-align: left; width: 100%; padding: 8px 10px; border: 0; border-radius: 6px;
        background: transparent; color: var(--ab-text-muted); cursor: pointer; font-size: 13px;
    }
    .nav:hover { background: var(--ab-surface); }
    .nav.active { background: var(--ab-signal); color: var(--ab-on-signal); }
    .sidebar-foot { margin-top: auto; color: var(--ab-text-faint); font-size: 11px; padding: 0 4px; }
    .main { flex: 1; min-width: 0; display: flex; flex-direction: column; }
    .scroll {
        flex: 1; min-height: 0; overflow-y: auto; padding: 10px 12px;
        scrollbar-width: thin; scrollbar-color: var(--ab-scroll-thumb) transparent;
    }
    .scroll::-webkit-scrollbar { width: 10px; }
    .scroll::-webkit-scrollbar-track { background: transparent; }
    .scroll::-webkit-scrollbar-thumb {
        background: var(--ab-scroll-thumb); border: 2px solid transparent; border-radius: 8px;
        background-clip: padding-box;
    }
    .scroll::-webkit-scrollbar-thumb:hover {
        background: var(--ab-scroll-thumb-hover); border: 2px solid transparent; border-radius: 8px;
        background-clip: padding-box;
    }
    .footer {
        flex: 0 0 54px; display: flex; align-items: center; gap: 10px;
        padding: 0 12px; background: var(--ab-surface); border-top: 1px solid var(--ab-line);
    }
    .notice { flex: 1; color: var(--ab-info-text); font-size: 12px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .section {
        background: var(--ab-surface); border-radius: 10px; padding: 12px; margin-bottom: 10px;
        display: flex; flex-direction: column; gap: 8px;
    }
    .section h3 { margin: 0; font-size: 15px; }
    .hint { color: var(--ab-text-subtle); font-size: 12px; }
    .status { color: var(--ab-info-text); font-size: 12px; white-space: pre-wrap; }
    .label { color: var(--ab-text-muted); font-size: 12px; }
    .row {
        background: var(--ab-surface-2); border-radius: 6px; padding: 8px 10px;
        display: flex; align-items: center; gap: 8px; min-height: 38px;
    }
    .row.grow { flex: 1; min-width: 0; }
    /* 输入框 + 按钮同一行：.field 里带着一行标签，居中对齐会让按钮卡在标签与输入框之间，
       改成底边对齐（输入框 32px，按钮也压成 32px）才齐。 */
    .row.inline { align-items: flex-end; }
    .row.inline .btn { height: 32px; padding-top: 0; padding-bottom: 0; }
    .row.inline .btn.compact { height: 32px; padding: 0 10px; }
    .row-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .row-path { color: var(--ab-text-faint); font-size: 10px; width: 210px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .btn {
        background: var(--ab-surface-2); color: var(--ab-text); border: 1px solid var(--ab-line-strong);
        border-radius: 5px; padding: 6px 12px; cursor: pointer; font-size: 13px;
    }
    .btn:hover { background: var(--ab-surface-hover); }
    .btn.active { background: var(--ab-signal); border-color: var(--ab-signal-hover); color: var(--ab-on-signal); }
    .btn.compact { padding: 4px 9px; font-size: 12px; }
    .btn:disabled { opacity: .5; cursor: default; }
    .toggle {
        display: flex; align-items: center; gap: 10px; cursor: pointer;
        padding: 6px 0; user-select: none;
    }
    .switch {
        width: 34px; height: 18px; border-radius: 9px; flex: 0 0 34px;
        background: var(--ab-line-strong); position: relative; transition: background .15s;
    }
    .switch.on { background: var(--ab-signal); }
    .switch::after {
        content: ""; position: absolute; top: 2px; left: 2px; width: 14px; height: 14px;
        border-radius: 50%; background: var(--ab-on-signal); transition: transform .15s;
    }
    .switch.on::after { transform: translateX(16px); }
    .toggle-text { display: flex; flex-direction: column; }
    .toggle-text b { font-weight: 500; font-size: 13px; }
    .toggle-text span { color: var(--ab-text-subtle); font-size: 11px; }
    .grid2 { display: flex; gap: 10px; }
    .locate-row { display: flex; align-items: center; gap: 8px; }
    .locate-row input { flex: 0 1 320px; width: 320px; }
    .locate-row .btn {
        flex: 0 0 auto; min-width: 84px; height: 32px; text-align: center; white-space: nowrap;
    }
    .field { display: flex; flex-direction: column; gap: 5px; flex: 1; min-width: 0; }
    .field input {
        width: 100%; height: 32px; padding: 0 9px; border-radius: 6px;
        border: 1px solid var(--ab-line); background: var(--ab-input); color: var(--ab-text); font-size: 12px;
        outline: none;
    }
    .field input:focus { border-color: var(--ab-signal); }
    .pct-row { display: flex; align-items: center; gap: 12px; }
    .pct-row input[type=range] { flex: 1; accent-color: var(--ab-signal); }
    .pct-row input[type=number] {
        width: 66px; height: 30px; padding: 0 6px; border-radius: 5px;
        border: 1px solid var(--ab-line); background: var(--ab-input); color: var(--ab-text); font-size: 12px;
    }
    .dot { width: 8px; height: 8px; border-radius: 50%; flex: 0 0 8px; }
    .dot.ok { background: var(--ab-success); }
    .dot.fail { background: var(--ab-danger); }
    .dot.warn { background: var(--ab-warning); }
    .dot.dim { background: var(--ab-text-faint); }
    .status-line { display: flex; align-items: center; gap: 5px; font-size: 11px; }
    .avatar {
        width: 30px; height: 30px; flex: 0 0 30px; border-radius: 6px;
        object-fit: cover; background: var(--ab-surface-2);
    }
    .avatar.ph {
        display: flex; align-items: center; justify-content: center;
        color: var(--ab-text-faint); font-size: 12px;
    }
    .overlay {
        position: fixed; inset: 0; background: var(--ab-veil);
        display: flex; justify-content: center; align-items: flex-start;
    }
    .dialog {
        width: 760px; max-height: 560px; overflow-y: auto; margin-top: 12px; padding: 20px;
        background: var(--ab-surface); border: 1px solid var(--ab-line); border-radius: 10px;
        display: flex; flex-direction: column; gap: 10px;
        scrollbar-width: thin; scrollbar-color: var(--ab-scroll-thumb) transparent;
    }
    .dialog h2 { margin: 0; font-size: 18px; }
    .combo {
        height: 32px; padding: 0 10px; border: 1px solid var(--ab-line); border-radius: 6px;
        background: var(--ab-input); display: flex; align-items: center; cursor: pointer;
    }
    .combo-list {
        display: flex; flex-direction: column; gap: 2px; padding: 4px;
        background: var(--ab-surface-2); border: 1px solid var(--ab-line); border-radius: 6px;
    }
    .combo-item { padding: 4px 8px; border-radius: 4px; cursor: pointer; }
    .combo-item.active { background: var(--ab-signal); }
"#;

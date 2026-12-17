/// 日历窗口样式：深蓝灰分层主题。
/// 注意 WebView2 的 button 有浏览器默认浅灰底色，必须显式重置并给每个 button 指定背景，
/// 否则日期格会渲染成白色块、深色文字对比度失效。
pub const STYLE: &str = r#"
* { box-sizing: border-box; }
html, body { margin: 0; height: 100%; }
body {
    font-family: "Microsoft YaHei", "Segoe UI", sans-serif;
    font-size: 14px; line-height: 1.5; color: var(--ab-text);
    background: var(--ab-frame);
    overflow: hidden; user-select: none;
}
button, input { font-family: inherit; font-size: inherit; }
button { color: inherit; }
input { user-select: text; }

.app { display: flex; flex-direction: column; height: 100vh; }

/* 主体 */
.main { display: flex; flex: 1; min-height: 0; }
.calendar {
    flex: 1; min-width: 0; padding: 16px 20px 14px;
    border-right: 1px solid var(--ab-line); display: flex; flex-direction: column;
}
/* 左栏内容按自然高度排布，供窗口高度自适应测量；禁止被 flex 压缩。 */
.calendar > * { flex: 0 0 auto; }

/* 月份导航 */
.cal-head { display: flex; align-items: center; gap: 6px; margin-bottom: 12px; }
.month { font-size: 17px; font-weight: 700; color: var(--ab-text); white-space: nowrap; min-width: 104px; }
.navbtn {
    width: 30px; height: 30px; flex: 0 0 30px;
    border: 1px solid var(--ab-line-strong); background: var(--ab-surface-2); color: var(--ab-text-muted);
    border-radius: 8px; cursor: pointer; font-size: 18px; line-height: 1;
    display: flex; align-items: center; justify-content: center;
    transition: background .15s, border-color .15s;
}
.navbtn:hover { background: var(--ab-surface-hover); border-color: var(--ab-line-strong); }
.today {
    padding: 6px 12px; flex: 0 0 auto; white-space: nowrap;
    border: 1px solid var(--ab-line-strong); background: var(--ab-surface-2); color: var(--ab-text-muted);
    border-radius: 8px; cursor: pointer; font-size: 12px;
    transition: background .15s, border-color .15s;
}
.today:hover { background: var(--ab-surface-hover); border-color: var(--ab-line-strong); }
.search {
    margin-left: auto; padding: 6px 10px; width: 96px; min-width: 0;
    background: var(--ab-surface-alt); border: 1px solid var(--ab-line); border-radius: 8px;
    color: var(--ab-text); font-size: 12px; outline: none; transition: border-color .15s;
}
.search:focus { border-color: var(--ab-signal-strong); }
.search::placeholder { color: var(--ab-text-faint); }

/* 星期表头 */
.weekrow { display: grid; grid-template-columns: repeat(7, 1fr); margin-bottom: 8px; }
.weekrow span { text-align: center; color: var(--ab-text-muted); font-size: 12px; padding: 4px 0; font-weight: 500; }

/* 日期格子 */
.grid { display: grid; grid-template-columns: repeat(7, 1fr); gap: 4px; flex: 0 0 auto; align-content: start; }
.cell {
    position: relative; min-height: 32px; border-radius: 8px; padding: 1px 2px;
    display: flex; flex-direction: column; align-items: center; justify-content: flex-start; gap: 0;
    cursor: pointer; color: var(--ab-text); font-size: 12px;
    background: var(--ab-surface); border: 1px solid var(--ab-line-strong);
    transition: background .15s, border-color .15s, transform .1s;
}
.cell.blank { background: transparent; border-color: transparent; cursor: default; pointer-events: none; }
.cal-day { line-height: 13px; }
.cal-badge {
    max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    font-size: 9px; line-height: 10px; color: var(--ab-text-subtle);
}
.cal-badge.festival { color: var(--ab-festival); font-weight: 600; }
.cal-badge.term { color: var(--ab-term); }
.cell.other .cal-badge { opacity: .55; }
.cell.selected .cal-badge { color: var(--ab-signal-text); }
/* 休 / 班 角标：右上角小方块 */
.day-type {
    position: absolute; top: 2px; right: 2px;
    width: 12px; height: 12px; border-radius: 3px;
    font-size: 9px; line-height: 12px; text-align: center; font-weight: 600;
}
.day-type.rest { color: var(--ab-rest); background: var(--ab-term-bg); }
.day-type.work { color: var(--ab-work); background: var(--ab-work-bg); }
.cell:hover { background: var(--ab-surface-hover); border-color: var(--ab-line-strong); }
.cell:active { transform: scale(.96); }
.cell.other { color: var(--ab-status-dim); background: var(--ab-surface-alt); border-color: var(--ab-surface-2); }
.cell.today-num { color: var(--ab-signal-text); font-weight: 700; }
.cell.today-num::after {
    content: ""; position: absolute; top: 6px; left: 6px;
    width: 5px; height: 5px; border-radius: 50%; background: var(--ab-signal-bar);
}
/* 状态染色：整个格子变色，替代原底部打点 */
.cell.has-event { background: var(--ab-event-bg); border-color: var(--ab-event-line); }
.cell.has-task { background: var(--ab-task-bg); border-color: var(--ab-task-line); }
.cell.has-done { background: var(--ab-done-bg); border-color: var(--ab-done-line); }
.cell.has-event:hover { background: var(--ab-event-bg-hover); border-color: var(--ab-event-line); }
.cell.has-task:hover { background: var(--ab-task-bg-hover); border-color: var(--ab-task-line); }
.cell.has-done:hover { background: var(--ab-done-bg-hover); border-color: var(--ab-done-line); }

/* 选中态放最后，优先级最高，盖过状态染色 */
.cell.selected, .cell.selected:hover {
    background: var(--ab-signal-strong);
    border-color: var(--ab-signal-line); color: var(--ab-on-signal); font-weight: 700;
    box-shadow: var(--ab-elev-2);
}
.cell.selected.today-num::after { background: var(--ab-on-signal); }

/* 农历 · 黄历详情面板 */
.lunar-panel {
    margin-top: 10px; border: 1px solid var(--ab-line-strong); border-radius: 10px;
    background: var(--ab-surface-alt); overflow: hidden;
}
.lunar-toggle {
    width: 100%; display: flex; align-items: center; gap: 8px;
    padding: 7px 10px; border: 0; background: var(--ab-surface-2); cursor: pointer;
    text-align: left; transition: background .15s;
}
.lunar-toggle:hover { background: var(--ab-surface-hover); }
.lunar-title { font-size: 12px; font-weight: 600; color: var(--ab-text); }
.lunar-selected { margin-left: auto; font-size: 11px; color: var(--ab-text-muted); }
.lunar-arrow { font-size: 11px; color: var(--ab-text-subtle); width: 12px; text-align: center; }
.lunar-body {
    padding: 8px 10px 10px; display: flex; flex-direction: column; gap: 7px;
    max-height: 190px; overflow-y: auto;
}
.lunar-headline { display: flex; flex-wrap: wrap; gap: 5px; align-items: center; }
.lunar-full { font-size: 12px; font-weight: 600; color: var(--ab-text); }
.lunar-term, .lunar-festival, .lunar-holiday {
    font-size: 10px; padding: 1px 6px; border-radius: 8px; line-height: 1.6;
}
.lunar-term { color: var(--ab-term); background: var(--ab-term-bg); }
.lunar-festival { color: var(--ab-festival); background: var(--ab-festival-bg); }
.lunar-holiday { color: var(--ab-holiday); background: var(--ab-holiday-bg); }
.lunar-grid { display: flex; flex-direction: column; gap: 5px; }
.lunar-cell { display: flex; gap: 8px; font-size: 11px; line-height: 1.5; }
.lunar-key {
    flex: 0 0 52px; color: var(--ab-text-subtle); font-size: 10px; padding-top: 1px;
}
.lunar-val { flex: 1; color: var(--ab-text-muted); word-break: break-word; }
/* 宜/忌最多两行，超出省略，避免撑破面板 */
.lunar-cell.yi .lunar-val, .lunar-cell.ji .lunar-val {
    display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
}
.lunar-cell.yi .lunar-val { color: var(--ab-term); }
.lunar-cell.ji .lunar-val { color: var(--ab-danger-text); }

/* 待办栏 */
.todos {
    position: relative;
    width: 300px; flex: 0 0 300px; padding: 18px 16px 14px;
    display: flex; flex-direction: column; background: var(--ab-surface-alt);
}
.todo-head { display: flex; align-items: center; gap: 8px; margin-bottom: 14px; }
.todo-title { font-size: 16px; font-weight: 700; color: var(--ab-text); }
.todo-count {
    color: var(--ab-signal-text); font-size: 12px; background: var(--ab-signal-soft);
    padding: 2px 8px; border-radius: 10px;
}
.todo-count.actionable {
    border: 0; cursor: pointer; transition: background .15s, color .15s;
}
.todo-count.actionable:hover { background: var(--ab-signal-soft-hover); color: var(--ab-signal-text); }
.todo-count.actionable:active { background: var(--ab-signal-soft-hover); }
.todo-list {
    flex: 1; min-height: 0; overflow-y: auto;
    display: flex; flex-direction: column; gap: 9px; padding-right: 2px;
}
.todo-item {
    display: flex; gap: 11px; padding: 12px; background: var(--ab-surface);
    border: 1px solid var(--ab-line); border-radius: 10px; cursor: pointer;
    transition: background .15s, border-color .15s;
}
.todo-item:hover { background: var(--ab-surface-hover); border-color: var(--ab-line-strong); }
.check {
    width: 19px; height: 19px; flex: 0 0 19px; margin-top: 1px;
    border: 1.5px solid var(--ab-line-strong); border-radius: 5px; background: transparent;
    cursor: pointer; color: var(--ab-on-signal); font-size: 12px; line-height: 17px; text-align: center;
    transition: background .15s, border-color .15s;
}
.check:hover { border-color: var(--ab-signal-line); }
.check.on { background: var(--ab-success); border-color: var(--ab-success); }
.todo-body { min-width: 0; flex: 1; }
.todo-text { color: var(--ab-text); font-size: 13px; word-break: break-word; }
.todo-item.done { opacity: .6; }
.todo-item.done .todo-text { color: var(--ab-text-muted); text-decoration: line-through; }
.todo-when { color: var(--ab-text-muted); font-size: 11px; margin-top: 4px; }
/* 删除按钮：默认淡显（可发现），悬停条目时提亮 */
.del {
    width: 22px; height: 22px; flex: 0 0 22px; align-self: center;
    border: 0; border-radius: 6px; background: transparent; color: var(--ab-status-dim);
    font-size: 16px; line-height: 1; cursor: pointer; opacity: .5;
    transition: opacity .15s, background .15s, color .15s;
}
.todo-item:hover .del { opacity: 1; color: var(--ab-text-muted); }
.del:hover { background: var(--ab-danger-bg); color: var(--ab-danger-text); }
/* 懒加载兜底按钮 */
.load-more {
    margin-top: 2px; padding: 9px; text-align: center; font-size: 12px;
    color: var(--ab-signal-text); background: var(--ab-surface-alt); border: 1px dashed var(--ab-line);
    border-radius: 9px; cursor: pointer; transition: background .15s, border-color .15s;
}
.load-more:hover { background: var(--ab-surface-2); border-color: var(--ab-line-strong); }

/* 日程与任务统一用勾选框：日程的完成勾用橙色区分，日期/时间放到说明行。 */
.todo-item.evt .check.on { background: var(--ab-event); border-color: var(--ab-event); }
.todo-item.evt .check:disabled { opacity: .35; cursor: default; }
/* 只读日程（订阅/他人）：说明行转灰斜体，且不能勾选完成。 */
.todo-item.evt.readonly .todo-when { color: var(--ab-text-faint); font-style: italic; }
/* 条目内容（description） */
.row-content {
    color: var(--ab-text-muted); font-size: 12px; margin-top: 3px; word-break: break-word;
    white-space: pre-line; /* 保留飞书内容里的原始换行（姓名/手机/详情等分行） */
    display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
}
/* 编辑按钮：与删除按钮同规格，悬停条目时提亮 */
.edit {
    width: 22px; height: 22px; flex: 0 0 22px; align-self: center;
    border: 0; border-radius: 6px; background: transparent; color: var(--ab-status-dim);
    font-size: 13px; line-height: 1; cursor: pointer; opacity: .5;
    transition: opacity .15s, background .15s, color .15s;
}
.todo-item:hover .edit { opacity: 1; color: var(--ab-text-muted); }
.edit:hover { background: var(--ab-surface-hover); color: var(--ab-signal-text); }

/* 新建按钮 */
.newbtn {
    margin-left: auto; width: 24px; height: 24px; flex: 0 0 24px;
    display: flex; align-items: center; justify-content: center;
    border: 1px solid var(--ab-line-strong); background: var(--ab-surface-2); color: var(--ab-text-muted);
    border-radius: 7px; cursor: pointer; font-size: 14px; line-height: 1;
    transition: background .15s, border-color .15s;
}
.newbtn:hover { background: var(--ab-surface-hover); border-color: var(--ab-line-strong); color: var(--ab-text); }

/* 待办/日程 分段选择 */
.seg {
    display: flex; flex: 0 0 auto; padding: 2px;
    background: var(--ab-surface-alt); border: 1px solid var(--ab-line); border-radius: 8px;
}
.seg-btn {
    border: 0; background: transparent; color: var(--ab-text-muted);
    font-size: 11px; padding: 5px 8px; border-radius: 6px; cursor: pointer;
    transition: background .15s, color .15s;
}
.seg-btn:hover { color: var(--ab-text-muted); }
.seg-btn.active { background: var(--ab-signal-strong); color: var(--ab-on-signal); }

/* 内联编辑器：浮在列表底部 */
.editor {
    position: absolute; left: 12px; right: 12px; bottom: 52px; z-index: 5;
    display: flex; flex-direction: column; gap: 8px; padding: 12px;
    background: var(--ab-surface); border: 1px solid var(--ab-line-strong); border-radius: 12px;
    box-shadow: var(--ab-elev-float);
}
.editor-head { display: flex; align-items: center; }
.editor-title { flex: 1; font-size: 13px; font-weight: 700; color: var(--ab-text); }
.ed-close {
    width: 22px; height: 22px; border: 0; border-radius: 6px; background: transparent;
    color: var(--ab-text-muted); font-size: 15px; line-height: 1; cursor: pointer;
}
.ed-close:hover { background: var(--ab-surface-hover); color: var(--ab-text); }
.ed-input {
    width: 100%; padding: 8px 10px; background: var(--ab-input);
    border: 1px solid var(--ab-line); border-radius: 8px; color: var(--ab-text);
    font-size: 12px; outline: none; transition: border-color .15s;
}
.ed-input:focus { border-color: var(--ab-signal-strong); }
.ed-input::placeholder { color: var(--ab-text-faint); }
/* 内容多为地址/电话等多行文本，给到三行高度并允许纵向拉伸，滚动条由共享样式统一美化。 */
.ed-area { resize: vertical; min-height: 72px; max-height: 160px; height: 72px; line-height: 1.45; }
.ed-row { display: flex; gap: 8px; }
.ed-time { flex: 0 0 104px; width: 104px; }
.ed-hint { color: var(--ab-text-faint); font-size: 11px; }
.ed-error { color: var(--ab-festival); font-size: 11px; word-break: break-word; }
.ed-actions { display: flex; align-items: center; gap: 8px; margin-top: 2px; }
.ed-primary {
    border: 0; border-radius: 8px; padding: 7px 16px; font-size: 12px;
    background: var(--ab-signal-strong); color: var(--ab-on-signal); cursor: pointer; transition: background .15s;
}
.ed-primary:hover { background: var(--ab-signal-hover); }
.ed-primary:disabled { opacity: .6; cursor: default; }
.ed-ghost {
    border: 1px solid var(--ab-line-strong); border-radius: 8px; padding: 7px 12px;
    background: var(--ab-surface-hover); color: var(--ab-text-muted); font-size: 12px; cursor: pointer;
    transition: background .15s;
}
.ed-ghost:hover { background: var(--ab-surface-hover); }
.ed-danger {
    margin-left: auto; border: 1px solid var(--ab-danger-line); border-radius: 8px;
    padding: 7px 12px; background: transparent; color: var(--ab-festival);
    font-size: 12px; cursor: pointer; transition: background .15s;
}
.ed-danger:hover { background: var(--ab-danger-bg); }

/* 空状态 */
.empty {
    display: flex; flex-direction: column; align-items: center; justify-content: center;
    color: var(--ab-text-faint); font-size: 12px; padding: 36px 12px; text-align: center; gap: 10px; flex: 1;
}
.empty-icon {
    width: 54px; height: 54px; border-radius: 16px;
    background: var(--ab-surface-alt); border: 1px solid var(--ab-line-strong);
    display: flex; align-items: center; justify-content: center; font-size: 26px; color: var(--ab-text-faint);
}
.empty-title { color: var(--ab-text-muted); font-size: 13px; }

/* 添加待办 */
.add-row { display: flex; gap: 8px; margin-top: 12px; }
.add-input {
    flex: 1; min-width: 0; padding: 10px 12px; background: var(--ab-surface-alt);
    border: 1px solid var(--ab-line); border-radius: 8px; color: var(--ab-text); font-size: 12px;
    outline: none; transition: border-color .15s;
}
.add-input:focus { border-color: var(--ab-signal-strong); }
.add-input::placeholder { color: var(--ab-text-faint); }

/* 当日日程 */
.events-day { margin-top: 16px; }
.events-day h4 { margin: 0 0 9px; color: var(--ab-text-muted); font-size: 12px; font-weight: 600; }
.event-item {
    display: flex; gap: 10px; padding: 9px 11px; margin-bottom: 6px;
    background: var(--ab-surface); border-radius: 8px; border-left: 3px solid var(--ab-event); font-size: 12px;
}
.event-time { color: var(--ab-event); flex: 0 0 42px; font-weight: 600; }
.event-title { color: var(--ab-text); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

/* 滚动条 */
.todo-list { scrollbar-width: thin; scrollbar-color: var(--ab-scroll-thumb) transparent; }
.todo-list::-webkit-scrollbar { width: 6px; }
.todo-list::-webkit-scrollbar-thumb { background: var(--ab-scroll-thumb); border-radius: 6px; }
.todo-list::-webkit-scrollbar-track { background: transparent; }
"#;

/// 日历窗口样式：深蓝灰分层主题。
/// 注意 WebView2 的 button 有浏览器默认浅灰底色，必须显式重置并给每个 button 指定背景，
/// 否则日期格会渲染成白色块、深色文字对比度失效。
pub const STYLE: &str = r#"
* { box-sizing: border-box; }
html, body { margin: 0; height: 100%; }
body {
    font-family: "Microsoft YaHei", "Segoe UI", sans-serif;
    font-size: 14px; line-height: 1.5; color: #e6e8f0;
    background: linear-gradient(160deg, #1f2230 0%, #171922 100%);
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
    border-right: 1px solid #2c3040; display: flex; flex-direction: column;
}
/* 左栏内容按自然高度排布，供窗口高度自适应测量；禁止被 flex 压缩。 */
.calendar > * { flex: 0 0 auto; }

/* 月份导航 */
.cal-head { display: flex; align-items: center; gap: 6px; margin-bottom: 12px; }
.month { font-size: 17px; font-weight: 700; color: #f2f4fb; white-space: nowrap; min-width: 104px; }
.navbtn {
    width: 30px; height: 30px; flex: 0 0 30px;
    border: 1px solid #3a4054; background: #272b3a; color: #c8cde0;
    border-radius: 8px; cursor: pointer; font-size: 18px; line-height: 1;
    display: flex; align-items: center; justify-content: center;
    transition: background .15s, border-color .15s;
}
.navbtn:hover { background: #343a4e; border-color: #4a5470; }
.today {
    padding: 6px 12px; flex: 0 0 auto; white-space: nowrap;
    border: 1px solid #3a4054; background: #272b3a; color: #c8cde0;
    border-radius: 8px; cursor: pointer; font-size: 12px;
    transition: background .15s, border-color .15s;
}
.today:hover { background: #343a4e; border-color: #4a5470; }
.search {
    margin-left: auto; padding: 6px 10px; width: 96px; min-width: 0;
    background: #1c1f2b; border: 1px solid #383d50; border-radius: 8px;
    color: #e6e8f0; font-size: 12px; outline: none; transition: border-color .15s;
}
.search:focus { border-color: #5b7fd4; }
.search::placeholder { color: #6a7085; }

/* 星期表头 */
.weekrow { display: grid; grid-template-columns: repeat(7, 1fr); margin-bottom: 8px; }
.weekrow span { text-align: center; color: #8a90a6; font-size: 12px; padding: 4px 0; font-weight: 500; }

/* 日期格子 */
.grid { display: grid; grid-template-columns: repeat(7, 1fr); gap: 4px; flex: 0 0 auto; align-content: start; }
.cell {
    position: relative; min-height: 32px; border-radius: 8px; padding: 1px 2px;
    display: flex; flex-direction: column; align-items: center; justify-content: flex-start; gap: 0;
    cursor: pointer; color: #d4d8e6; font-size: 12px;
    background: #252938; border: 1px solid #31374a;
    transition: background .15s, border-color .15s, transform .1s;
}
.cell.blank { background: transparent; border-color: transparent; cursor: default; pointer-events: none; }
.cal-day { line-height: 13px; }
.cal-badge {
    max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
    font-size: 9px; line-height: 10px; color: #7f869c;
}
.cal-badge.festival { color: #ff8a9e; font-weight: 600; }
.cal-badge.term { color: #9bc09a; }
.cell.other .cal-badge { opacity: .55; }
.cell.selected .cal-badge { color: #d9e4ff; }
/* 休 / 班 角标：右上角小方块 */
.day-type {
    position: absolute; top: 2px; right: 2px;
    width: 12px; height: 12px; border-radius: 3px;
    font-size: 9px; line-height: 12px; text-align: center; font-weight: 600;
}
.day-type.rest { color: #7fd7a4; background: #24402f; }
.day-type.work { color: #ffb087; background: #452e20; }
.cell:hover { background: #30364a; border-color: #46506b; }
.cell:active { transform: scale(.96); }
.cell.other { color: #5c6379; background: #1e2130; border-color: #282d3d; }
.cell.today-num { color: #8fb4ff; font-weight: 700; }
.cell.today-num::after {
    content: ""; position: absolute; top: 6px; left: 6px;
    width: 5px; height: 5px; border-radius: 50%; background: #5b9dff;
}
/* 状态染色：整个格子变色，替代原底部打点 */
.cell.has-event { background: #3a2f1c; border-color: #6b5326; }
.cell.has-task { background: #1e2c46; border-color: #33507d; }
.cell.has-done { background: #1e3529; border-color: #2e6047; }
.cell.has-event:hover { background: #4a3b24; border-color: #8a6a2e; }
.cell.has-task:hover { background: #263860; border-color: #3f64a0; }
.cell.has-done:hover { background: #284535; border-color: #3a7a56; }

/* 选中态放最后，优先级最高，盖过状态染色 */
.cell.selected, .cell.selected:hover {
    background: linear-gradient(145deg, #3d5aa8 0%, #2f467f 100%);
    border-color: #6c8fe0; color: #fff; font-weight: 700;
    box-shadow: 0 3px 12px rgba(59, 110, 210, .35);
}
.cell.selected.today-num::after { background: #fff; }

/* 农历 · 黄历详情面板 */
.lunar-panel {
    margin-top: 10px; border: 1px solid #31374a; border-radius: 10px;
    background: #202432; overflow: hidden;
}
.lunar-toggle {
    width: 100%; display: flex; align-items: center; gap: 8px;
    padding: 7px 10px; border: 0; background: #262b3a; cursor: pointer;
    text-align: left; transition: background .15s;
}
.lunar-toggle:hover { background: #2c3244; }
.lunar-title { font-size: 12px; font-weight: 600; color: #cfd4e6; }
.lunar-selected { margin-left: auto; font-size: 11px; color: #8a90a6; }
.lunar-arrow { font-size: 11px; color: #7f869c; width: 12px; text-align: center; }
.lunar-body {
    padding: 8px 10px 10px; display: flex; flex-direction: column; gap: 7px;
    max-height: 190px; overflow-y: auto;
}
.lunar-headline { display: flex; flex-wrap: wrap; gap: 5px; align-items: center; }
.lunar-full { font-size: 12px; font-weight: 600; color: #e2e6f2; }
.lunar-term, .lunar-festival, .lunar-holiday {
    font-size: 10px; padding: 1px 6px; border-radius: 8px; line-height: 1.6;
}
.lunar-term { color: #9bc09a; background: #243427; }
.lunar-festival { color: #ff9dad; background: #3a222c; }
.lunar-holiday { color: #ffd08a; background: #3a3020; }
.lunar-grid { display: flex; flex-direction: column; gap: 5px; }
.lunar-cell { display: flex; gap: 8px; font-size: 11px; line-height: 1.5; }
.lunar-key {
    flex: 0 0 52px; color: #7f869c; font-size: 10px; padding-top: 1px;
}
.lunar-val { flex: 1; color: #b9bfd2; word-break: break-word; }
/* 宜/忌最多两行，超出省略，避免撑破面板 */
.lunar-cell.yi .lunar-val, .lunar-cell.ji .lunar-val {
    display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
}
.lunar-cell.yi .lunar-val { color: #9fd3b0; }
.lunar-cell.ji .lunar-val { color: #d9a3ab; }

/* 待办栏 */
.todos {
    position: relative;
    width: 300px; flex: 0 0 300px; padding: 18px 16px 14px;
    display: flex; flex-direction: column; background: #1c1f2b;
}
.todo-head { display: flex; align-items: center; gap: 8px; margin-bottom: 14px; }
.todo-title { font-size: 16px; font-weight: 700; color: #f2f4fb; }
.todo-count {
    color: #8fb4ff; font-size: 12px; background: #2a3654;
    padding: 2px 8px; border-radius: 10px;
}
.todo-count.actionable {
    border: 0; cursor: pointer; transition: background .15s, color .15s;
}
.todo-count.actionable:hover { background: #3a4d7a; color: #cddcff; }
.todo-count.actionable:active { background: #46609b; }
.todo-list {
    flex: 1; min-height: 0; overflow-y: auto;
    display: flex; flex-direction: column; gap: 9px; padding-right: 2px;
}
.todo-item {
    display: flex; gap: 11px; padding: 12px; background: #252938;
    border: 1px solid #32384b; border-radius: 10px; cursor: pointer;
    transition: background .15s, border-color .15s;
}
.todo-item:hover { background: #2c3145; border-color: #46506b; }
.check {
    width: 19px; height: 19px; flex: 0 0 19px; margin-top: 1px;
    border: 1.5px solid #5a6480; border-radius: 5px; background: transparent;
    cursor: pointer; color: #fff; font-size: 12px; line-height: 17px; text-align: center;
    transition: background .15s, border-color .15s;
}
.check:hover { border-color: #6c8fe0; }
.check.on { background: #4fd18b; border-color: #4fd18b; }
.todo-body { min-width: 0; flex: 1; }
.todo-text { color: #e2e5f0; font-size: 13px; word-break: break-word; }
.todo-item.done { opacity: .6; }
.todo-item.done .todo-text { color: #9198ae; text-decoration: line-through; }
.todo-when { color: #8a90a6; font-size: 11px; margin-top: 4px; }
/* 删除按钮：默认淡显（可发现），悬停条目时提亮 */
.del {
    width: 22px; height: 22px; flex: 0 0 22px; align-self: center;
    border: 0; border-radius: 6px; background: transparent; color: #5c6379;
    font-size: 16px; line-height: 1; cursor: pointer; opacity: .5;
    transition: opacity .15s, background .15s, color .15s;
}
.todo-item:hover .del { opacity: 1; color: #8a90a6; }
.del:hover { background: #4a2230; color: #ff7a90; }
/* 懒加载兜底按钮 */
.load-more {
    margin-top: 2px; padding: 9px; text-align: center; font-size: 12px;
    color: #8fb4ff; background: #232838; border: 1px dashed #3a4155;
    border-radius: 9px; cursor: pointer; transition: background .15s, border-color .15s;
}
.load-more:hover { background: #2a3145; border-color: #4a5570; }

/* 日程与任务统一用勾选框：日程的完成勾用橙色区分，日期/时间放到说明行。 */
.todo-item.evt .check.on { background: #ffb02e; border-color: #ffb02e; }
.todo-item.evt .check:disabled { opacity: .35; cursor: default; }
/* 只读日程（订阅/他人）：说明行转灰斜体，且不能勾选完成。 */
.todo-item.evt.readonly .todo-when { color: #6f7590; font-style: italic; }
/* 条目内容（description） */
.row-content {
    color: #9aa0b5; font-size: 12px; margin-top: 3px; word-break: break-word;
    white-space: pre-line; /* 保留飞书内容里的原始换行（姓名/手机/详情等分行） */
    display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
}
/* 编辑按钮：与删除按钮同规格，悬停条目时提亮 */
.edit {
    width: 22px; height: 22px; flex: 0 0 22px; align-self: center;
    border: 0; border-radius: 6px; background: transparent; color: #5c6379;
    font-size: 13px; line-height: 1; cursor: pointer; opacity: .5;
    transition: opacity .15s, background .15s, color .15s;
}
.todo-item:hover .edit { opacity: 1; color: #8a90a6; }
.edit:hover { background: #2f3a55; color: #9dbcff; }

/* 新建按钮 */
.newbtn {
    margin-left: auto; width: 24px; height: 24px; flex: 0 0 24px;
    display: flex; align-items: center; justify-content: center;
    border: 1px solid #3a4054; background: #272b3a; color: #c8cde0;
    border-radius: 7px; cursor: pointer; font-size: 14px; line-height: 1;
    transition: background .15s, border-color .15s;
}
.newbtn:hover { background: #343a4e; border-color: #4a5470; color: #fff; }

/* 待办/日程 分段选择 */
.seg {
    display: flex; flex: 0 0 auto; padding: 2px;
    background: #232738; border: 1px solid #383d50; border-radius: 8px;
}
.seg-btn {
    border: 0; background: transparent; color: #8a90a6;
    font-size: 11px; padding: 5px 8px; border-radius: 6px; cursor: pointer;
    transition: background .15s, color .15s;
}
.seg-btn:hover { color: #c8cde0; }
.seg-btn.active { background: #3d5aa8; color: #fff; }

/* 内联编辑器：浮在列表底部 */
.editor {
    position: absolute; left: 12px; right: 12px; bottom: 52px; z-index: 5;
    display: flex; flex-direction: column; gap: 8px; padding: 12px;
    background: #242939; border: 1px solid #3d4560; border-radius: 12px;
    box-shadow: 0 14px 34px rgba(0, 0, 0, .55);
}
.editor-head { display: flex; align-items: center; }
.editor-title { flex: 1; font-size: 13px; font-weight: 700; color: #f2f4fb; }
.ed-close {
    width: 22px; height: 22px; border: 0; border-radius: 6px; background: transparent;
    color: #8a90a6; font-size: 15px; line-height: 1; cursor: pointer;
}
.ed-close:hover { background: #343a4e; color: #fff; }
.ed-input {
    width: 100%; padding: 8px 10px; background: #1b1e2a;
    border: 1px solid #383d50; border-radius: 8px; color: #e6e8f0;
    font-size: 12px; outline: none; transition: border-color .15s;
}
.ed-input:focus { border-color: #5b7fd4; }
.ed-input::placeholder { color: #6a7085; }
/* 内容多为地址/电话等多行文本，给到三行高度并允许纵向拉伸，滚动条由共享样式统一美化。 */
.ed-area { resize: vertical; min-height: 72px; max-height: 160px; height: 72px; line-height: 1.45; }
.ed-row { display: flex; gap: 8px; }
.ed-time { flex: 0 0 104px; width: 104px; }
.ed-hint { color: #6f768c; font-size: 11px; }
.ed-error { color: #ff8a9e; font-size: 11px; word-break: break-word; }
.ed-actions { display: flex; align-items: center; gap: 8px; margin-top: 2px; }
.ed-primary {
    border: 0; border-radius: 8px; padding: 7px 16px; font-size: 12px;
    background: #4a72c8; color: #fff; cursor: pointer; transition: background .15s;
}
.ed-primary:hover { background: #5884dd; }
.ed-primary:disabled { opacity: .6; cursor: default; }
.ed-ghost {
    border: 1px solid #3a4054; border-radius: 8px; padding: 7px 12px;
    background: #2c3145; color: #c8cde0; font-size: 12px; cursor: pointer;
    transition: background .15s;
}
.ed-ghost:hover { background: #353b50; }
.ed-danger {
    margin-left: auto; border: 1px solid #5a2b38; border-radius: 8px;
    padding: 7px 12px; background: transparent; color: #ff8a9e;
    font-size: 12px; cursor: pointer; transition: background .15s;
}
.ed-danger:hover { background: #4a2230; }

/* 空状态 */
.empty {
    display: flex; flex-direction: column; align-items: center; justify-content: center;
    color: #6e7489; font-size: 12px; padding: 36px 12px; text-align: center; gap: 10px; flex: 1;
}
.empty-icon {
    width: 54px; height: 54px; border-radius: 16px;
    background: #232738; border: 1px solid #31374a;
    display: flex; align-items: center; justify-content: center; font-size: 26px; color: #66708d;
}
.empty-title { color: #9aa0b5; font-size: 13px; }

/* 添加待办 */
.add-row { display: flex; gap: 8px; margin-top: 12px; }
.add-input {
    flex: 1; min-width: 0; padding: 10px 12px; background: #1c1f2b;
    border: 1px solid #383d50; border-radius: 8px; color: #e6e8f0; font-size: 12px;
    outline: none; transition: border-color .15s;
}
.add-input:focus { border-color: #5b7fd4; }
.add-input::placeholder { color: #6a7085; }

/* 当日日程 */
.events-day { margin-top: 16px; }
.events-day h4 { margin: 0 0 9px; color: #b9bdd0; font-size: 12px; font-weight: 600; }
.event-item {
    display: flex; gap: 10px; padding: 9px 11px; margin-bottom: 6px;
    background: #252938; border-radius: 8px; border-left: 3px solid #ffb02e; font-size: 12px;
}
.event-time { color: #ffb02e; flex: 0 0 42px; font-weight: 600; }
.event-title { color: #d4d8e6; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

/* 滚动条 */
.todo-list { scrollbar-width: thin; scrollbar-color: #3d4358 transparent; }
.todo-list::-webkit-scrollbar { width: 6px; }
.todo-list::-webkit-scrollbar-thumb { background: #3d4358; border-radius: 6px; }
.todo-list::-webkit-scrollbar-track { background: transparent; }
"#;

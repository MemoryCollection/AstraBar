//! 日历窗口视图：左侧月历 + 右侧「日程 + 待办」统一列表。
//!
//! 设计要点：
//! - 日程和待办都当作待办条目，一行一条，显示标题与内容（description）。
//! - 今天在最前，其余按日期升序，无日期靠后，已完成的待办沉底。
//! - 新增/编辑/删除都先落本地缓存，再异步回写飞书；失败回滚或把错误留在编辑器里。
//! - 列表懒加载（滚轮向下按页追加 + 底部按钮兜底），不一次性渲染全部。

mod actions;
mod editor;
mod rows;

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use dioxus::prelude::*;

use astrabar::core::calendar::model::CalendarCache;
use astrabar_ui_style::titlebar::TitleBar;

use crate::WINDOW_TITLE;

use crate::lunar_info::{self, DayInfo};

use actions::quick_add;
use editor::{editor_slot, open_new};
use rows::{build_rows, row_item};

/// 每次渲染/追加的条数，滚动到底再追加。
const PAGE: usize = 30;

/// 条目类型：飞书任务（在界面上作为待办展示）/ 飞书日程。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Task,
    Event,
}

/// 内联编辑器状态。`id` 为空表示新建。
#[derive(Clone)]
pub struct Editor {
    pub kind: Kind,
    pub id: String,
    /// 日程更新/删除要带日历 ID。
    pub calendar_id: String,
    pub title: String,
    pub content: String,
    /// 日期 yyyy-mm-dd。
    pub date: String,
    /// 时间 HH:MM；空表示全天（日程）或无具体时刻。
    pub time: String,
    pub error: String,
    pub saving: bool,
}

/// 界面状态：缓存快照 + 当前月 + 选中日 + 输入 + 编辑器。
#[derive(Clone)]
pub struct CalendarState {
    pub cache: CalendarCache,
    pub year: i32,
    pub month: u32,
    pub selected: String,
    pub add_text: String,
    pub add_kind: Kind,
    pub search_text: String,
    pub status: String,
    pub editor: Option<Editor>,
    /// 是否显示选中日的农历详情面板。
    pub show_lunar: bool,
}

impl CalendarState {
    pub fn new(cache: CalendarCache, _remind_minutes: i64) -> Self {
        let today = Local::now();
        let selected = today.format("%Y-%m-%d").to_string();
        let status = cache.status.clone();
        Self {
            cache,
            year: today.year(),
            month: today.month(),
            selected,
            add_text: String::new(),
            add_kind: Kind::Task,
            search_text: String::new(),
            status,
            editor: None,
            show_lunar: true,
        }
    }

    /// 后台同步完成后就地刷新：只换缓存与状态文案，保留用户正在看的月份/选中日/输入。
    pub fn apply_synced(&mut self, cache: CalendarCache) {
        self.status = cache.status.clone();
        self.cache = cache;
    }

    /// 定位到下一项未完成条目所在日期：日程 + 任务，按日期升序轮播，到末尾回到最早。
    pub fn goto_incomplete(&mut self) -> bool {
        let mut dates: Vec<NaiveDate> = self
            .cache
            .events
            .iter()
            .filter(|e| !e.completed && e.start_ts > 0)
            .map(|e| e.start_ts)
            .chain(
                self.cache
                    .tasks
                    .iter()
                    .filter(|t| !t.completed && t.due_ts > 0)
                    .map(|t| t.due_ts),
            )
            .filter_map(|ts| {
                NaiveDate::parse_from_str(
                    &astrabar::core::calendar::model::local_date_of(ts),
                    "%Y-%m-%d",
                )
                .ok()
            })
            .collect();
        dates.sort();
        dates.dedup();
        if dates.is_empty() {
            return false;
        }
        let cur = NaiveDate::parse_from_str(&self.selected, "%Y-%m-%d").unwrap_or(dates[0]);
        let next = dates.iter().find(|d| **d > cur).copied().unwrap_or(dates[0]);
        self.year = next.year();
        self.month = next.month();
        self.selected = next.format("%Y-%m-%d").to_string();
        true
    }

    fn shift_month(&mut self, delta: i32) {
        let total = self.year * 12 + self.month as i32 - 1 + delta;
        self.year = total.div_euclid(12);
        self.month = (total.rem_euclid(12) + 1) as u32;
    }

    fn go_today(&mut self) {
        let now = Local::now();
        self.year = now.year();
        self.month = now.month();
        self.selected = now.format("%Y-%m-%d").to_string();
    }
}

/// 月历的一格。
struct Cell {
    date: String,
    day: u32,
    is_today: bool,
    has_open_event: bool,
    has_open_task: bool,
    has_done_item: bool,
    /// 格子短标签：节日 > 节气 > 农历日。
    badge: String,
    /// 标签类型，用于着色：festival / term / lunar。
    badge_kind: &'static str,
    /// 休 / 班 角标；空表示普通工作日。
    day_type: String,
    /// 空白占位格（上下月位置）：不显示日期、不可点击。
    blank: bool,
}

fn build_cells(st: &CalendarState) -> Vec<Cell> {
    let first =
        NaiveDate::from_ymd_opt(st.year, st.month, 1).unwrap_or_else(|| Local::now().date_naive());
    // 周一为一周起点：Monday=0。
    let week_start = first.weekday().num_days_from_monday() as i32;
    let days_in_month = {
        let (y, m) = if st.month == 12 { (st.year + 1, 1) } else { (st.year, st.month + 1) };
        NaiveDate::from_ymd_opt(y, m, 1)
            .unwrap_or(first)
            .signed_duration_since(first)
            .num_days() as u32
    };
    let today = Local::now().format("%Y-%m-%d").to_string();
    let mut cells = Vec::with_capacity(42);
    // 月首之前的星期位置用空白格占位，不显示上月的日期。
    for _ in 0..week_start {
        cells.push(blank_cell());
    }
    // 只显示当月日期。
    for day in 1..=days_in_month {
        let d = NaiveDate::from_ymd_opt(st.year, st.month, day).unwrap_or(first);
        cells.push(make_cell(st, &d, &today));
    }
    // 末尾补空白格到整行，不显示下月的日期。
    while cells.len() % 7 != 0 {
        cells.push(blank_cell());
    }
    cells
}

/// 空白占位格：用于对齐星期，不显示任何内容。
fn blank_cell() -> Cell {
    Cell {
        date: String::new(),
        day: 0,
        is_today: false,
        has_open_event: false,
        has_open_task: false,
        has_done_item: false,
        badge: String::new(),
        badge_kind: "",
        day_type: String::new(),
        blank: true,
    }
}

fn make_cell(st: &CalendarState, d: &NaiveDate, today: &str) -> Cell {
    let date = d.format("%Y-%m-%d").to_string();
    let mut has_open_event = false;
    let mut has_done_item = false;
    for e in st.cache.events_on(&date) {
        if e.completed {
            has_done_item = true
        } else {
            has_open_event = true
        }
    }
    let mut has_open_task = false;
    for t in st.cache.tasks_on(&date) {
        if t.completed {
            has_done_item = true
        } else {
            has_open_task = true
        }
    }
    let info = lunar_info::day_info(*d);
    let (badge, badge_kind) = if !info.festivals.is_empty() {
        // 节日优先（春节、清明、劳动节…），最多 4 字避免撑破格子。
        let f = &info.festivals[0];
        (f.chars().take(4).collect::<String>(), "festival")
    } else if !info.solar_term.is_empty() {
        (info.solar_term.clone(), "term")
    } else {
        (info.badge.clone(), "lunar")
    };
    Cell {
        date: date.clone(),
        day: d.day(),
        is_today: date == today,
        has_open_event,
        has_open_task,
        has_done_item,
        badge,
        badge_kind,
        day_type: info.day_type,
        blank: false,
    }
}

/// 时间戳 → HH:MM。
fn hhmm(ts: i64) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_default()
}

/// 渲染后测量 `.app` 的自然高度并让窗口贴合。
/// 用 use_effect：每次 month / 黄历展开 / 行数相关的响应式读取变化后，
/// DOM 提交完再测，避免在 DOM 更新前读到旧高度。
fn auto_fit_window(st: Signal<CalendarState>, shown: usize) {
    use_effect(move || {
        // 订阅会影响左侧内容高度的状态：月份、黄历面板展开、已渲染条数。
        let _ = st.read().year;
        let _ = st.read().month;
        let _ = st.read().show_lunar;
        let _ = shown;
        let eval = document::eval(
            r#"
            const app = document.querySelector('.app');
            const cal = document.querySelector('.calendar');
            if (!app || !cal) return { content: 0, viewport: 0 };
            const appTop = app.getBoundingClientRect().top;
            // 左栏子元素均为 flex:0 0 auto，最后一块（黄历面板或月历格子）的
            // 底边即内容自然高度；加上左栏底部内边距得到窗口应有的客户区高度。
            const last = cal.lastElementChild;
            const bottom = last ? last.getBoundingClientRect().bottom : cal.getBoundingClientRect().bottom;
            const padBottom = parseFloat(getComputedStyle(cal).paddingBottom) || 0;
            const content = Math.ceil(bottom - appTop + padBottom + 2);
            return { content: content < 300 ? 300 : content, viewport: window.innerHeight };
            "#,
        );
        spawn(async move {
            if let Ok(v) = eval.join::<serde_json::Value>().await {
                let content = v.get("content").and_then(|x| x.as_f64()).unwrap_or(0.0);
                let viewport = v.get("viewport").and_then(|x| x.as_f64()).unwrap_or(0.0);
                astrabar_ui_style::window_fit::set_client_height_from_content(content, viewport);
            }
        });
    });
}

pub fn view() -> Element {
    let mut st = use_context::<Signal<CalendarState>>();
    // 已渲染条数，滚动/点按钮时按页追加。
    let mut visible = use_signal(|| PAGE);
    // 滚轮加载节流时间戳（非响应式，避免写入触发重渲染）。
    let last_wheel = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(std::time::Instant::now())));

    let s = st.read();
    let cells = build_cells(&s);
    let month_title = format!("{}年{}月", s.year, s.month);
    let selected = s.selected.clone();
    let status = s.status.clone();
    let add_text = s.add_text.clone();
    let add_kind = s.add_kind;
    let search_text = s.search_text.clone();
    let today = Local::now().format("%Y-%m-%d").to_string();
    let rows = build_rows(&s.cache, &search_text, &today);
    let incomplete = s.cache.incomplete_count();
    let synced_at = s.cache.synced_at;
    let editor = s.editor.clone();
    let show_lunar = s.show_lunar;
    drop(s);

    // 选中日的完整农历详情；日期非法时给空信息。
    let selected_info: DayInfo = NaiveDate::parse_from_str(&selected, "%Y-%m-%d")
        .map(lunar_info::day_info)
        .unwrap_or_default();
    let sel_weekday = NaiveDate::parse_from_str(&selected, "%Y-%m-%d")
        .map(|d| match d.weekday() {
            chrono::Weekday::Mon => "星期一", chrono::Weekday::Tue => "星期二",
            chrono::Weekday::Wed => "星期三", chrono::Weekday::Thu => "星期四",
            chrono::Weekday::Fri => "星期五", chrono::Weekday::Sat => "星期六",
            chrono::Weekday::Sun => "星期日",
        })
        .unwrap_or("");
    let yi_text = selected_info.yi.join(" · ");
    let ji_text = selected_info.ji.join(" · ");
    let season_text = {
        let mut parts: Vec<String> = Vec::new();
        if !selected_info.shu_jiu.is_empty() { parts.push(selected_info.shu_jiu.clone()); }
        if !selected_info.fu.is_empty() { parts.push(selected_info.fu.clone()); }
        if !selected_info.hou.is_empty() { parts.push(selected_info.hou.clone()); }
        parts.join(" · ")
    };

    let total = rows.len();
    let shown = (*visible.read()).min(total);
    let has_more = shown < total;
    // 渲染后按左侧内容自然高度贴合窗口（月份/黄历展开/列表条数变化时重算）。
    auto_fit_window(st, shown);
    let sync_text = if synced_at == 0 {
        "未同步".to_string()
    } else {
        Local
            .timestamp_opt(synced_at, 0)
            .single()
            .map(|dt| dt.format("%m-%d %H:%M").to_string())
            .unwrap_or_default()
    };
    let status_line = if status.is_empty() {
        format!("同步于 {sync_text}")
    } else {
        format!("{status} · 同步于 {sync_text}")
    };
    let empty_title = if search_text.trim().is_empty() {
        "还没有日程或飞书任务"
    } else {
        "没有匹配的条目"
    };
    let add_placeholder = if add_kind == Kind::Event {
        "+ 在选中日期加日程，回车确认"
    } else {
        "+ 加飞书任务（待办），回车确认"
    };

    rsx! {
        div { class: "app",
            TitleBar {
                title: WINDOW_TITLE.to_string(),
                status: status_line.clone(),
                online: synced_at != 0,
            }
            div { class: "main",
                div { class: "calendar",
                    div { class: "cal-head",
                        button { class: "navbtn", onclick: move |_| st.write().shift_month(-1), "‹" }
                        span { class: "month", "{month_title}" }
                        button { class: "navbtn", onclick: move |_| st.write().shift_month(1), "›" }
                        button { class: "today", onclick: move |_| st.write().go_today(), "今天" }
                        input {
                            class: "search", r#type: "text", placeholder: "搜索标题或内容",
                            value: "{search_text}",
                            oninput: move |e| st.write().search_text = e.value(),
                        }
                    }
                    div { class: "weekrow",
                        for w in ["一", "二", "三", "四", "五", "六", "日"] {
                            span { "{w}" }
                        }
                    }
                    div { class: "grid",
                        for (idx, cell) in cells.into_iter().enumerate() {
                            if cell.blank {
                                div { key: "blank-{idx}", class: "cell blank" }
                            } else {
                                button {
                                    key: "{cell.date}",
                                    class: {
                                        let mut c = String::from("cell");
                                        if cell.date == selected { c.push_str(" selected"); }
                                        else if cell.is_today { c.push_str(" today-num"); }
                                        // 整个格子按状态染色，替代原来的底部打点。
                                        if cell.has_open_event { c.push_str(" has-event"); }
                                        else if cell.has_open_task { c.push_str(" has-task"); }
                                        else if cell.has_done_item { c.push_str(" has-done"); }
                                        c
                                    },
                                    onclick: move |_| st.write().selected = cell.date.clone(),
                                    if cell.day_type == "休" {
                                        span { class: "day-type rest", "休" }
                                    } else if cell.day_type == "班" {
                                        span { class: "day-type work", "班" }
                                    }
                                    span { class: "cal-day", "{cell.day}" }
                                    if !cell.badge.is_empty() {
                                        span { class: "cal-badge {cell.badge_kind}", "{cell.badge}" }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "lunar-panel",
                        button {
                            class: "lunar-toggle",
                            onclick: move |_| {
                                let mut s = st.write();
                                s.show_lunar = !s.show_lunar;
                            },
                            span { class: "lunar-title", "农历 · 黄历" }
                            span { class: "lunar-selected", "{selected} {sel_weekday}" }
                            span { class: "lunar-arrow", if show_lunar { "▾" } else { "▸" } }
                        }
                        if show_lunar {
                            div { class: "lunar-body",
                                div { class: "lunar-headline",
                                    span { class: "lunar-full", "{selected_info.lunar_full}" }
                                    if !selected_info.solar_term.is_empty() {
                                        span { class: "lunar-term", "{selected_info.solar_term}" }
                                    }
                                    for f in selected_info.festivals.iter() {
                                        span { class: "lunar-festival", "{f}" }
                                    }
                                    if !selected_info.holiday.is_empty() {
                                        span { class: "lunar-holiday", "{selected_info.holiday}" }
                                    }
                                }
                                div { class: "lunar-grid",
                                    div { class: "lunar-cell yi",
                                        span { class: "lunar-key", "宜" }
                                        span { class: "lunar-val", "{yi_text}" }
                                    }
                                    div { class: "lunar-cell ji",
                                        span { class: "lunar-key", "忌" }
                                        span { class: "lunar-val", "{ji_text}" }
                                    }
                                    div { class: "lunar-cell",
                                        span { class: "lunar-key", "时节" }
                                        span { class: "lunar-val", "{season_text}" }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "todos",
                    div { class: "todo-head",
                        span { class: "todo-title", "日程与待办" }
                        if incomplete > 0 {
                            button {
                                class: "todo-count actionable",
                                title: "定位到下一项未完成待办",
                                onclick: move |_| { st.write().goto_incomplete(); },
                                "{incomplete} 项未完成"
                            }
                        } else {
                            span { class: "todo-count", "全部完成" }
                        }
                        button {
                            class: "newbtn", title: "新建（按下方类型）",
                            onclick: move |_| open_new(st),
                            "＋"
                        }
                    }
                    div { class: "todo-list",
                        // 懒加载：滚轮向下时按页追加（WebView2 下 onscroll 拿不到位置，改用 wheel 方向）。
                        onwheel: {
                            let mut visible = visible;
                            let last_wheel = last_wheel.clone();
                            move |e: Event<WheelData>| {
                                let dy = e.delta().strip_units().y;
                                if dy <= 0.0 || shown >= total {
                                    return;
                                }
                                let now = std::time::Instant::now();
                                let mut last = last_wheel.borrow_mut();
                                if now.duration_since(*last).as_millis() < 250 {
                                    return;
                                }
                                *last = now;
                                let mut v = visible.write();
                                *v = (*v + PAGE).min(total);
                            }
                        },
                        if total == 0 {
                            div { class: "empty",
                                div { class: "empty-icon",
                                    svg {
                                        width: "26", height: "26", view_box: "0 0 24 24",
                                        fill: "none", stroke: "currentColor", stroke_width: "1.6",
                                        stroke_linecap: "round", stroke_linejoin: "round",
                                        rect { x: "3", y: "5", width: "18", height: "16", rx: "2.5" }
                                        path { d: "M3 10h18M8 3v4M16 3v4M8 14h3M8 17h6" }
                                    }
                                }
                                div { class: "empty-title", "{empty_title}" }
                                div { "在下方输入标题，回车即可添加；点条目可编辑内容" }
                            }
                        }
                        for r in rows.into_iter().take(shown) {
                            {row_item(st, r)}
                        }
                        if has_more {
                            div { class: "load-more",
                                onclick: move |_| {
                                    let mut v = visible.write();
                                    *v = (*v + PAGE).min(total);
                                },
                                "加载更多（还有 {total - shown} 条）"
                            }
                        }
                    }
                    div { class: "add-row",
                        div { class: "seg",
                            button {
                                class: if add_kind == Kind::Task { "seg-btn active" } else { "seg-btn" },
                                onclick: move |_| st.write().add_kind = Kind::Task,
                                "飞书任务"
                            }
                            button {
                                class: if add_kind == Kind::Event { "seg-btn active" } else { "seg-btn" },
                                onclick: move |_| st.write().add_kind = Kind::Event,
                                "日程"
                            }
                        }
                        input {
                            class: "add-input", r#type: "text", placeholder: "{add_placeholder}",
                            value: "{add_text}",
                            oninput: move |e| st.write().add_text = e.value(),
                            onkeydown: move |e| {
                                if e.key() == dioxus::prelude::Key::Enter {
                                    quick_add(st);
                                }
                            },
                        }
                    }
                    if editor.is_some() {
                        {editor_slot(st, editor.clone())}
                    }
                }
            }
        }
    }
}

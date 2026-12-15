//! 右侧统一列表：把日程与待办摊平成同一行数据，排序后交给 rsx 渲染。

use chrono::{Datelike, Local, NaiveDate};
use dioxus::prelude::*;

use astrabar::core::calendar::model::{local_date_of, CalendarCache};

use super::editor::open_editor;
use super::{hhmm, Kind};
use crate::view::actions::{delete_row, toggle_event, toggle_task};

/// 完成态标题前缀：只改界面显示，不写回飞书原标题。
const DONE_PREFIX: &str = "[已完成] ";

/// 去掉可能已存在的完成前缀，拿到用于同步的「原始标题」。
pub(super) fn source_title(title: &str) -> String {
    title
        .trim_start()
        .strip_prefix(DONE_PREFIX)
        .unwrap_or(title)
        .to_string()
}

/// 生成带完成前缀的标题，用于写回飞书。
pub(super) fn completed_title(title: &str) -> String {
    format!("{DONE_PREFIX}{}", source_title(title))
}

/// 标题显示文案：已完成时前面加 `[已完成]`，并避免重复叠加。
fn display_title(title: &str, done: bool) -> String {
    let raw = source_title(title);
    if done {
        completed_title(&raw)
    } else {
        raw
    }
}

/// 一行（日程或待办）的展示数据。
#[derive(Clone)]
pub(super) struct RowView {
    pub kind: Kind,
    pub id: String,
    pub calendar_id: String,
    /// 原始标题，供编辑器回填；不完成态前缀。
    pub title: String,
    /// 列表展示标题，完成时带 `[已完成]` 前缀。
    pub display_title: String,
    pub content: String,
    pub meta: String,
    pub done: bool,
    /// 日程开始时间 / 待办截止时间（秒，0 表示没有）。
    pub ts: i64,
    pub all_day: bool,
    /// 日程能否编辑/删除（订阅日历或他人日程为 false）。
    pub editable: bool,
    key: (u8, u8, i64, u8),
}

/// 今天 / 12月15日；跨年或异常时退回原日期。
fn day_short(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let d = local_date_of(ts);
    if d == Local::now().format("%Y-%m-%d").to_string() {
        return "今天".into();
    }
    match NaiveDate::parse_from_str(&d, "%Y-%m-%d") {
        Ok(x) => format!("{}月{}日", x.month(), x.day()),
        Err(_) => d,
    }
}

/// 日期分组：今天 0 → 将来 1 → 无日期 2 → 过期 3（过期的按最近优先）。
fn day_rank(ts: i64, today: &str) -> (u8, i64) {
    if ts <= 0 {
        return (2, i64::MAX);
    }
    let d = local_date_of(ts);
    if d == today {
        (0, ts)
    } else if d.as_str() > today {
        (1, ts)
    } else {
        (3, i64::MAX - ts)
    }
}

/// 待办截止时间的展示文案：今天 / 具体日期 / 无截止日期。
fn due_label(ts: i64) -> String {
    if ts <= 0 {
        return "无截止日期".into();
    }
    let d = local_date_of(ts);
    if d == Local::now().format("%Y-%m-%d").to_string() {
        return "今天".into();
    }
    match NaiveDate::parse_from_str(&d, "%Y-%m-%d") {
        Ok(x) => {
            let wd = ["一", "二", "三", "四", "五", "六", "日"];
            format!(
                "{}月{}日 周{}",
                x.month(),
                x.day(),
                wd[x.weekday().num_days_from_monday() as usize]
            )
        }
        Err(_) => d,
    }
}

/// 合并日程与待办，按「今天优先 → 日期升序 → 无日期靠后 → 已完成沉底」排序。
pub(super) fn build_rows(cache: &CalendarCache, search: &str, today: &str) -> Vec<RowView> {
    let needle = search.trim().to_lowercase();
    let mut out: Vec<RowView> = Vec::with_capacity(cache.events.len() + cache.tasks.len());

    for e in &cache.events {
        if !needle.is_empty()
            && !e.title.to_lowercase().contains(&needle)
            && !e.description.to_lowercase().contains(&needle)
        {
            continue;
        }
        let (rank, ts_key) = day_rank(e.start_ts, today);
        let mut meta_parts = vec![if e.all_day { "全天".into() } else { hhmm(e.start_ts) }];
        let date_text = day_short(e.start_ts);
        if !date_text.is_empty() {
            meta_parts.push(date_text);
        }
        if !e.location.is_empty() {
            meta_parts.push(e.location.clone());
        }
        if !e.calendar_name.is_empty() {
            meta_parts.push(e.calendar_name.clone());
        }
        out.push(RowView {
            kind: Kind::Event,
            id: e.id.clone(),
            calendar_id: e.calendar_id.clone(),
            title: e.title.clone(),
            display_title: display_title(&e.title, e.completed),
            content: e.description.clone(),
            meta: meta_parts.join(" · "),
            done: e.completed,
            ts: e.start_ts,
            all_day: e.all_day,
            editable: e.editable,
            // 同一天里日程排在待办前面；已完成的和任务一样沉底。
            key: (e.completed as u8, rank, ts_key, 0),
        });
    }

    for t in &cache.tasks {
        if !needle.is_empty()
            && !t.title.to_lowercase().contains(&needle)
            && !t.description.to_lowercase().contains(&needle)
        {
            continue;
        }
        let (rank, ts_key) = day_rank(t.due_ts, today);
        out.push(RowView {
            kind: Kind::Task,
            id: t.id.clone(),
            calendar_id: String::new(),
            title: t.title.clone(),
            // 任务有真实完成态，沿用划掉样式即可；`[已完成]` 前缀只用于日程标题。
            display_title: t.title.clone(),
            content: t.description.clone(),
            meta: format!("飞书任务 · 截止 {}", due_label(t.due_ts)),
            done: t.completed,
            ts: t.due_ts,
            all_day: false,
            editable: true,
            key: (t.completed as u8, rank, ts_key, 1),
        });
    }

    out.sort_by_key(|r| r.key);
    out
}

/// 一行：日程与飞书任务统一用勾选框样式；勾选完成、点行编辑、右侧改删。
pub(super) fn row_item(st: Signal<super::CalendarState>, r: RowView) -> Element {
    let is_event = r.kind == Kind::Event;
    let read_only = is_event && !r.editable;
    let mut classes = vec!["todo-item"];
    if r.done {
        classes.push("done");
    }
    if is_event {
        classes.push("evt");
    }
    if read_only {
        classes.push("readonly");
    }
    let class = classes.join(" ");
    let r_click = r.clone();
    let r_toggle = r.clone();
    let r_edit = r.clone();
    let r_del = r.clone();
    let display_title = r.display_title.clone();
    let done = r.done;
    let meta = if read_only {
        format!("{} · 只读（订阅或他人日程）", r.meta)
    } else {
        r.meta.clone()
    };
    rsx! {
        div { class: "{class}",
            // 只读日程点整行不打开编辑器（飞书不允许非组织者改删），但本地完成勾选仍可用。
            onclick: move |_| {
                if !read_only {
                    open_editor(st, &r_click);
                }
            },
            button {
                class: if done { "check on" } else { "check" },
                disabled: read_only,
                title: if read_only {
                    "只读日程无法修改飞书标题"
                } else if is_event {
                    "标记日程完成/未完成（会同步修改飞书标题）"
                } else {
                    "标记任务完成/未完成"
                },
                onclick: move |e| {
                    e.stop_propagation();
                    if is_event {
                        toggle_event(
                            st,
                            r_toggle.id.clone(),
                            r_toggle.calendar_id.clone(),
                            !r_toggle.done,
                        );
                    } else {
                        toggle_task(st, r_toggle.id.clone(), !r_toggle.done);
                    }
                },
                if done { "✓" } else { "" }
            }
            div { class: "todo-body",
                div { class: "todo-text", "{display_title}" }
                if !r.content.is_empty() {
                    div { class: "row-content", "{r.content}" }
                }
                div { class: "todo-when", "{meta}" }
            }
            if !read_only {
                button {
                    class: "edit", title: "编辑",
                    onclick: move |e| { e.stop_propagation(); open_editor(st, &r_edit); },
                    "✎"
                }
                button {
                    class: "del", title: "删除",
                    onclick: move |e| {
                        e.stop_propagation();
                        delete_row(st, r_del.kind, r_del.id.clone(), r_del.calendar_id.clone());
                    },
                    "×"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_title_prefix_is_not_stacked() {
        assert_eq!(completed_title("评审"), "[已完成] 评审");
        assert_eq!(completed_title("[已完成] 评审"), "[已完成] 评审");
        assert_eq!(source_title("[已完成] 评审"), "评审");
        assert_eq!(display_title("[已完成] 评审", true), "[已完成] 评审");
        assert_eq!(display_title("[已完成] 评审", false), "评审");
    }
}

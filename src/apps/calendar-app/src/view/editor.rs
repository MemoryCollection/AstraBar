//! 内联编辑器：新建/编辑日程与待办，保存时写飞书。

use chrono::NaiveDate;
use dioxus::prelude::*;

use astrabar::core::calendar::client::EventInput;
use astrabar::core::calendar::model::{local_date_of, CalEvent, CalTask};

use super::rows::RowView;
use super::{hhmm, CalendarState, Editor, Kind};
use crate::save_cache;

/// 按需渲染编辑器（Option 包装，避免 rsx 里写 if-let）。
pub(super) fn editor_slot(st: Signal<CalendarState>, ed: Option<Editor>) -> Element {
    match ed {
        Some(e) => editor_panel(st, e),
        None => rsx! {},
    }
}

/// 内联编辑/新建面板：标题、内容、日期、时间，保存后回写飞书。
fn editor_panel(mut st: Signal<CalendarState>, ed: Editor) -> Element {
    let heading = if ed.id.is_empty() {
        if ed.kind == Kind::Event { "新建日程" } else { "新建飞书任务" }
    } else if ed.kind == Kind::Event {
        "编辑日程"
    } else {
        "编辑飞书任务"
    };
    let hint = if ed.kind == Kind::Event {
        "时间留空表示全天日程，默认 1 小时"
    } else {
        "飞书任务作为待办显示；这里的时间是截止时间，留空表示只有日期"
    };
    let is_existing = !ed.id.is_empty();
    let title = ed.title.clone();
    let content = ed.content.clone();
    let date = ed.date.clone();
    let time = ed.time.clone();
    let error = ed.error.clone();
    let saving = ed.saving;
    let r_del = ed.clone();

    rsx! {
        div { class: "editor",
            div { class: "editor-head",
                span { class: "editor-title", "{heading}" }
                button {
                    class: "ed-close", title: "关闭",
                    onclick: move |_| st.write().editor = None,
                    "×"
                }
            }
            input {
                class: "ed-input", r#type: "text", placeholder: "标题",
                value: "{title}",
                oninput: move |e| {
                    let mut s = st.write();
                    if let Some(x) = s.editor.as_mut() { x.title = e.value(); }
                },
            }
            textarea {
                class: "ed-input ed-area", placeholder: "内容（可留空）",
                value: "{content}",
                oninput: move |e| {
                    let mut s = st.write();
                    if let Some(x) = s.editor.as_mut() { x.content = e.value(); }
                },
            }
            div { class: "ed-row",
                input {
                    class: "ed-input", r#type: "text", placeholder: "日期 2026-12-13",
                    value: "{date}",
                    oninput: move |e| {
                        let mut s = st.write();
                        if let Some(x) = s.editor.as_mut() { x.date = e.value(); }
                    },
                }
                input {
                    class: "ed-input ed-time", r#type: "text", placeholder: "时间 09:00",
                    value: "{time}",
                    oninput: move |e| {
                        let mut s = st.write();
                        if let Some(x) = s.editor.as_mut() { x.time = e.value(); }
                    },
                }
            }
            div { class: "ed-hint", "{hint}" }
            if !error.is_empty() {
                div { class: "ed-error", "{error}" }
            }
            div { class: "ed-actions",
                button {
                    class: "ed-primary",
                    disabled: saving,
                    onclick: move |_| save_editor(st),
                    if saving { "保存中…" } else { "保存" }
                }
                button {
                    class: "ed-ghost",
                    onclick: move |_| st.write().editor = None,
                    "取消"
                }
                if is_existing {
                    button {
                        class: "ed-danger",
                        onclick: move |_| {
                            super::actions::delete_row(
                                st, r_del.kind, r_del.id.clone(), r_del.calendar_id.clone(),
                            );
                        },
                        "删除"
                    }
                }
            }
        }
    }
}

/// 打开编辑器：按行数据回填标题/内容/日期/时间。
pub(super) fn open_editor(mut st: Signal<CalendarState>, r: &RowView) {
    let fallback_date = st.read().selected.clone();
    let date = if r.ts > 0 { local_date_of(r.ts) } else { fallback_date };
    let time = if r.kind == Kind::Event && r.all_day {
        String::new()
    } else if r.ts > 0 {
        hhmm(r.ts)
    } else {
        String::new()
    };
    st.write().editor = Some(Editor {
        kind: r.kind,
        id: r.id.clone(),
        calendar_id: r.calendar_id.clone(),
        title: r.title.clone(),
        content: r.content.clone(),
        date,
        time,
        error: String::new(),
        saving: false,
    });
}

/// 新建空编辑器（类型跟随下方分段选择，日期用选中日）。
pub(super) fn open_new(mut st: Signal<CalendarState>) {
    let (kind, selected) = {
        let s = st.read();
        (s.add_kind, s.selected.clone())
    };
    st.write().editor = Some(Editor {
        kind,
        id: String::new(),
        calendar_id: String::new(),
        title: String::new(),
        content: String::new(),
        date: selected,
        time: if kind == Kind::Task { "18:00".into() } else { String::new() },
        error: String::new(),
        saving: false,
    });
}

fn parse_hm(s: &str) -> Option<(i64, i64)> {
    let mut parts = s.split(':');
    let h: i64 = parts.next()?.trim().parse().ok()?;
    let m: i64 = parts.next()?.trim().parse().ok()?;
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Some((h, m))
}

/// 日期 + 时间 → (开始, 结束, 是否全天)。时间留空按全天处理（结束为当天 23:59:59）。
fn compose_times(date: &str, time: &str) -> Result<(i64, i64, bool), String> {
    let d = NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d")
        .map_err(|_| "日期格式应为 2026-12-13".to_string())?;
    let day = astrabar::core::calendar::model::day_start_of(&d.format("%Y-%m-%d").to_string());
    if day == 0 {
        return Err("日期无效".into());
    }
    let t = time.trim();
    if t.is_empty() {
        return Ok((day, day + 86399, true));
    }
    let (h, m) = parse_hm(t).ok_or_else(|| "时间格式应为 09:00".to_string())?;
    let start = day + h * 3600 + m * 60;
    // 日程默认一小时；待办只用到开始时间。
    Ok((start, start + 3600, false))
}

/// 保存编辑器内容：新建走 create，已有走 update，成功后写缓存并关闭。
fn save_editor(mut st: Signal<CalendarState>) {
    let Some(ed) = st.read().editor.clone() else { return };
    if ed.saving {
        return;
    }
    let title = ed.title.trim().to_string();
    if title.is_empty() {
        let mut s = st.write();
        if let Some(x) = s.editor.as_mut() {
            x.error = "标题不能为空".into();
        }
        return;
    }
    let (start_ts, end_ts, all_day) = match compose_times(&ed.date, &ed.time) {
        Ok(v) => v,
        Err(e) => {
            let mut s = st.write();
            if let Some(x) = s.editor.as_mut() {
                x.error = e;
            }
            return;
        }
    };
    let is_new = ed.id.trim().is_empty();
    {
        let mut s = st.write();
        if let Some(x) = s.editor.as_mut() {
            x.saving = true;
            x.error.clear();
        }
    }

    spawn(async move {
        let kind = ed.kind;
        let id = ed.id.clone();
        let cal = ed.calendar_id.clone();
        let content = ed.content.trim().to_string();
        let res = tokio::task::spawn_blocking(move || -> Result<SaveOutcome, String> {
            match kind {
                Kind::Event => {
                    let input = EventInput {
                        title: title.clone(),
                        description: content.clone(),
                        start_ts,
                        end_ts,
                        all_day,
                    };
                    if is_new {
                        astrabar::core::calendar::create_event(input, &cal).map(SaveOutcome::Event)
                    } else {
                        astrabar::core::calendar::update_event(&cal, &id, input)?;
                        Ok(SaveOutcome::Event(CalEvent {
                            id,
                            title,
                            description: content,
                            start_ts,
                            end_ts,
                            all_day,
                            calendar_id: cal,
                            ..Default::default()
                        }))
                    }
                }
                Kind::Task => {
                    let due = start_ts;
                    if is_new {
                        astrabar::core::calendar::create_task(&title, &content, due)
                            .map(SaveOutcome::NewTask)
                    } else {
                        astrabar::core::calendar::update_task(&id, &title, &content, due)?;
                        Ok(SaveOutcome::TaskFields {
                            id,
                            title,
                            description: content,
                            due_ts: due,
                        })
                    }
                }
            }
        })
        .await;

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut s = st.write();
            match res {
                Ok(Ok(outcome)) => {
                    apply_outcome(&mut s, outcome);
                    s.editor = None;
                    let c = s.cache.clone();
                    save_cache(&c);
                }
                Ok(Err(e)) => {
                    if let Some(x) = s.editor.as_mut() {
                        x.saving = false;
                        x.error = e;
                    }
                }
                Err(e) => {
                    if let Some(x) = s.editor.as_mut() {
                        x.saving = false;
                        x.error = format!("保存失败：{e}");
                    }
                }
            }
        }));
    });
}

/// 保存成功的写回结果。
pub(super) enum SaveOutcome {
    Event(CalEvent),
    NewTask(CalTask),
    TaskFields {
        id: String,
        title: String,
        description: String,
        due_ts: i64,
    },
}

pub(super) fn apply_outcome(s: &mut CalendarState, outcome: SaveOutcome) {
    match outcome {
        SaveOutcome::Event(e) => {
            if let Some(slot) = s.cache.events.iter_mut().find(|x| x.id == e.id) {
                slot.title = e.title;
                slot.description = e.description;
                slot.start_ts = e.start_ts;
                slot.end_ts = e.end_ts;
                slot.all_day = e.all_day;
                if !e.calendar_id.is_empty() {
                    slot.calendar_id = e.calendar_id;
                }
            } else {
                s.cache.events.push(e);
            }
            s.status = "日程已保存".into();
        }
        SaveOutcome::NewTask(t) => {
            if let Some(slot) = s.cache.tasks.iter_mut().find(|x| x.id == t.id) {
                *slot = t;
            } else {
                s.cache.tasks.push(t);
            }
            s.status = "飞书任务已保存".into();
        }
        SaveOutcome::TaskFields { id, title, description, due_ts } => {
            if let Some(t) = s.cache.tasks.iter_mut().find(|x| x.id == id) {
                t.title = title;
                t.description = description;
                t.due_ts = due_ts;
            }
            s.status = "飞书任务已保存".into();
        }
    }
}

/// 供 actions 复用的时间解析（快速添加用）。
pub(super) fn compose_times_for_quick(date: &str, time: &str) -> Result<(i64, i64, bool), String> {
    compose_times(date, time)
}

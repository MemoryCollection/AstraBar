//! 列表上的动作：快速添加、勾选完成、删除；远端失败时回滚。

use chrono::Local;
use dioxus::prelude::*;

use astrabar::core::calendar::client::EventInput;

use super::editor::{apply_outcome, compose_times_for_quick, SaveOutcome};
use super::rows::{completed_title, source_title};
use super::{CalendarState, Kind};
use crate::save_cache;

/// 快速添加：只填标题，日程按选中日全天、待办按选中日 18:00，直接同步到飞书。
pub(super) fn quick_add(mut st: Signal<CalendarState>) {
    let (text, kind, date) = {
        let s = st.read();
        (s.add_text.trim().to_string(), s.add_kind, s.selected.clone())
    };
    if text.is_empty() {
        return;
    }
    let (start_ts, end_ts, all_day) =
        match compose_times_for_quick(&date, if kind == Kind::Task { "18:00" } else { "" }) {
            Ok(v) => v,
            Err(e) => {
                st.write().status = e;
                return;
            }
        };
    {
        let mut s = st.write();
        s.add_text.clear();
        s.status = "正在添加…".into();
    }

    spawn(async move {
        let title = text.clone();
        let res = tokio::task::spawn_blocking(move || -> Result<SaveOutcome, String> {
            match kind {
                Kind::Event => {
                    let input = EventInput {
                        title,
                        description: String::new(),
                        start_ts,
                        end_ts,
                        all_day,
                    };
                    astrabar::core::calendar::create_event(input, "").map(SaveOutcome::Event)
                }
                Kind::Task => astrabar::core::calendar::create_task(&title, "", start_ts)
                    .map(SaveOutcome::NewTask),
            }
        })
        .await;

        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut s = st.write();
            match res {
                Ok(Ok(outcome)) => {
                    apply_outcome(&mut s, outcome);
                    let c = s.cache.clone();
                    save_cache(&c);
                }
                Ok(Err(e)) => {
                    // 添加失败：把刚清空的标题还回输入框，方便重试。
                    if s.add_text.trim().is_empty() {
                        s.add_text = text.clone();
                    }
                    s.status = format!("添加失败：{e}");
                }
                Err(e) => {
                    s.status = format!("添加失败：{e}");
                }
            }
        }));
    });
}

/// 勾选 / 取消勾选日程：飞书没有完成态，用标题前缀代替。
/// 勾选写 `[已完成] 原标题`，取消则去掉前缀；本地先改，远端 PATCH 失败时整体回滚。
pub(super) fn toggle_event(
    mut st: Signal<CalendarState>,
    id: String,
    calendar_id: String,
    completed: bool,
) {
    let (old_title, new_title, description, start_ts, end_ts, all_day) = {
        let mut s = st.write();
        let Some(e) = s.cache.events.iter_mut().find(|e| e.id == id) else { return };
        let old_title = e.title.clone();
        let new_title = if completed {
            completed_title(&old_title)
        } else {
            source_title(&old_title)
        };
        e.title = new_title.clone();
        e.completed = completed;
        (
            old_title,
            new_title,
            e.description.clone(),
            e.start_ts,
            e.end_ts,
            e.all_day,
        )
    };
    {
        let mut s = st.write();
        s.status = if completed {
            "正在同步日程完成状态…".into()
        } else {
            "正在同步日程恢复…".into()
        };
        let c = s.cache.clone();
        save_cache(&c);
    }

    spawn(async move {
        let eid = id.clone();
        let cid = calendar_id.clone();
        let title = new_title.clone();
        let res = tokio::task::spawn_blocking(move || {
            let input = EventInput {
                title,
                description,
                start_ts,
                end_ts,
                all_day,
            };
            astrabar::core::calendar::update_event(&cid, &eid, input)
        })
        .await;
        let err = match res {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e),
            Err(e) => Some(format!("同步日程标题失败: {e}")),
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut s = st.write();
            if let Some(e) = err {
                if let Some(ev) = s.cache.events.iter_mut().find(|ev| ev.id == id) {
                    ev.title = old_title.clone();
                    ev.completed = !completed;
                }
                s.status = format!("标记日程失败，已回滚：{e}");
            } else {
                s.status = if completed {
                    "日程已完成（飞书标题已更新）".into()
                } else {
                    "日程已恢复（飞书标题已更新）".into()
                };
            }
            let c = s.cache.clone();
            save_cache(&c);
        }));
    });
}

/// 勾选 / 取消勾选待办：本地立即翻转并落盘；远端任务异步回写飞书，失败回滚本地并提示。
pub(super) fn toggle_task(mut st: Signal<CalendarState>, id: String, completed: bool) {
    {
        let mut s = st.write();
        if let Some(t) = s.cache.tasks.iter_mut().find(|t| t.id == id) {
            t.completed = completed;
            t.complete_ts = if completed { Local::now().timestamp() } else { 0 };
        }
        let c = s.cache.clone();
        save_cache(&c);
    }
    if !astrabar::core::calendar::is_remote_task(&id) {
        return;
    }
    spawn(async move {
        let task_id = id.clone();
        let res = tokio::task::spawn_blocking(move || {
            astrabar::core::calendar::push_task_completed(&task_id, completed)
        })
        .await;
        let err = match res {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e),
            Err(e) => Some(format!("回写任务失败: {e}")),
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut s = st.write();
            if let Some(e) = err {
                if let Some(t) = s.cache.tasks.iter_mut().find(|t| t.id == id) {
                    t.completed = !completed;
                    t.complete_ts = if !completed { Local::now().timestamp() } else { 0 };
                }
                s.status = format!("回写失败，已回滚：{e}");
            } else {
                s.status = if completed {
                    "飞书任务已完成".into()
                } else {
                    "飞书任务已恢复未完成".into()
                };
            }
            let c = s.cache.clone();
            save_cache(&c);
        }));
    });
}

pub(super) fn delete_row(st: Signal<CalendarState>, kind: Kind, id: String, calendar_id: String) {
    match kind {
        Kind::Event => delete_event_row(st, id, calendar_id),
        Kind::Task => delete_task_row(st, id),
    }
}

/// 删除日程：本地先移除，远端异步删除，失败放回。
fn delete_event_row(mut st: Signal<CalendarState>, id: String, calendar_id: String) {
    let removed = {
        let mut s = st.write();
        let Some(idx) = s.cache.events.iter().position(|e| e.id == id) else { return };
        let e = s.cache.events.remove(idx);
        s.editor = None;
        let c = s.cache.clone();
        save_cache(&c);
        e
    };
    spawn(async move {
        let eid = removed.id.clone();
        let cal = if calendar_id.trim().is_empty() {
            removed.calendar_id.clone()
        } else {
            calendar_id
        };
        let res = tokio::task::spawn_blocking(move || {
            astrabar::core::calendar::delete_event(&cal, &eid)
        })
        .await;
        let err = match res {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e),
            Err(e) => Some(format!("回写删除失败: {e}")),
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut s = st.write();
            if let Some(e) = err {
                if !s.cache.events.iter().any(|x| x.id == removed.id) {
                    s.cache.events.push(removed.clone());
                }
                s.status = format!("删除日程失败，已恢复：{e}");
            } else {
                s.status = "日程已删除".into();
            }
            let c = s.cache.clone();
            save_cache(&c);
        }));
    });
}

/// 删除待办：本地先移除，远端异步删除，失败放回。
fn delete_task_row(mut st: Signal<CalendarState>, id: String) {
    let removed = {
        let mut s = st.write();
        let Some(idx) = s.cache.tasks.iter().position(|t| t.id == id) else { return };
        let t = s.cache.tasks.remove(idx);
        s.editor = None;
        let c = s.cache.clone();
        save_cache(&c);
        t
    };
    if !astrabar::core::calendar::is_remote_task(&removed.id) {
        return;
    }
    spawn(async move {
        let tid = removed.id.clone();
        let res = tokio::task::spawn_blocking(move || {
            astrabar::core::calendar::push_task_deleted(&tid)
        })
        .await;
        let err = match res {
            Ok(Ok(())) => None,
            Ok(Err(e)) => Some(e),
            Err(e) => Some(format!("回写删除失败: {e}")),
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut s = st.write();
            if let Some(e) = err {
                if !s.cache.tasks.iter().any(|t| t.id == removed.id) {
                    s.cache.tasks.push(removed.clone());
                }
                s.status = format!("删除飞书任务失败，已恢复：{e}");
            } else {
                s.status = "飞书任务已删除".into();
            }
            let c = s.cache.clone();
            save_cache(&c);
        }));
    });
}

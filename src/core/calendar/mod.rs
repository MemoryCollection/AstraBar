//! 飞书日历/任务：启动时同步一次到本地缓存，运行中只读缓存。
//!
//! - 提醒判定也在这里：主程序 200ms tick 调 `due_notices`，到点发一次 Notice。
//! - 令牌过期自动用 refresh_token 续期并回写 data/feishu.json。
//! - 只读缓存的一部分（设置页授权/测试在子进程里走 client，不占主程序）。

pub mod client;
pub mod model;
pub mod store;

use chrono::TimeZone;
use model::{CalendarCache, FeishuConfig};

/// 启动时同步一次：拉日程 + 任务，写缓存。返回最新缓存。
/// 失败时保留旧缓存（只在 status 里写原因），不丢历史提醒记录。
pub fn sync_once() -> CalendarCache {
    let mut config = store::load_config();
    let mut cache = store::load_cache();
    if !config.enabled || !config.is_authorized() {
        cache.status = if config.enabled {
            "未授权飞书：请在设置页「日历」完成授权".into()
        } else {
            "日历模块未启用".into()
        };
        return cache;
    }

    // 令牌过期先续期；续期成功写回凭据文件（设置页 2 秒内会看到新状态）。
    if config.token_expiring() && !config.refresh_token.trim().is_empty() {
        match client::refresh_token(&config) {
            Ok(info) => {
                config.user_access_token = info.access_token;
                config.refresh_token = info.refresh_token;
                config.token_expires_at = chrono::Local::now().timestamp() + info.expires_in;
                if let Err(e) = store::save_config(&config) {
                    cache.status = format!("令牌已续期但写盘失败: {e}");
                }
            }
            Err(e) => {
                cache.status = format!("飞书令牌续期失败: {e}（请在设置页重新授权）");
                let _ = store::save_cache(&cache);
                return cache;
            }
        }
    }

    // 日程与任务分别同步：任务接口失败也不能把已经确认删除的日程留在缓存里。
    let mut events_error = None;
    let mut tasks_error = None;

    match client::fetch_events(&config.user_access_token) {
        Ok(mut events) => {
            // 飞书只允许日程组织者删除；非组织者的日程即便日历可写也删不掉，
            // 标记 editable=false，UI 不显示改删入口，避免点了必然 403。
            // organizer_id 为空（接口未返回）时不据此降级，保持可编辑。
            if !config.open_id.trim().is_empty() {
                for e in &mut events {
                    if !e.organizer_id.is_empty() && e.organizer_id != config.open_id {
                        e.editable = false;
                    }
                }
            }
            // 飞书没有日程完成态：每次同步用新快照覆盖缓存时，把本地勾选过的日程恢复回完成态。
            let locally_done: std::collections::HashSet<String> = cache
                .events
                .iter()
                .filter(|e| e.completed)
                .map(|e| e.id.clone())
                .collect();
            for e in &mut events {
                if locally_done.contains(&e.id) {
                    e.completed = true;
                }
            }
            cache.events = events;
        }
        Err(e) => events_error = Some(e),
    }

    match client::fetch_tasks(&config.user_access_token) {
        Ok(tasks) => {
            // 合并：保留旧缓存里本地新增/改过的任务状态（飞书任务勾选回写是异步的）。
            let mut merged = tasks;
            for old in &cache.tasks {
                if !merged.iter().any(|t| t.id == old.id) {
                    merged.push(old.clone());
                }
            }
            cache.tasks = merged;
        }
        Err(e) => tasks_error = Some(e),
    }

    if events_error.is_none() || tasks_error.is_none() {
        cache.synced_at = chrono::Local::now().timestamp();
    }
    cache.status = match (events_error, tasks_error) {
        (None, None) => format!(
            "同步成功 · {} 条日程 / {} 条任务",
            cache.events.len(),
            cache.tasks.len()
        ),
        (Some(e), None) => format!("日程同步失败（保留旧日程，任务已更新）: {e}"),
        (None, Some(e)) => format!("任务同步失败（保留旧任务，日程已更新）: {e}"),
        (Some(e1), Some(e2)) => {
            format!("同步失败（保留旧数据）: 日程 {e1}；任务 {e2}")
        }
    };
    let _ = store::save_cache(&cache);
    cache
}

/// 一条待发的提醒：标题 + 正文行。
pub struct DueNotice {
    pub id: String,
    pub title: String,
    pub body: String,
    /// 事件发生时间戳（用于判断是否已进入提前量窗口）。
    pub start_ts: i64,
}

/// 找出当前需要提醒的日程：当天或「开始前 N 分钟内」的日程。
/// 去重靠缓存里的 notified 键（日程 id + 日期）；由调用方写回缓存。
pub fn due_notices(cache: &CalendarCache, config: &FeishuConfig) -> Vec<DueNotice> {
    if !config.enabled || cache.events.is_empty() {
        return Vec::new();
    }
    let now = chrono::Local::now().timestamp();
    let lead = config.remind_minutes() * 60;
    let today = model::today();
    let mut out = Vec::new();
    for event in &cache.events {
        if event.completed {
            continue;
        }
        let date = model::local_date_of(event.start_ts);
        if date.is_empty() {
            continue;
        }
        // 全天事件：当天任意时刻开机都提醒（核心诉求「到那天提醒」）。
        // 定时事件：开始前 lead 分钟内，或已开始 1 小时内（开机晚场景仍能看到）。
        let in_window = if event.all_day {
            date == today
        } else {
            let due_at = event.start_ts - lead;
            now >= due_at && now <= event.start_ts + 3600
        };
        if !in_window {
            continue;
        }
        let key = format!("{}:{}", event.id, date);
        if cache.was_notified(&key) {
            continue;
        }
        let time_text = if event.all_day {
            "全天".to_string()
        } else {
            chrono::Local
                .timestamp_opt(event.start_ts, 0)
                .single()
                .map(|dt| dt.format("%H:%M").to_string())
                .unwrap_or_default()
        };
        let mut body = format!("{date} {time_text}");
        if !event.location.is_empty() {
            body.push_str(" · ");
            body.push_str(&event.location);
        }
        out.push(DueNotice {
            id: key,
            title: event.title.clone(),
            body,
            start_ts: event.start_ts,
        });
    }
    // 上面时间窗已排除过期日程（定时事件 now<=start+3600，全天事件仅当天），
    // 这里不再按日期过滤，避免误杀「跨天前 10 分钟」的合理提醒。
    out
}

/// 标记提醒已发并写盘。
pub fn mark_notified(cache: &mut CalendarCache, key: String) {
    cache.mark_notified(key);
    let _ = store::save_cache(cache);
}

/// 本地新增任务的 id 前缀；这类任务只在本地，没有飞书 guid，不回写。
pub const LOCAL_TASK_PREFIX: &str = "local-";

/// 是否是可以回写飞书的远端任务（有 guid 的）。
pub fn is_remote_task(id: &str) -> bool {
    !id.is_empty() && !id.starts_with(LOCAL_TASK_PREFIX)
}

/// 取一个可用的用户令牌：过期先续期并回写凭据文件。
fn usable_token() -> Result<String, String> {
    let mut config = store::load_config();
    if !config.is_authorized() {
        return Err("未授权飞书，请在设置页「日历」完成授权".into());
    }
    if config.token_expiring() && !config.refresh_token.trim().is_empty() {
        let info = client::refresh_token(&config)?;
        config.user_access_token = info.access_token;
        config.refresh_token = info.refresh_token;
        config.token_expires_at = chrono::Local::now().timestamp() + info.expires_in;
        store::save_config(&config)?;
    }
    Ok(config.user_access_token)
}

/// 回写完成状态到飞书。失败返回可读原因（调用方回滚本地状态）。
pub fn push_task_completed(task_guid: &str, completed: bool) -> Result<(), String> {
    let token = usable_token()?;
    client::set_task_completed(&token, task_guid, completed)
}

/// 回写删除到飞书。失败返回可读原因（调用方恢复本地条目）。
pub fn push_task_deleted(task_guid: &str) -> Result<(), String> {
    let token = usable_token()?;
    client::delete_task(&token, task_guid)
}

/// 一次写操作需要的身份信息：用户令牌 + 我的 open_id + 主日历 ID。
struct Session {
    token: String,
    open_id: String,
    primary_calendar_id: String,
}

/// 取写操作身份；open_id / 主日历 ID 缺失时顺手拉一次并落盘（只拉一次，之后走缓存）。
fn session() -> Result<Session, String> {
    let token = usable_token()?;
    let mut config = store::load_config();
    if config.user_access_token != token {
        config.user_access_token = token.clone();
    }
    let mut dirty = false;
    if config.open_id.trim().is_empty() {
        if let Ok(id) = client::fetch_user_open_id(&token) {
            config.open_id = id;
            dirty = true;
        }
    }
    if config.primary_calendar_id.trim().is_empty() {
        if let Ok(id) = client::fetch_primary_calendar_id(&token) {
            config.primary_calendar_id = id;
            dirty = true;
        }
    }
    if dirty {
        let _ = store::save_config(&config);
    }
    Ok(Session {
        token,
        open_id: config.open_id,
        primary_calendar_id: config.primary_calendar_id,
    })
}

/// 新建日程。calendar_id 为空时落在主日历。
pub fn create_event(input: client::EventInput, calendar_id: &str) -> Result<model::CalEvent, String> {
    let s = session()?;
    let cid = if calendar_id.trim().is_empty() {
        if s.primary_calendar_id.trim().is_empty() {
            return Err("拿不到主日历 ID，无法新建日程".into());
        }
        s.primary_calendar_id
    } else {
        calendar_id.to_string()
    };
    client::create_event(&s.token, &cid, &input)
}

/// 更新日程。
pub fn update_event(
    calendar_id: &str,
    event_id: &str,
    input: client::EventInput,
) -> Result<(), String> {
    let s = session()?;
    let cid = if calendar_id.trim().is_empty() {
        s.primary_calendar_id.clone()
    } else {
        calendar_id.to_string()
    };
    if cid.trim().is_empty() {
        return Err("缺少日历 ID，无法更新日程".into());
    }
    client::update_event(&s.token, &cid, event_id, &input)
}

/// 删除日程。
pub fn delete_event(calendar_id: &str, event_id: &str) -> Result<(), String> {
    let s = session()?;
    let cid = if calendar_id.trim().is_empty() {
        s.primary_calendar_id.clone()
    } else {
        calendar_id.to_string()
    };
    if cid.trim().is_empty() {
        return Err("缺少日历 ID，无法删除日程".into());
    }
    client::delete_event(&s.token, &cid, event_id)
}

/// 新建任务（把自己设为负责人，才会出现在「我负责的」）。
pub fn create_task(
    title: &str,
    description: &str,
    due_ts: i64,
) -> Result<model::CalTask, String> {
    let s = session()?;
    client::create_task(&s.token, &s.open_id, title, description, due_ts)
}

/// 更新任务标题/内容/截止时间。
pub fn update_task(id: &str, title: &str, description: &str, due_ts: i64) -> Result<(), String> {
    let s = session()?;
    client::update_task(&s.token, id, title, description, due_ts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{CalEvent, FeishuConfig};

    fn enabled_config() -> FeishuConfig {
        FeishuConfig { enabled: true, remind_minutes: 10, ..Default::default() }
    }

    #[test]
    fn full_day_event_notifies_only_on_its_day_and_once() {
        let date = model::today();
        let config = enabled_config();
        let mut cache = CalendarCache::default();
        cache.events.push(CalEvent {
            id: "evt-1".into(),
            title: "评审会".into(),
            start_ts: model::day_start_of(&date),
            end_ts: model::day_start_of(&date) + 86399,
            all_day: true,
            ..Default::default()
        });
        let due = due_notices(&cache, &config);
        assert_eq!(due.len(), 1, "当天全天日程应提醒一次");
        let key = due[0].id.clone();
        cache.mark_notified(key);
        assert!(due_notices(&cache, &config).is_empty(), "提醒过不再重复弹");
    }

    #[test]
    fn long_past_event_does_not_notify() {
        let config = enabled_config();
        let mut cache = CalendarCache::default();
        let old = chrono::Local::now().timestamp() - 10 * 86400;
        cache.events.push(CalEvent {
            id: "old".into(),
            start_ts: old,
            end_ts: old + 3600,
            ..Default::default()
        });
        assert!(due_notices(&cache, &config).is_empty(), "过期日程不应提醒");
    }

    #[test]
    fn completed_event_is_not_counted_or_notified() {
        let date = model::today();
        let config = enabled_config();
        let mut cache = CalendarCache::default();
        cache.events.push(CalEvent {
            id: "done-event".into(),
            title: "评审".into(),
            start_ts: model::day_start_of(&date),
            end_ts: model::day_start_of(&date) + 86399,
            all_day: true,
            completed: true,
            ..Default::default()
        });
        assert_eq!(cache.incomplete_count(), 0);
        assert!(due_notices(&cache, &config).is_empty());
    }

    #[test]
    fn date_helpers_roundtrip() {
        let date = model::today();
        assert_eq!(model::local_date_of(model::day_start_of(&date)), date);
    }

    #[test]
    fn event_lands_on_correct_day() {
        let date = model::today();
        let cache = CalendarCache {
            events: vec![CalEvent {
                id: "e".into(),
                start_ts: model::day_start_of(&date) + 12 * 3600,
                end_ts: model::day_start_of(&date) + 13 * 3600,
                all_day: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(cache.events_on(&date).len(), 1);
        assert!(cache.events_on("2000-01-01").is_empty());
    }

    #[test]
    fn redirect_uri_is_always_fixed() {
        // 回调地址固定，忽略配置里可能残留的历史自定义值。
        let config = FeishuConfig {
            redirect_uri: "http://example.com/arbitrary".into(),
            ..Default::default()
        };
        assert_eq!(config.redirect_uri(), model::FEISHU_REDIRECT_URI);
    }

    #[test]
    fn old_cache_without_new_fields_still_loads() {
        // 老版本的 calendar.json 没有 description / calendar_id，读盘不能失败。
        let json = r#"{
            "synced_at": 1, "status": "",
            "events": [{"id":"e","title":"t","start_ts":0,"end_ts":0,"all_day":false,"location":"","calendar_name":""}],
            "tasks": [{"id":"t","title":"x","due_ts":0,"completed":false,"complete_ts":0}],
            "notified": []
        }"#;
        let cache: CalendarCache = serde_json::from_str(json).expect("老缓存应能反序列化");
        assert_eq!(cache.events.len(), 1);
        assert_eq!(cache.tasks.len(), 1);
        assert_eq!(cache.events[0].description, "");
        assert_eq!(cache.events[0].calendar_id, "");
        assert!(!cache.events[0].completed, "老缓存没有完成态时按未完成处理");
        assert_eq!(cache.tasks[0].description, "");
    }
}

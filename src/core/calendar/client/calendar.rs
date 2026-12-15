//! 日程相关接口：拉取、新建、更新、删除、主日历 ID。

use super::super::model::{day_start_of, local_date_of, CalEvent};
use super::{delete, get, normalize_secs, patch, post, str_field};

/// 拉取日程列表：先取日历列表，再对每个日历取时间窗内的日程。
/// 时间窗 = 今天往前 30 天、往后 180 天（覆盖月历翻页、到期提醒与远期新建的日程）。
pub fn fetch_events(token: &str) -> Result<Vec<CalEvent>, String> {
    let now = chrono::Local::now();
    let start = (now - chrono::Duration::days(30)).timestamp();
    let end = (now + chrono::Duration::days(180)).timestamp();

    let calendars = get("/calendar/v4/calendars", token, &[("page_size", "100".into())])?;
    // (calendar_id, summary, editable)：editable 决定该日历里的日程能否改删。
    let mut ids: Vec<(String, String, bool)> = Vec::new();
    if let Some(list) = calendars
        .get("data")
        .and_then(|d| d.get("calendar_list"))
        .and_then(|v| v.as_array())
    {
        for c in list {
            let id = str_field(c, "calendar_id");
            if id.is_empty() {
                continue;
            }
            ids.push((id, str_field(c, "summary"), calendar_editable(c)));
        }
    }
    // 主日历兜底：某些租户的列表接口不返回 primary，但 /primary 可读。
    if ids.is_empty() {
        if let Ok(primary) = get("/calendar/v4/calendars/primary", token, &[]) {
            if let Some(data) = primary.get("data") {
                let id = str_field(data, "calendar_id");
                if !id.is_empty() {
                    let c = data.get("calendar").unwrap_or(data);
                    ids.push((id, str_field(c, "summary"), true));
                }
            }
        }
    }

    let mut out: Vec<CalEvent> = Vec::new();
    for (id, name, editable) in ids {
        let mut page_token = String::new();
        loop {
            let mut params = vec![
                ("start_time", start.to_string()),
                ("end_time", end.to_string()),
                ("page_size", "100".into()),
            ];
            if !page_token.is_empty() {
                params.push(("page_token", page_token.clone()));
            }
            let value = get(&format!("/calendar/v4/calendars/{id}/events"), token, &params)?;
            let Some(data) = value.get("data") else { break };
            if let Some(items) = data.get("items").and_then(|v| v.as_array()) {
                for item in items {
                    if str_field(item, "event_id").is_empty() {
                        continue;
                    }
                    // 飞书的「获取日程列表」会把已删除日程一并返回（summary=null、
                    // status=cancelled）。这类条目不能进入本地缓存，否则月历和列表
                    // 都会显示已经不存在的日程，点删除还会收到 193003。
                    if !event_is_active(item) {
                        continue;
                    }
                    let mut event = parse_event(item, &id);
                    event.calendar_name = name.clone();
                    event.editable = editable;
                    out.push(event);
                }
            }
            let next = str_field(data, "page_token");
            let has_more = data.get("has_more").and_then(|v| v.as_bool()).unwrap_or(false);
            if !has_more || next.is_empty() || next == page_token {
                break;
            }
            page_token = next;
        }
    }
    Ok(out)
}

/// 新建 / 更新日程的入参（秒级时间戳；全天事件看 all_day）。
#[derive(Clone, Debug)]
pub struct EventInput {
    pub title: String,
    pub description: String,
    pub start_ts: i64,
    pub end_ts: i64,
    pub all_day: bool,
}

impl EventInput {
    fn to_body(&self) -> serde_json::Value {
        let mut body = serde_json::json!({
            "summary": self.title,
            "description": self.description,
            "need_notification": false,
        });
        if self.all_day {
            // 全天日程用 date 字段（与 timestamp 互斥）。
            let start_date = local_date_of(self.start_ts);
            let end_date = local_date_of(self.end_ts.max(self.start_ts));
            body["start_time"] = serde_json::json!({ "date": start_date });
            body["end_time"] = serde_json::json!({ "date": end_date });
        } else {
            body["start_time"] = serde_json::json!({ "timestamp": self.start_ts.to_string() });
            body["end_time"] = serde_json::json!({ "timestamp": self.end_ts.to_string() });
        }
        body
    }
}

/// 新建日程：POST /calendar/v4/calendars/:calendar_id/events。
pub fn create_event(
    token: &str,
    calendar_id: &str,
    input: &EventInput,
) -> Result<CalEvent, String> {
    let body = input.to_body();
    let value = post(
        &format!("/calendar/v4/calendars/{calendar_id}/events"),
        Some(token),
        &body,
    )?;
    let event = value
        .get("data")
        .and_then(|d| d.get("event"))
        .ok_or_else(|| "创建日程响应缺少 event".to_string())?;
    Ok(parse_event(event, calendar_id))
}

/// 更新日程：PATCH /calendar/v4/calendars/:calendar_id/events/:event_id。
pub fn update_event(
    token: &str,
    calendar_id: &str,
    event_id: &str,
    input: &EventInput,
) -> Result<(), String> {
    let body = input.to_body();
    patch(
        &format!("/calendar/v4/calendars/{calendar_id}/events/{event_id}"),
        token,
        &body,
    )?;
    Ok(())
}

/// 删除日程：DELETE /calendar/v4/calendars/:calendar_id/events/:event_id（需是组织者）。
/// 服务端已经删除（193003）视为删除成功，避免 UI 把不存在的日程再放回列表。
pub fn delete_event(token: &str, calendar_id: &str, event_id: &str) -> Result<(), String> {
    let result = delete(
        &format!("/calendar/v4/calendars/{calendar_id}/events/{event_id}"),
        token,
    );
    match result {
        Ok(_) => Ok(()),
        Err(e) if super::is_event_deleted_error(&e) => Ok(()),
        Err(e) => Err(e),
    }
}

/// 主日历 ID（新建日程落在这里）。
pub fn fetch_primary_calendar_id(token: &str) -> Result<String, String> {
    let value = get("/calendar/v4/calendars/primary", token, &[])?;
    let data = value
        .get("data")
        .ok_or_else(|| "主日历响应缺少 data".to_string())?;
    // 不同返回结构兜底：data.calendar / data.calendars[0].calendar / data 本身。
    let mut id = str_field(data, "calendar_id");
    if id.is_empty() {
        if let Some(c) = data.get("calendar") {
            id = str_field(c, "calendar_id");
        }
    }
    if id.is_empty() {
        if let Some(first) = data
            .get("calendars")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
        {
            id = str_field(first, "calendar_id");
            if id.is_empty() {
                if let Some(c) = first.get("calendar") {
                    id = str_field(c, "calendar_id");
                }
            }
        }
    }
    if id.is_empty() {
        return Err("主日历响应里没有 calendar_id".into());
    }
    Ok(id)
}

/// 飞书日程状态过滤：只保留有效日程。
/// 官方 status 取 confirmed / tentative / cancelled；同时兼容 canceled/deleted 的写法。
fn event_is_active(item: &serde_json::Value) -> bool {
    let status = str_field(item, "status").to_ascii_lowercase();
    !matches!(status.as_str(), "cancelled" | "canceled" | "deleted")
}

fn parse_event(item: &serde_json::Value, calendar_id: &str) -> CalEvent {
    let start_time = item.get("start_time").unwrap_or(&serde_json::Value::Null);
    let end_time = item.get("end_time").unwrap_or(&serde_json::Value::Null);
    let date_only = str_field(start_time, "date");
    let start_ts = normalize_secs(str_field(start_time, "timestamp").parse::<i64>().unwrap_or(0));
    let end_ts = normalize_secs(str_field(end_time, "timestamp").parse::<i64>().unwrap_or(0));
    let all_day = !date_only.is_empty();
    CalEvent {
        id: str_field(item, "event_id"),
        title: {
            let s = str_field(item, "summary");
            if s.is_empty() { "（无标题日程）".into() } else { s }
        },
        description: str_field(item, "description"),
        start_ts: if all_day { day_start_of(&date_only) } else { start_ts },
        end_ts: if all_day {
            day_start_of(&date_only) + 86399
        } else if end_ts > 0 {
            end_ts
        } else {
            start_ts + 3600
        },
        all_day,
        location: str_field(item, "location"),
        calendar_name: String::new(),
        // 关键：删除/更新接口的 calendar_id 是「日程所在日历」，
        // 即通过 /calendars/{id}/events 拉到它的那个日历，绝不是组织者的日历。
        // 之前用 organizer_calendar_id 覆盖，导致订阅/共享日历里的日程删不掉（403 193002）。
        calendar_id: calendar_id.to_string(),
        editable: true, // 真值由 fetch_events 按日历权限覆盖。
        organizer_id: str_field(item.get("organizer").unwrap_or(&serde_json::Value::Null), "open_id"),
        completed: false, // 飞书日程没有「完成态」，由本地勾选维护。
    }
}

/// 判断当前身份能否编辑/删除某日历里的日程。
/// 飞书要求：日历类型 primary/shared，且身份对该日历有 owner/writer 权限。
/// 订阅日历（节假日/生日等第三方）与只读共享日历返回 false。
fn calendar_editable(c: &serde_json::Value) -> bool {
    let ty = str_field(c, "type");
    let role = str_field(c, "access_role");
    // primary 日历自己一定是 owner。
    if ty == "primary" {
        return true;
    }
    // subscribed 是订阅的第三方日历，永远只读。
    if ty == "subscribed" {
        return false;
    }
    // 其余（shared/group）看访问权限；字段缺失时保守判为不可写，
    // 避免点了必然 403；用户确实需要编辑会明确反馈。
    role == "owner" || role == "writer"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_day_event_parses_date_and_description() {
        let item = serde_json::json!({
            "event_id": "e1",
            "summary": "评审",
            "description": "带内容",
            "start_time": { "date": "2026-12-13" },
            "end_time": { "date": "2026-12-13" }
        });
        let e = parse_event(&item, "cal1");
        assert!(e.all_day);
        assert_eq!(e.description, "带内容");
        assert_eq!(e.calendar_id, "cal1");
        assert_eq!(e.start_ts, day_start_of("2026-12-13"));
    }

    #[test]
    fn timed_event_keeps_seconds() {
        let item = serde_json::json!({
            "event_id": "e2",
            "summary": "周会",
            "start_time": { "timestamp": "1765584000" },
            "end_time": { "timestamp": "1765587600" }
        });
        let e = parse_event(&item, "cal1");
        assert!(!e.all_day);
        assert_eq!(e.start_ts, 1765584000);
        assert_eq!(e.end_ts, 1765587600);
    }

    #[test]
    fn event_body_uses_date_for_all_day() {
        let input = EventInput {
            title: "全天".into(),
            description: "内容".into(),
            start_ts: day_start_of("2026-12-13"),
            end_ts: day_start_of("2026-12-13") + 86399,
            all_day: true,
        };
        let body = input.to_body();
        assert_eq!(body["start_time"]["date"], "2026-12-13");
        assert_eq!(body["end_time"]["date"], "2026-12-13");
        assert!(body["start_time"].get("timestamp").is_none());
    }

    #[test]
    fn calendar_id_uses_host_calendar_not_organizer() {
        // 即便接口返回 organizer_calendar_id，删除/更新也要用日程所在日历。
        let item = serde_json::json!({
            "event_id": "e3", "summary": "订阅日程",
            "organizer_calendar_id": "other_org@calendar.feishu.cn",
            "start_time": { "timestamp": "1765584000" },
            "end_time": { "timestamp": "1765587600" }
        });
        let e = parse_event(&item, "my_host@calendar.feishu.cn");
        assert_eq!(e.calendar_id, "my_host@calendar.feishu.cn");
    }

    #[test]
    fn subscribed_calendar_is_read_only() {
        assert!(!calendar_editable(&serde_json::json!({
            "calendar_id": "holiday@calendar.feishu.cn", "type": "subscribed"
        })));
        assert!(calendar_editable(&serde_json::json!({
            "calendar_id": "primary", "type": "primary"
        })));
        assert!(calendar_editable(&serde_json::json!({
            "calendar_id": "shared1", "type": "shared", "access_role": "writer"
        })));
        assert!(!calendar_editable(&serde_json::json!({
            "calendar_id": "shared2", "type": "shared", "access_role": "reader"
        })));
    }

    #[test]
    fn organizer_id_is_parsed() {
        let item = serde_json::json!({
            "event_id": "e4", "summary": "会议",
            "organizer": { "open_id": "ou_abc123" },
            "start_time": { "timestamp": "1765584000" },
            "end_time": { "timestamp": "1765587600" }
        });
        let e = parse_event(&item, "cal1");
        assert_eq!(e.organizer_id, "ou_abc123");
    }

    #[test]
    fn cancelled_event_is_filtered_out() {
        assert!(!event_is_active(&serde_json::json!({
            "event_id": "gone", "status": "cancelled", "summary": null
        })));
        assert!(!event_is_active(&serde_json::json!({
            "event_id": "gone", "status": "deleted"
        })));
        assert!(event_is_active(&serde_json::json!({
            "event_id": "ok", "status": "confirmed"
        })));
        assert!(event_is_active(&serde_json::json!({
            "event_id": "ok", "status": "tentative"
        })));
        // 老接口/异常响应没给 status 时，保持原行为，避免误杀正常日程。
        assert!(event_is_active(&serde_json::json!({ "event_id": "legacy" })));
    }

    #[test]
    fn deleted_event_delete_error_is_recognized() {
        assert!(super::super::is_event_deleted_error(
            "HTTP 403 · 飞书 193003: event is deleted（日程已经被删除）"
        ));
        assert!(super::super::is_event_deleted_error(
            "飞书错误 193003: event is deleted"
        ));
        assert!(!super::super::is_event_deleted_error(
            "HTTP 403 · 飞书 193002: no permission to operate event"
        ));
    }
}

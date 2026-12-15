//! 任务相关接口：拉取、完成/取消完成、删除、新建、更新、我的 open_id。

use super::super::model::CalTask;
use super::{delete, get, normalize_secs, patch, post, str_field};

/// 拉取「我负责的」任务列表（v2 只支持 user_access_token）。
pub fn fetch_tasks(token: &str) -> Result<Vec<CalTask>, String> {
    let mut out = Vec::new();
    let mut page_token = String::new();
    loop {
        let mut params = vec![("type", "my_tasks".into()), ("page_size", "100".into())];
        if !page_token.is_empty() {
            params.push(("page_token", page_token.clone()));
        }
        let value = get("/task/v2/tasks", token, &params)?;
        let Some(data) = value.get("data") else { break };
        if let Some(items) = data.get("items").and_then(|v| v.as_array()) {
            for item in items {
                if str_field(item, "guid").is_empty() {
                    continue;
                }
                out.push(parse_task(item));
            }
        }
        let next = str_field(data, "page_token");
        let has_more = data.get("has_more").and_then(|v| v.as_bool()).unwrap_or(false);
        if !has_more || next.is_empty() || next == page_token {
            break;
        }
        page_token = next;
    }
    Ok(out)
}

/// 完成 / 取消完成一个任务：PATCH /task/v2/tasks/:guid，只改 completed_at。
/// 完成写当前毫秒时间戳，取消写 "0"。
pub fn set_task_completed(token: &str, task_guid: &str, completed: bool) -> Result<(), String> {
    let completed_at = if completed {
        chrono::Local::now().timestamp_millis().to_string()
    } else {
        "0".to_string()
    };
    let body = serde_json::json!({
        "update_fields": ["completed_at"],
        "task": { "completed_at": completed_at },
    });
    patch(&format!("/task/v2/tasks/{task_guid}"), token, &body)?;
    Ok(())
}

/// 删除一个任务：DELETE /task/v2/tasks/:guid。
pub fn delete_task(token: &str, task_guid: &str) -> Result<(), String> {
    delete(&format!("/task/v2/tasks/{task_guid}"), token)?;
    Ok(())
}

/// 新建任务：POST /task/v2/tasks。
/// 必须把「我」放进 members 作为 assignee，否则不会出现在「我负责的」列表里。
pub fn create_task(
    token: &str,
    open_id: &str,
    title: &str,
    description: &str,
    due_ts: i64,
) -> Result<CalTask, String> {
    let mut body = serde_json::json!({
        "summary": title,
        "description": description,
    });
    if due_ts > 0 {
        body["due"] = serde_json::json!({
            "timestamp": (due_ts.saturating_mul(1000)).to_string(),
            "is_all_day": false,
        });
    }
    if !open_id.trim().is_empty() {
        body["members"] = serde_json::json!([
            { "type": "user", "id": open_id, "role": "assignee" }
        ]);
    }
    let value = post("/task/v2/tasks", Some(token), &body)?;
    let task = value
        .get("data")
        .and_then(|d| d.get("task"))
        .ok_or_else(|| "创建任务响应缺少 task".to_string())?;
    Ok(parse_task(task))
}

/// 更新任务：PATCH /task/v2/tasks/:guid，只改标题/内容/截止时间。
pub fn update_task(
    token: &str,
    id: &str,
    title: &str,
    description: &str,
    due_ts: i64,
) -> Result<(), String> {
    let mut task = serde_json::json!({ "summary": title, "description": description });
    let mut fields = vec!["summary", "description"];
    if due_ts > 0 {
        task["due"] = serde_json::json!({
            "timestamp": (due_ts.saturating_mul(1000)).to_string(),
            "is_all_day": false,
        });
        fields.push("due");
    }
    let body = serde_json::json!({ "task": task, "update_fields": fields });
    patch(&format!("/task/v2/tasks/{id}"), token, &body)?;
    Ok(())
}

/// 授权用户的 open_id（创建任务时把自己设为负责人）。
pub fn fetch_user_open_id(token: &str) -> Result<String, String> {
    let value = get("/authen/v1/user_info", token, &[])?;
    let data = value
        .get("data")
        .ok_or_else(|| "用户信息响应缺少 data".to_string())?;
    let id = str_field(data, "open_id");
    if id.is_empty() {
        return Err("用户信息里没有 open_id（检查应用权限）".into());
    }
    Ok(id)
}

fn parse_task(item: &serde_json::Value) -> CalTask {
    let due = item.get("due").unwrap_or(&serde_json::Value::Null);
    let due_ts = normalize_secs(str_field(due, "timestamp").parse::<i64>().unwrap_or(0));
    let complete_ts = normalize_secs(str_field(item, "completed_at").parse::<i64>().unwrap_or(0));
    CalTask {
        id: str_field(item, "guid"),
        title: {
            let s = str_field(item, "summary");
            if s.is_empty() { "（无标题任务）".into() } else { s }
        },
        description: str_field(item, "description"),
        due_ts,
        completed: complete_ts > 0,
        complete_ts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_ms_timestamps_are_normalized() {
        // 飞书 v2 的 due/completed_at 是毫秒字符串，本地统一折成秒。
        let item = serde_json::json!({
            "guid": "g1",
            "summary": "写周报",
            "description": "含本周进展",
            "due": { "timestamp": "1765584000000", "is_all_day": false },
            "completed_at": "0"
        });
        let t = parse_task(&item);
        assert_eq!(t.due_ts, 1765584000);
        assert_eq!(t.description, "含本周进展");
        assert!(!t.completed);
    }

    #[test]
    fn completed_task_is_recognized() {
        let item = serde_json::json!({
            "guid": "g2",
            "summary": "已办",
            "completed_at": "1765584000000"
        });
        let t = parse_task(&item);
        assert!(t.completed);
        assert_eq!(t.complete_ts, 1765584000);
    }
}

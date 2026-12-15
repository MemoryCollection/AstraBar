//! 飞书日历/任务的数据模型与本地缓存。UI 无关。
//!
//! 日程与任务统一摊平成「某一天」的条目，供月历打点和待办列表展示。
//! 缓存落 data/calendar.json；启动时同步一次，运行中只读缓存，不做实时更新。

use serde::{Deserialize, Serialize};

/// 飞书 OAuth 回调地址固定为本地回环端口；飞书后台把此地址加入重定向白名单即可。
pub const FEISHU_REDIRECT_URI: &str = "http://127.0.0.1:27393/callback";

/// 飞书凭据：App ID/Secret 由用户在设置页填；用户令牌走 OAuth 授权后落盘。
/// 密钥只存在 data/ 下，不进代码库，也不写日志。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FeishuConfig {
    pub app_id: String,
    pub app_secret: String,
    /// OAuth 回调地址，默认本地回环端口。
    pub redirect_uri: String,
    /// 用户令牌（代表「我」读取日程/任务，应用令牌读不到个人数据）。
    pub user_access_token: String,
    pub refresh_token: String,
    /// user_access_token 的过期时间戳（秒）；0 表示未授权。
    pub token_expires_at: i64,
    /// 日程提醒提前量（分钟），默认 10。
    pub remind_minutes: i64,
    /// 是否启用日历模块。
    pub enabled: bool,
    /// 授权用户的 open_id：创建任务时要把「我」设为负责人，任务才会进「我负责的」。
    pub open_id: String,
    /// 主日历 ID：新建日程落在这里。
    pub primary_calendar_id: String,
}

impl FeishuConfig {
    /// 回调地址固定，忽略配置里的历史值（老版本曾允许自定义）。
    pub fn redirect_uri(&self) -> String {
        FEISHU_REDIRECT_URI.to_string()
    }

    pub fn remind_minutes(&self) -> i64 {
        if self.remind_minutes <= 0 { 10 } else { self.remind_minutes }
    }

    pub fn is_authorized(&self) -> bool {
        !self.user_access_token.trim().is_empty()
    }

    /// 令牌是否在 60 秒内过期（提前刷新，避免边界失效）。
    pub fn token_expiring(&self) -> bool {
        let now = chrono::Local::now().timestamp();
        self.token_expires_at == 0 || self.token_expires_at <= now + 60
    }
}

/// 一个日历日程（拉回来后按本地时区摊平）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalEvent {
    pub id: String,
    pub title: String,
    /// 日程内容（description），可为空。
    pub description: String,
    /// 开始时间戳（秒）；全天事件也有一个本地 00:00 的时间戳。
    pub start_ts: i64,
    pub end_ts: i64,
    pub all_day: bool,
    pub location: String,
    pub calendar_name: String,
    /// 日程实际所在日历 ID：更新/删除该日程时必须带上（不是组织者的日历）。
    pub calendar_id: String,
    /// 当前身份对该日程是否有编辑/删除权限。
    /// 订阅日历、他人共享的只读日程为 false，UI 不提供改删入口。
    /// 老缓存无此字段时 serde(default) 取 Default::default() = true，保持兼容。
    pub editable: bool,
    /// 日程组织者的 open_id：飞书只允许组织者删除日程。
    pub organizer_id: String,
    /// 本地完成标记：飞书日程没有“完成”状态，勾选后只存本地缓存，不回写服务端。
    /// 老缓存无此字段时 serde(default) 取 false。
    pub completed: bool,
}
impl Default for CalEvent {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            description: String::new(),
            start_ts: 0,
            end_ts: 0,
            all_day: false,
            location: String::new(),
            calendar_name: String::new(),
            calendar_id: String::new(),
            editable: true,
            organizer_id: String::new(),
            completed: false,
        }
    }
}

/// 一条飞书任务。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalTask {
    pub id: String,
    pub title: String,
    /// 任务内容（description），可为空。
    pub description: String,
    /// 截止时间时间戳（秒）；0 表示无截止日期。
    pub due_ts: i64,
    pub completed: bool,
    /// 完成时间时间戳（秒）。
    pub complete_ts: i64,
}
impl Default for CalTask {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            description: String::new(),
            due_ts: 0,
            completed: false,
            complete_ts: 0,
        }
    }
}

/// 本地缓存：一次同步的完整快照。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarCache {
    /// 最近一次成功同步的本地时间戳（秒）。
    pub synced_at: i64,
    /// 同步结果说明（成功/失败原因），设置页展示。
    pub status: String,
    pub events: Vec<CalEvent>,
    pub tasks: Vec<CalTask>,
    /// 已提醒过的「日程 id + 本地日期」键，避免重复弹横幅。
    pub notified: Vec<String>,
}

impl CalendarCache {
    /// 某本地日期（yyyy-mm-dd）的日程，按开始时间升序。
    pub fn events_on(&self, date: &str) -> Vec<&CalEvent> {
        let mut out: Vec<&CalEvent> = self
            .events
            .iter()
            .filter(|e| {
                if e.all_day {
                    local_date_of(e.start_ts) == date
                } else {
                    local_date_of(e.start_ts) == date
                        || (e.start_ts < day_start_of(date) && e.end_ts > day_start_of(date))
                }
            })
            .collect();
        out.sort_by_key(|e| (e.all_day, e.start_ts));
        out
    }

    /// 某本地日期的任务（按截止时间归属）。
    pub fn tasks_on(&self, date: &str) -> Vec<&CalTask> {
        self.tasks
            .iter()
            .filter(|t| t.due_ts > 0 && local_date_of(t.due_ts) == date)
            .collect()
    }

    /// 未完成条目数：飞书任务 + 本地标记为未完成的日程。
    pub fn incomplete_count(&self) -> usize {
        self.tasks.iter().filter(|t| !t.completed).count()
            + self.events.iter().filter(|e| !e.completed).count()
    }

    /// 是否已经提醒过某个键。
    pub fn was_notified(&self, key: &str) -> bool {
        self.notified.iter().any(|k| k == key)
    }

    /// 记一条提醒；只保留最近 500 条，防止无限增长。
    pub fn mark_notified(&mut self, key: String) {
        if self.notified.len() >= 500 {
            self.notified.remove(0);
        }
        self.notified.push(key);
    }
}

/// 时间戳（秒）→ 本地日期 yyyy-mm-dd。
pub fn local_date_of(ts: i64) -> String {
    use chrono::{Local, TimeZone};
    match Local.timestamp_opt(ts, 0).single() {
        Some(dt) => dt.format("%Y-%m-%d").to_string(),
        None => String::new(),
    }
}

/// 本地日期 yyyy-mm-dd → 当天 00:00 的时间戳（秒）。
pub fn day_start_of(date: &str) -> i64 {
    use chrono::{Local, NaiveDate, TimeZone};
    match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(d) => Local
            .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
            .single()
            .map(|dt| dt.timestamp())
            .unwrap_or(0),
        Err(_) => 0,
    }
}

/// 本地今天的 yyyy-mm-dd。
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

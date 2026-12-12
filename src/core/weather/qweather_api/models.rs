use super::*;

/// 逐小时预报（悬浮天气卡片用）。
#[derive(Clone, Debug, Default)]
pub struct Hourly {
    pub time: String,
    pub temp: String,
    pub text: String,
    /// 降水概率（%）。
    pub pop: String,
    pub precip: String,
}

impl Hourly {
    /// 卡片上显示的「17:00」：和风返回 `2026-12-05T17:00+08:00`。
    pub fn hour(&self) -> &str {
        self.time.get(11..16).unwrap_or(&self.time)
    }

    /// 曲线用的整数温度；接口缺失或非数字时返回 None，绘制时跳过该点。
    pub fn temp_value(&self) -> Option<f32> {
        self.temp.parse::<f32>().ok()
    }

    /// 降水概率（0~100）；缺失按 0 处理，用于曲线下方的概率柱。
    pub fn pop_value(&self) -> f32 {
        self.pop.parse::<f32>().unwrap_or(0.0).clamp(0.0, 100.0)
    }
}

/// 单独取逐时预报（24 条）。UI 只要温度曲线时不必调用 fetch_all 触发七类请求。
pub fn fetch_hourly(config: &QWeatherConfig) -> Result<Vec<Hourly>, String> {
    let token = make_jwt(config)?;
    let value = get_json(
        config,
        &token,
        "/v7/weather/24h",
        &[("location", config.location.clone())],
    )?;
    Ok(parse_hourly(&value))
}

/// 单独取当前生效的天气预警。UI 只弹预警横幅时不必调用 fetch_all 触发七类请求。
pub fn fetch_warnings(config: &QWeatherConfig) -> Result<Vec<Warning>, String> {
    let token = make_jwt(config)?;
    let value = get_json(
        config,
        &token,
        "/v7/warning/now",
        &[("location", config.location.clone())],
    )?;
    Ok(parse_warnings(&value))
}

/// 预警响应的纯解析，便于无网络单测；与 fetch_all 共用同一套字段映射。
pub fn parse_warnings(value: &Value) -> Vec<Warning> {
    let Some(items) = value.get("warning").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out: Vec<Warning> = items
        .iter()
        .map(|w| Warning {
            title: str_field(w, "title"),
            text: str_field(w, "text"),
            level: str_field(w, "level"),
            severity: str_field(w, "severity"),
            type_name: str_field(w, "typeName"),
            pub_time: str_field(w, "pubTime"),
            start_time: str_field(w, "startTime"),
            end_time: str_field(w, "endTime"),
        })
        .filter(|w| !w.title.is_empty())
        .collect();
    out.sort_by(|a, b| b.severity_rank().cmp(&a.severity_rank()));
    out
}

/// 逐时响应的纯解析，便于无网络单测；与 fetch_all 共用同一套字段映射。
pub fn parse_hourly(value: &Value) -> Vec<Hourly> {
    let Some(items) = value.get("hourly").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .map(|h| Hourly {
            time: str_field(h, "fxTime"),
            temp: str_field(h, "temp"),
            text: str_field(h, "text"),
            pop: str_field(h, "pop"),
            precip: str_field(h, "precip"),
        })
        .filter(|h| !h.time.is_empty())
        .collect()
}

/// 未来两小时分钟级降水。
#[derive(Clone, Debug, Default)]
pub struct Minutely {
    pub summary: String,
    /// (时刻, 降水强度 mm)，只保留有降水的片段用于卡片摘要。
    pub wet: Vec<(String, String)>,
}

/// 实时空气质量。
#[derive(Clone, Debug, Default)]
pub struct AirNow {
    pub aqi: String,
    pub category: String,
    pub primary: String,
    pub pm2p5: String,
}

/// 时光机（最近某一天的历史再分析天气）。
#[derive(Clone, Debug, Default)]
pub struct TimeMachine {
    pub date: String,
    pub temp_max: String,
    pub temp_min: String,
    pub humidity: String,
}

/// 一条天气预警。
#[derive(Clone, Debug, Default)]
pub struct Warning {
    pub title: String,
    pub text: String,
    pub level: String,
    pub severity: String,
    pub type_name: String,
    pub pub_time: String,
    pub start_time: String,
    pub end_time: String,
}

impl Warning {
    /// 和风时间带时区，面板只需日期与时分；旧数据没有时间时不显示占位符。
    pub fn time_range(&self) -> String {
        let short = |s: &str| {
            if s.len() >= 16 { s[..16].replace('T', " ") } else { s.to_string() }
        };
        match (self.start_time.is_empty(), self.end_time.is_empty()) {
            (false, false) => format!("{} 至 {}", short(&self.start_time), short(&self.end_time)),
            (false, true) => format!("{} 起", short(&self.start_time)),
            (true, false) => format!("截至 {}", short(&self.end_time)),
            (true, true) => String::new(),
        }
    }

    /// 预警按严重程度排序；同时发布的同级预警保持接口顺序。
    pub fn severity_rank(&self) -> u8 {
        self.severity.parse::<u8>().unwrap_or_else(|_| match self.level.as_str() {
            "红色" | "特别严重" => 4,
            "橙色" | "严重" => 3,
            "黄色" | "较重" => 2,
            "蓝色" | "一般" => 1,
            _ => 0,
        })
    }
}

/// 一条天气指数。
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub name: String,
    pub category: String,
    pub text: String,
}

/// 日出日落 / 月升月落。
#[derive(Clone, Debug, Default)]
pub struct Astronomy {
    pub sunrise: String,
    pub sunset: String,
    pub moonrise: String,
    pub moonset: String,
    pub moon_phase: String,
}

/// 单个服务的调用状态（设置页逐项展示，不把网络错误当程序错误）。
#[derive(Clone, Debug)]
pub struct ApiStatus {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
}

/// 全部已支持服务的聚合快照。
#[derive(Clone, Debug, Default)]
pub struct WeatherBundle {
    pub now: WeatherNow,
    pub hourly: Vec<Hourly>,
    pub minutely: Minutely,
    pub air: Option<AirNow>,
    pub history: Option<TimeMachine>,
    pub warnings: Vec<Warning>,
    pub indices: Vec<Index>,
    pub astronomy: Option<Astronomy>,
    pub status: Vec<ApiStatus>,
}

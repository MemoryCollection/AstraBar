//! @file       weather_daily.rs
//! @role      和风天气 /v7/weather/7d 未来三天预报：JWT 取数 + JSON 解析
//! @functions
//!   - Daily                                  一天预报（日期/昼夜天气/温度/风/湿度/降水/天文）
//!   - Daily::label() -> String               短日期标签（MM-DD）
//!   - fetch_daily(config) -> Result<Vec<Daily>, String>  签 JWT 取 7d 数据，只留未来三天
//!   - parse_daily(&serde_json::Value) -> Vec<Daily>      纯解析，便于无网络单测
//!   - future_days(&[Daily], &str) -> Vec<Daily>          过滤掉今天，取后三天
//! @depends    widgets::qweather::{QWeatherConfig, make_jwt}, ureq, serde_json
//! @state      新增 · 悬浮天气详情面板未来三天预报数据源

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::qweather::{make_jwt, QWeatherConfig};

/// 和未来 3 天预报的一行；字段按 QWeather /v7/weather/7d 返回保留。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Daily {
    pub date: String,
    pub text_day: String,
    pub text_night: String,
    pub temp_max: String,
    pub temp_min: String,
    pub wind_dir: String,
    pub wind_scale: String,
    pub wind_dir_night: String,
    pub wind_scale_night: String,
    pub humidity: String,
    pub precip: String,
    pub pop: String,
    pub pressure: String,
    pub vis: String,
    pub cloud: String,
    pub uv_index: String,
    pub sunrise: String,
    pub sunset: String,
    pub moonrise: String,
    pub moonset: String,
    pub moon_phase: String,
}

impl Daily {
    /// 面板日期标签：12-06 这样的 MM-DD。
    pub fn label(&self) -> String {
        self.date.get(5..10).unwrap_or(&self.date).to_string()
    }

    /// 温度范围展示：-1° ~ 8°。
    pub fn range(&self) -> String {
        format!("{}° ~ {}°", self.temp_min, self.temp_max)
    }
}

/// 取未来三天预报；失败时把 HTTP/JSON 错误转成可读文本，不影响实时天气。
pub fn fetch_daily(config: &QWeatherConfig) -> Result<Vec<Daily>, String> {
    let jwt = make_jwt(config)?;
    let url = format!(
        "https://{}/v7/weather/7d?location={}&lang=zh",
        config.host, config.location
    );
    let response = ureq::get(&url)
        .set("Authorization", &format!("Bearer {jwt}"))
        .call()
        .map_err(|e| format!("三天预报请求失败: {e}"))?;
    let text = response
        .into_string()
        .map_err(|e| format!("三天预报读取失败: {e}"))?;
    if std::env::var_os("ASTRABAR_DEBUG").is_some() {
        let _ = std::fs::write("target/qweather-daily-raw.txt", &text);
    }
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("三天预报 JSON 解析失败: {e}"))?;
    let days = parse_daily(&value);
    Ok(future_days(&days, &today_cn()))
}

/// 7d 接口包含今天；对照参考图，面板要「今天 + 后两天」共三张卡片。
pub fn future_days(days: &[Daily], today: &str) -> Vec<Daily> {
    let future: Vec<Daily> = days
        .iter()
        .filter(|d| d.date.as_str() >= today)
        .cloned()
        .take(3)
        .collect();
    if future.is_empty() {
        days.iter().take(3).cloned().collect()
    } else {
        future
    }
}

/// UTC+8 的今天（YYYY-MM-DD），与 QWeather 的 fxDate 同格式。
fn today_cn() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
        + 8 * 3600;
    let days = secs.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Howard Hinnant 的 civil_from_days：epoch 1970-01-01 → 民用日期。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    y += if m <= 2 { 1 } else { 0 };
    (y, m as u32, d as u32)
}

/// 从 QWeather 响应里抽出每日预报；字段缺失用空串，界面显示「—」。
pub fn parse_daily(value: &Value) -> Vec<Daily> {
    let Some(list) = value.get("daily").and_then(|d| d.as_array()) else {
        return Vec::new();
    };
    list.iter()
        .map(|item| Daily {
            date: str_field(item, "fxDate"),
            text_day: str_field(item, "textDay"),
            text_night: str_field(item, "textNight"),
            temp_max: str_field(item, "tempMax"),
            temp_min: str_field(item, "tempMin"),
            wind_dir: str_field(item, "windDirDay"),
            wind_scale: str_field(item, "windScaleDay"),
            wind_dir_night: str_field(item, "windDirNight"),
            wind_scale_night: str_field(item, "windScaleNight"),
            humidity: str_field(item, "humidity"),
            precip: str_field(item, "precip"),
            pop: str_field(item, "pop"),
            pressure: str_field(item, "pressure"),
            vis: str_field(item, "vis"),
            cloud: str_field(item, "cloud"),
            uv_index: str_field(item, "uvIndex"),
            sunrise: str_field(item, "sunrise"),
            sunset: str_field(item, "sunset"),
            moonrise: str_field(item, "moonrise"),
            moonset: str_field(item, "moonset"),
            moon_phase: str_field(item, "moonPhase"),
        })
        .collect()
}

fn str_field(value: &Value, key: &str) -> String {
    value.get(key).map_or(String::new(), |v| match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_daily_reads_fields() {
        let json: Value = serde_json::from_str(
            r#"{"code":"200","daily":[
                {"fxDate":"2026-12-05","tempMax":"8","tempMin":"-1","textDay":"晴","textNight":"多云","windDirDay":"北风","windScaleDay":"3","humidity":"68","precip":"0.0","sunrise":"07:21"},
                {"fxDate":"2026-12-06","tempMax":"6","tempMin":"-2","textDay":"阴","textNight":"阴"},
                {"fxDate":"2026-12-07","tempMax":"5","tempMin":"-3"},
                {"fxDate":"2026-12-08","tempMax":"9","tempMin":"0"}
            ]}"#,
        )
        .unwrap();
        let days = parse_daily(&json);
        assert_eq!(days.len(), 4);
        assert_eq!(days[0].label(), "12-05");
        assert_eq!(days[0].range(), "-1° ~ 8°");
        assert_eq!(days[0].text_day, "晴");
        assert_eq!(days[0].wind_scale, "3");
        assert_eq!(days[1].text_night, "阴");

        let future = future_days(&days, "2026-12-05");
        assert_eq!(future.len(), 3, "今天 + 后两天共三张卡片");
        assert_eq!(future[0].label(), "12-05");
        assert_eq!(future[2].label(), "12-07");
    }

    #[test]
    fn parse_daily_tolerates_missing_data() {
        assert!(parse_daily(&serde_json::json!({"code":"404"})).is_empty());
    }

    /// 真凭据验证：仅 ASTRABAR_QW_LIVE=1 时跑，和 qweather_api 的实机测试同一开关。
    #[test]
    fn live_fetch_daily_when_enabled() {
        if std::env::var_os("ASTRABAR_QW_LIVE").is_none() {
            return;
        }
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/qweather.conf");
        let cfg = QWeatherConfig::load(&path).expect("配置读取失败");
        let days = fetch_daily(&cfg).expect("三天预报请求失败");
        assert!(!days.is_empty(), "三天预报不应为空");
        std::fs::write("target/qweather-daily-live.txt", format!("{days:#?}")).unwrap();
    }
}

use super::*;
use astrabar::core::wifi_locations::{current_ssid, WifiLocationConfig};
use chrono::Local;
use std::sync::{Arc, Mutex};

/// 取数共享状态：上一份快照与当前 WiFi 绑定覆盖的定位。
pub struct FetchRuntime {
    pub last: WeatherSnapshot,
    pub wifi_override: Option<String>,
}

pub type SharedFetchRuntime = Arc<Mutex<FetchRuntime>>;

pub fn new_runtime() -> SharedFetchRuntime {
    Arc::new(Mutex::new(FetchRuntime {
        last: WeatherSnapshot::default(),
        wifi_override: None,
    }))
}

/// 检测当前 WiFi；命中绑定导致覆盖值变化时返回 true，调用方据此唤醒取数任务。
/// 只改内存副本，不写回配置文件。
pub fn check_wifi(rt: &SharedFetchRuntime) -> bool {
    let detected = {
        let cfg = WifiLocationConfig::load();
        if cfg.enabled {
            current_ssid().and_then(|ssid| cfg.location_for(&ssid).map(str::to_string))
        } else {
            None
        }
    };
    let mut runtime = rt.lock().unwrap_or_else(|e| e.into_inner());
    if detected == runtime.wifi_override {
        return false;
    }
    runtime.wifi_override = detected;
    true
}

/// 取一次实况/逐时/三天/预警。配置每次重读；设置页保存后调度器会提前触发本任务。
/// 单次失败保留上一份数据，避免网络抖动时胶囊和展开区一起清空。
pub fn fetch_once<F, N>(rt: &SharedFetchRuntime, emit: F, emit_notice: N)
where
    F: Fn(WeatherSnapshot),
    N: Fn(Notice),
{
    let wifi_override = {
        let runtime = rt.lock().unwrap_or_else(|e| e.into_inner());
        runtime.wifi_override.clone()
    };
    let config = match load_config() {
        Ok(config) => config,
        Err(error) => {
            let mut failed = WeatherSnapshot::default();
            failed.error = error;
            emit(failed);
            return;
        }
    };
    // WiFi 命中时用绑定 location 取数；配置副本不落盘，离开后自动恢复默认。
    let fetch_config = match wifi_override.as_ref() {
        Some(location) => {
            let mut c = config.clone();
            c.location = location.clone();
            c
        }
        None => config,
    };
    let mut next = {
        let runtime = rt.lock().unwrap_or_else(|e| e.into_inner());
        runtime.last.clone()
    };

    next.error.clear();
    match fetch_now(&fetch_config) {
        Ok(now_data) => {
            next.city = now_data.city;
            next.text = now_data.text;
            next.temp = now_data.temp;
            next.wind = format!("{} {}级", now_data.wind_dir, now_data.wind_scale);
            next.humidity = format!("湿度{}%", now_data.humidity);
        }
        Err(error) => next.error = format!("实况获取失败：{error}"),
    }
    match fetch_hourly(&fetch_config) {
        Ok(hours) => next.hourly = hours,
        Err(error) => {
            if next.error.is_empty() {
                next.error = format!("逐时预报获取失败：{error}");
            }
        }
    }
    match fetch_daily(&fetch_config) {
        Ok(days) => next.daily = days,
        Err(error) => {
            if next.error.is_empty() {
                next.error = format!("预报获取失败：{error}");
            }
        }
    }
    // 预警单独请求：失败只记日志，不污染天气快照；横幅按 id 去重。
    match fetch_warnings(&fetch_config) {
        Ok(warnings) => {
            for warning in &warnings {
                emit_notice(warning_notice(warning));
            }
            next.warnings = newest_warnings(warnings);
        }
        Err(error) => eprintln!("天气预警获取失败：{error}"),
    }
    next.updated = Local::now().format("%H:%M").to_string();
    {
        let mut runtime = rt.lock().unwrap_or_else(|e| e.into_inner());
        runtime.last = next.clone();
    }
    emit(next);
}

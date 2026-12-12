use super::*;
use astrabar::core::wifi_locations::{current_ssid, WifiLocationConfig};

/// 后台取数线程；配置缺失也投一条带错误文案的快照，让 UI 不再显示「获取中」。
/// 单次失败保留上一份数据，避免网络抖动时胶囊和展开区一起清空。
/// 每次取数顺带请求预警：新预警投到 notice channel 由通用横幅展示，失败不影响天气快照。
///
/// 另外每 15 秒检测一次当前 WiFi：命中「SSID → 定位」绑定时用绑定 location 临时取数，
/// 离开已绑定 WiFi（或未启用）则恢复默认。覆盖只作用于内存里的配置副本，不写回配置文件。
pub fn spawn_fetcher<F, N>(emit: F, emit_notice: N) -> std::io::Result<()>
where
    F: Fn(WeatherSnapshot) + Send + 'static,
    N: Fn(Notice) + Send + 'static,
{
    std::thread::Builder::new()
        .name("weather-fetch".into())
        .spawn(move || {
            let mut config = match load_config() {
                Ok(config) => Some(config),
                Err(error) => {
                    let mut snapshot = WeatherSnapshot::default();
                    snapshot.error = error;
                    emit(snapshot);
                    None
                }
            };
            let mut last = WeatherSnapshot::default();
            let mut next_fetch = std::time::Instant::now();
            // WiFi 自动切换：当前生效的绑定定位（None=用默认），以及下次检测时刻。
            let mut wifi_override: Option<String> = None;
            let mut next_wifi_check = std::time::Instant::now();
            loop {
                let now = std::time::Instant::now();
                // 配置可能刚在设置页改过（含首次缺失后补上），每次取数前重读。
                if RELOAD_REQUESTED.swap(false, Ordering::Relaxed) {
                    config = load_config().ok();
                    next_fetch = now;
                }
                // 周期性检测 WiFi；命中规则变化时立即触发一次取数。
                if now >= next_wifi_check {
                    next_wifi_check = now + Duration::from_secs(15);
                    let detected = {
                        let cfg = WifiLocationConfig::load();
                        if cfg.enabled {
                            current_ssid()
                                .and_then(|ssid| cfg.location_for(&ssid).map(str::to_string))
                        } else {
                            None
                        }
                    };
                    if detected != wifi_override {
                        wifi_override = detected;
                        next_fetch = now;
                    }
                }
                if now < next_fetch {
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
                next_fetch = std::time::Instant::now() + Duration::from_secs(600);
                let mut next = last.clone();
                let Some(config) = config.as_ref() else {
                    let mut failed = last.clone();
                    failed.error = "和风天气未配置，请在设置页填写凭据".into();
                    emit(failed);
                    continue;
                };
                // WiFi 命中时用绑定 location 取数；配置副本不落盘，离开后自动恢复默认。
                let fetch_config = match wifi_override.as_ref() {
                    Some(location) => {
                        let mut c = config.clone();
                        c.location = location.clone();
                        c
                    }
                    None => config.clone(),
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
                // 预警单独请求：失败只记日志，不污染天气快照的错误文案。
                // 横幅按 id 去重，同一预警每 10 分钟重复投递也不会再弹；
                // 快照另存最近 3 条，供天气面板顶部预警条就地展示全文。
                match fetch_warnings(&fetch_config) {
                    Ok(warnings) => {
                        for warning in &warnings {
                            emit_notice(warning_notice(warning));
                        }
                        next.warnings = newest_warnings(warnings);
                    }
                    Err(error) => eprintln!("天气预警获取失败: {error}"),
                }
                next.updated = Local::now().format("%H:%M").to_string();
                last = next.clone();
                emit(next);
            }
        })
        .map(|_| ())
}

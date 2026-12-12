use super::*;

impl WeatherBundle {
    /// 设置页测试按钮的一行结果；失败项单独列出，方便判断是权限还是配置问题。
    pub fn summary(&self) -> String {
        let ok = self.status.iter().filter(|s| s.ok).count();
        let failed: Vec<String> = self
            .status
            .iter()
            .filter(|s| !s.ok)
            .map(|s| format!("{}: {}", s.name, s.detail))
            .collect();
        let mut head = if failed.is_empty() {
            format!("连接成功 · {ok}/{} 项服务返回数据", self.status.len())
        } else {
            format!("{ok}/{} 项成功；{}", self.status.len(), failed.join("；"))
        };
        // 把各类接口的关键值压进一行，设置页不必再展开 JSON 就能判断是否可用。
        let mut highlights: Vec<String> = Vec::new();
        if !self.hourly.is_empty() {
            highlights.push(format!("逐时 {} 条", self.hourly.len()));
        }
        if !self.minutely.summary.is_empty() {
            highlights.push(self.minutely.summary.clone());
        } else if !self.minutely.wet.is_empty() {
            highlights.push(format!("降水 {} 段", self.minutely.wet.len()));
        }
        if let Some(a) = &self.air {
            highlights.push(format!(
                "空气 {} AQI{} 首要{} PM2.5 {}",
                a.category, a.aqi,
                if a.primary.is_empty() { "—" } else { &a.primary },
                if a.pm2p5.is_empty() { "—" } else { &a.pm2p5 },
            ));
        }
        if let Some(h) = &self.history {
            highlights.push(format!(
                "时光机 {} {}/{}° 湿度{}%",
                if h.date.is_empty() { "—" } else { &h.date },
                h.temp_max,
                h.temp_min,
                if h.humidity.is_empty() { "—" } else { &h.humidity },
            ));
        }
        if self.warnings.is_empty() {
            highlights.push("无预警".into());
        } else if let Some(w) = self.warnings.first() {
            highlights.push(format!(
                "预警 {} 条（{} {} · {}）",
                self.warnings.len(),
                w.level,
                w.title,
                truncate(&w.text, 18),
            ));
        }
        if let Some(i) = self.indices.first() {
            highlights.push(format!(
                "指数 {} 项：{} {} · {}",
                self.indices.len(),
                i.name,
                i.category,
                truncate(&i.text, 18),
            ));
        }
        if let Some(a) = &self.astronomy {
            highlights.push(format!(
                "日出{} 日落{} {}",
                clock_of(&a.sunrise),
                clock_of(&a.sunset),
                if a.moon_phase.is_empty() { "".into() } else { a.moon_phase.clone() },
            ));
        }
        if !highlights.is_empty() {
            head.push_str(" · ");
            head.push_str(&highlights.join("；"));
        }
        head
    }
}

/// 拉取全部服务。实时天气失败才算整体失败；其它服务各自记录状态。
pub fn fetch_all(config: &QWeatherConfig) -> Result<WeatherBundle, String> {
    let now = fetch_now(config)?;
    let token = make_jwt(config)?;
    let mut out = WeatherBundle { now, ..Default::default() };

    let loc = &config.location;
    match get_json(config, &token, "/v7/weather/24h", &[("location", loc.clone())]) {
        Ok(v) => {
            out.hourly = parse_hourly(&v);
            let n = out.hourly.len();
            push_ok(&mut out, "逐时预报", n);
        }
        Err(e) => push_err(&mut out, "逐时预报", e),
    }

    // 分钟降水只认经纬度；配置未填时先用 Geo API 反查一次。
    let coord = if !config.lat.is_empty() && !config.lon.is_empty() {
        Some(format!("{},{}", config.lon, config.lat))
    } else {
        match location_of(config, &token, loc) {
            Ok(c) => Some(c),
            Err(e) => {
                push_err(&mut out, "分钟降水", e);
                None
            }
        }
    };
    if let Some(coord) = coord {
        match get_json(config, &token, "/v7/minutely/5m", &[("location", coord)]) {
            Ok(v) => {
                out.minutely.summary = str_field(&v, "summary");
                out.minutely.wet = v
                    .get("minutely")
                    .and_then(Value::as_array)
                    .unwrap_or(&Vec::new())
                    .iter()
                    .filter(|m| str_field(m, "precip").parse::<f32>().unwrap_or(0.0) > 0.0)
                    .take(6)
                    .map(|m| (str_field(m, "fxTime"), str_field(m, "precip")))
                    .collect();
                push_ok(&mut out, "分钟降水", v.get("minutely").and_then(Value::as_array).map_or(0, Vec::len));
            }
            Err(e) => push_err(&mut out, "分钟降水", e),
        }
    }

    match get_json(config, &token, "/v7/air/now", &[("location", loc.clone())]) {
        Ok(v) => {
            let now_air = v.get("now").cloned().unwrap_or(Value::Null);
            out.air = Some(AirNow {
                aqi: str_field(&now_air, "aqi"),
                category: str_field(&now_air, "category"),
                primary: str_field(&now_air, "primary"),
                pm2p5: str_field(&now_air, "pm2p5"),
            });
            push_ok(&mut out, "空气质量", 1);
        }
        Err(e) => push_err(&mut out, "空气质量", e),
    }

    let yesterday = date_at(-1);
    match get_json(
        config,
        &token,
        "/v7/historical/weather",
        &[("location", loc.clone()), ("date", yesterday.clone())],
    ) {
        Ok(v) => {
            let daily = v.get("weatherDaily").cloned().unwrap_or(Value::Null);
            out.history = Some(TimeMachine {
                date: str_field(&daily, "date"),
                temp_max: str_field(&daily, "tempMax"),
                temp_min: str_field(&daily, "tempMin"),
                humidity: str_field(&daily, "humidity"),
            });
            push_ok(&mut out, "天气时光机", 1);
        }
        Err(e) => push_err(&mut out, "天气时光机", e),
    }

    match get_json(config, &token, "/v7/warning/now", &[("location", loc.clone())]) {
        Ok(v) => {
            out.warnings = parse_warnings(&v);
            let n = out.warnings.len();
            push_ok(&mut out, "天气预警", n);
        }
        Err(e) => push_err(&mut out, "天气预警", e),
    }

    match get_json(
        config,
        &token,
        "/v7/indices/1d",
        &[("location", loc.clone()), ("type", "0".into())],
    ) {
        Ok(v) => {
            out.indices = v
                .get("daily")
                .and_then(Value::as_array)
                .unwrap_or(&Vec::new())
                .iter()
                .map(|d| Index {
                    name: str_field(d, "name"),
                    category: str_field(d, "category"),
                    text: str_field(d, "text"),
                })
                .collect();
            let n = out.indices.len();
            push_ok(&mut out, "天气指数", n);
        }
        Err(e) => push_err(&mut out, "天气指数", e),
    }

    let today = date_at(0);
    let mut astro = Astronomy::default();
    let mut astro_err = Vec::new();
    match get_json(
        config,
        &token,
        "/v7/astronomy/sun",
        &[("location", loc.clone()), ("date", today.clone())],
    ) {
        Ok(v) => {
            astro.sunrise = str_field(&v, "sunrise");
            astro.sunset = str_field(&v, "sunset");
        }
        Err(e) => astro_err.push(e),
    }
    match get_json(
        config,
        &token,
        "/v7/astronomy/moon",
        &[("location", loc.clone()), ("date", today.clone())],
    ) {
        Ok(v) => {
            astro.moonrise = str_field(&v, "moonrise");
            astro.moonset = str_field(&v, "moonset");
            astro.moon_phase = str_field(&v, "moonPhase");
        }
        Err(e) => astro_err.push(e),
    }
    if astro_err.is_empty() {
        out.astronomy = Some(astro);
        push_ok(&mut out, "天文", 1);
    } else {
        push_err(&mut out, "天文", astro_err.join("；"));
    }

    Ok(out)
}

pub fn push_ok(out: &mut WeatherBundle, name: &'static str, n: usize) {
    out.status.push(ApiStatus { name, ok: true, detail: format!("{n} 条") });
}

pub fn push_err(out: &mut WeatherBundle, name: &'static str, detail: String) {
    out.status.push(ApiStatus { name, ok: false, detail });
}

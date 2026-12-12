use super::*;


/// 按字符截断长文案，设置页一行显示得下。
pub fn truncate(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        s.to_string()
    } else {
        format!("{}…", chars[..n].iter().collect::<String>())
    }
}

/// `2026-12-05T07:20+08:00` → `07:20`；空值回退 `—`。
pub fn clock_of(s: &str) -> String {
    if s.is_empty() {
        "—".into()
    } else {
        s.get(11..16).unwrap_or(s).to_string()
    }
}

pub fn str_field(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// 统一请求：Bearer JWT + Gzip（ureq 默认开启），业务码非 200 也转成可读错误。
pub fn get_json(
    config: &QWeatherConfig,
    token: &str,
    path: &str,
    params: &[(&str, String)],
) -> Result<Value, String> {
    let mut url = format!("https://{}{}", config.host.trim(), path);
    if !params.is_empty() {
        url.push('?');
        for (i, (k, v)) in params.iter().enumerate() {
            if i > 0 {
                url.push('&');
            }
            url.push_str(&urlencode(k));
            url.push('=');
            url.push_str(&urlencode(v));
        }
    }
    let body = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("HTTP {code}"),
            ureq::Error::Transport(t) => format!("网络错误: {}", t),
        })?
        .into_string()
        .map_err(|e| format!("读取响应失败: {e}"))?;
    let value: Value = serde_json::from_str(&body).map_err(|e| format!("JSON 解析失败: {e}"))?;
    if let Some(err) = value.get("error") {
        return Err(str_field(err, "detail"));
    }
    let code = str_field(&value, "code");
    if !code.is_empty() && code != "200" {
        return Err(format!("业务码 {code}"));
    }
    Ok(value)
}

/// LocationID → 经纬度（分钟降水只接受坐标）。
pub fn location_of(config: &QWeatherConfig, token: &str, location: &str) -> Result<String, String> {
    let value = get_json(
        config,
        token,
        "/geo/v2/city/lookup",
        &[("location", location.to_string()), ("number", "1".into())],
    )?;
    let first = value
        .get("location")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .ok_or_else(|| "Geo API 未返回坐标，请在配置里填 lat/lon".to_string())?;
    let lat = str_field(first, "lat");
    let lon = str_field(first, "lon");
    if lat.is_empty() || lon.is_empty() {
        return Err("Geo API 坐标为空，请在配置里填 lat/lon".to_string());
    }
    Ok(format!("{lon},{lat}"))
}

/// ASCII URL 编码（配置和风的参数里只有 ID / 坐标 / 日期，中文会被逐字节编码）。
pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b',') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 以 UTC+8 为基准取今天/昨天，格式 yyyyMMdd（时光机只支持最近 10 天、不含今天）。
pub fn date_at(offset_days: i64) -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + 8 * 3600
        + offset_days * 86400;
    let days = secs.div_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}{m:02}{d:02}")
}

/// Howard Hinnant 的 days→公历算法；days 为 1970-01-01 起的天数。
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

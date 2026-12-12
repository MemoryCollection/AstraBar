use super::*;

/// 城市搜索结果（Geo API `/geo/v2/city/lookup`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CityResult {
    pub id: String,
    pub name: String,
    pub adm1: String,
    pub adm2: String,
    pub lat: String,
    pub lon: String,
}

impl CityResult {
    /// 设置页结果显示：`北京 · 朝阳` 这样带行政区，避免同名城市分不清。
    pub fn label(&self) -> String {
        if self.adm2.is_empty() || self.adm2 == self.name {
            self.name.clone()
        } else {
            format!("{} · {}", self.adm2, self.name)
        }
    }
}

/// 按城市名 / 拼音 / LocationID 搜索，最多取 6 条。
/// 走与天气接口同一套 Ed25519 JWT；关键字为空或业务失败都转成可读错误。
pub fn city_search(config: &QWeatherConfig, keyword: &str) -> Result<Vec<CityResult>, String> {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return Err("请输入城市名或拼音".into());
    }
    let token = make_jwt(config)?;
    let value = get_json(
        config,
        &token,
        "/geo/v2/city/lookup",
        &[("location", keyword.to_string()), ("number", "6".into())],
    )?;
    let cities = parse_cities(&value);
    if cities.is_empty() {
        return Err(format!("未找到与「{keyword}」匹配的城市"));
    }
    Ok(cities)
}

/// 自动定位：先用公开 IP 服务拿经纬度，再用和风城市搜索做坐标反查。
///
/// 和风 Geo API 没有「按 IP 定位」接口，但支持 `location=经度,纬度` 反查；
/// 最终 LocationID / 城市名 / 坐标全部来自和风，避免把第三方城市名写进配置。
pub fn auto_locate(config: &QWeatherConfig) -> Result<CityResult, String> {
    let body = ureq::get("https://ipinfo.io/json")
        .call()
        .map_err(|e| format!("IP 定位请求失败: {e}"))?
        .into_string()
        .map_err(|e| format!("IP 定位响应读取失败: {e}"))?;
    let value: Value = serde_json::from_str(&body).map_err(|e| format!("IP 定位 JSON 解析失败: {e}"))?;
    let loc = str_field(&value, "loc");
    let (lat, lon) = loc
        .split_once(',')
        .map(|(lat, lon)| (lat.trim().to_string(), lon.trim().to_string()))
        .ok_or_else(|| "IP 服务未返回经纬度".to_string())?;
    if lat.is_empty() || lon.is_empty() {
        return Err("IP 服务返回的经纬度为空".into());
    }
    let mut cities = city_search(config, &format!("{lon},{lat}"))?;
    let first = cities.remove(0);
    // city_search 只返回行政名；这里把 IP 反查到的坐标保留下来，便于分钟降水接口直接用。
    Ok(CityResult { lat, lon, ..first })
}

/// Geo 响应的纯解析，便于无网络单测。
pub fn parse_cities(value: &Value) -> Vec<CityResult> {
    let Some(items) = value.get("location").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .map(|v| CityResult {
            id: str_field(v, "id"),
            name: str_field(v, "name"),
            adm1: str_field(v, "adm1"),
            adm2: str_field(v, "adm2"),
            lat: str_field(v, "lat"),
            lon: str_field(v, "lon"),
        })
        .filter(|c| !c.id.is_empty() && !c.name.is_empty())
        .collect()
}

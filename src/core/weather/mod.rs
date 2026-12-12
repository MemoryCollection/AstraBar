//! 天气数据层：和风天气 JWT 签名、实况/逐时/三天预报、城市搜索（不含绘制）。

pub mod qweather;
pub mod qweather_api;
pub mod weather_daily;

pub use qweather::{fetch_now, generate_keypair, QWeatherConfig, WeatherNow};
pub use qweather_api::{
    auto_locate, city_search, fetch_all, fetch_hourly, fetch_warnings, CityResult, Hourly, Warning,
    WeatherBundle,
};
pub use weather_daily::{fetch_daily, future_days, Daily};

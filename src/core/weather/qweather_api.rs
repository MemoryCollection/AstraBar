#![allow(unused_imports)]
//! @file       qweather_api.rs
//! @role       和风天气 Web API v7 全量取数：逐时 / 分钟降水 / 空气 / 时光机 / 预警 / 指数 / 天文
//! @functions
//!   - fetch_all(config) -> Result<WeatherBundle, String>  一次拉取全部已支持服务（单项失败不拖垮实时天气）
//!   - fetch_hourly(config) -> Result<Vec<Hourly>, String>  单独拉取逐时预报（UI 温度曲线用，少一次全量请求）
//!   - WeatherBundle                                      面板/设置页共用的聚合快照
//!   - ApiStatus                                          单个服务的成功/失败原因
//!   - WeatherBundle::summary() -> String                 设置页「测试连接」的一行摘要
//!   - get_json / location_of / date_at / urlencode       (private) 请求、坐标反查与日期/编码工具
//! @depends    widgets::qweather::{QWeatherConfig, WeatherNow, make_jwt, fetch_now}, ureq, serde_json
//! @state      所有请求走 Ed25519 JWT；data/ 下密钥不入库；单项接口无权限只记状态

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::qweather::{fetch_now, make_jwt, QWeatherConfig, WeatherNow};

// ---- split modules ----
mod fetch;
mod geo;
mod models;
mod util;
#[cfg(test)]
mod tests;

pub use fetch::*;
pub use geo::*;
pub use models::*;
pub use util::*;

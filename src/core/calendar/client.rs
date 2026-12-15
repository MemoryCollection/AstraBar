//! 飞书开放平台客户端：令牌换取/刷新、HTTP 封装与统一错误解析。
//!
//! 业务接口按领域拆在子模块里：
//! - `calendar`：日程拉取、新建/更新/删除、主日历 ID；
//! - `tasks`：任务拉取、完成、删除、新建/更新、我的 open_id。
//!
//! 只用 ureq（主 crate 已有依赖）。所有请求都带 Bearer token，
//! 业务码 code != 0 一律转成可读错误。密钥绝不写日志。

mod calendar;
mod tasks;

pub use calendar::*;
pub use tasks::*;

use super::model::FeishuConfig;

const BASE: &str = "https://open.feishu.cn/open-apis";

/// OAuth 授权 URL：在设置页用系统浏览器打开，用户授权后回调本地端口带 code。
pub fn authorize_url(config: &FeishuConfig, state: &str) -> String {
    format!(
        "{BASE}/authen/v1/authorize?app_id={}&redirect_uri={}&scope={}&state={}",
        urlencode(&config.app_id),
        urlencode(&config.redirect_uri()),
        // calendar:calendar 是日历读写（建/改/删日程），task:task:write 是任务读写（完成/删除/新建/修改）。
        urlencode("calendar:calendar calendar:calendar:readonly task:task:readonly task:task:write"),
        urlencode(state),
    )
}

/// 应用访问令牌：换取/刷新 user_access_token 时都要在 Header 里带它。
fn app_access_token(config: &FeishuConfig) -> Result<String, String> {
    let body = serde_json::json!({ "app_id": config.app_id, "app_secret": config.app_secret });
    let value = post("/auth/v3/app_access_token/internal", None, &body)?;
    let token = str_field(&value, "app_access_token");
    if token.is_empty() {
        return Err("获取 app_access_token 失败（检查 App ID/Secret）".into());
    }
    Ok(token)
}

/// 用授权码换取 user_access_token + refresh_token。
pub fn exchange_code(config: &FeishuConfig, code: &str) -> Result<TokenInfo, String> {
    let app_token = app_access_token(config)?;
    let body = serde_json::json!({
        "grant_type": "authorization_code",
        "code": code,
    });
    let value = post("/authen/v1/access_token", Some(&app_token), &body)?;
    let data = value.get("data").ok_or_else(|| "授权响应缺少 data".to_string())?;
    Ok(TokenInfo {
        access_token: str_field(data, "access_token"),
        refresh_token: str_field(data, "refresh_token"),
        expires_in: data.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(7200),
    })
}

/// 用 refresh_token 续期 user_access_token。
pub fn refresh_token(config: &FeishuConfig) -> Result<TokenInfo, String> {
    let app_token = app_access_token(config)?;
    let body = serde_json::json!({
        "grant_type": "refresh_token",
        "refresh_token": config.refresh_token,
    });
    let value = post("/authen/v1/refresh_access_token", Some(&app_token), &body)?;
    let data = value.get("data").ok_or_else(|| "刷新响应缺少 data".to_string())?;
    Ok(TokenInfo {
        access_token: str_field(data, "access_token"),
        refresh_token: {
            let r = str_field(data, "refresh_token");
            if r.is_empty() { config.refresh_token.clone() } else { r }
        },
        expires_in: data.get("expires_in").and_then(|v| v.as_i64()).unwrap_or(7200),
    })
}

#[derive(Clone, Debug)]
pub struct TokenInfo {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
}

/// GET 请求：Bearer token + 查询参数，统一解析飞书业务码。
fn get(path: &str, token: &str, params: &[(&str, String)]) -> Result<serde_json::Value, String> {
    let mut url = format!("{BASE}{path}");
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
        .map_err(|e| http_error(e))?
        .into_string()
        .map_err(|e| format!("读取响应失败: {e}"))?;
    parse_envelope(&body)
}

/// POST 请求：token 为 Some 时放 Bearer Header（换取 user token 用 app_access_token）。
fn post(
    path: &str,
    token: Option<&str>,
    body: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut req = ureq::post(&format!("{BASE}{path}"));
    if let Some(t) = token {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }
    let payload = body.to_string();
    let text = req
        .set("Content-Type", "application/json; charset=utf-8")
        .send_string(&payload)
        .map_err(|e| http_error(e))?
        .into_string()
        .map_err(|e| format!("读取响应失败: {e}"))?;
    parse_envelope(&text)
}

/// PATCH 请求：更新资源，Bearer token，统一解析飞书业务码。
fn patch(
    path: &str,
    token: &str,
    body: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let payload = body.to_string();
    let text = ureq::patch(&format!("{BASE}{path}"))
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", "application/json; charset=utf-8")
        .send_string(&payload)
        .map_err(|e| http_error(e))?
        .into_string()
        .map_err(|e| format!("读取响应失败: {e}"))?;
    parse_envelope(&text)
}

/// DELETE 请求：Bearer token，统一解析飞书业务码。
fn delete(path: &str, token: &str) -> Result<serde_json::Value, String> {
    let text = ureq::delete(&format!("{BASE}{path}"))
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| http_error(e))?
        .into_string()
        .map_err(|e| format!("读取响应失败: {e}"))?;
    parse_envelope(&text)
}

/// 解析飞书统一响应包：code 非 0 转成可读错误。
fn parse_envelope(body: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("JSON 解析失败: {e}"))?;
    let code = value.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        let msg = str_field(&value, "msg");
        let hint = match code {
            99991663 | 99991661 => "（令牌过期或无效，请重新授权）",
            99991672 => "（应用未开通对应权限）",
            20029 => "（重定向地址未在飞书后台登记）",
            193003 => "（日程已经被删除）",
            _ => "",
        };
        return Err(format!("飞书错误 {code}: {msg}{hint}"));
    }
    Ok(value)
}

fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            // 飞书在 4xx 时会把业务码放在响应体里（如 193002 非组织者），
            // ureq 只在 Error::Status 里保留 Response，必须取出来解析才能定位。
            let body = resp.into_string().unwrap_or_default();
            if !body.is_empty() {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) {
                    let biz = value.get("code").and_then(|v| v.as_i64()).unwrap_or(0);
                    let msg = str_field(&value, "msg");
                    if biz != 0 {
                        let hint = match biz {
                            193002 => "（不是日程组织者，或无日历编辑权限；订阅日历/他人日程无法删除）",
                            191002 => "（当前身份没有该日历的访问权限）",
                            191004 => "（日历类型不支持写操作，仅主日历/共享日历可编辑）",
                            193001 => "（日程不存在或已被删除）",
                            193003 => "（日程已经被删除，无需再删）",
                            99991672 => "（应用未开通日历写权限，需在飞书后台开通并重新授权）",
                            99991663 | 99991661 => "（令牌过期或无效，请重新授权）",
                            _ => "",
                        };
                        return format!("HTTP {code} · 飞书 {biz}: {msg}{hint}");
                    }
                }
            }
            format!("HTTP {code}")
        }
        ureq::Error::Transport(t) => format!("网络错误: {t}"),
    }
}

/// 从统一错误文案里取飞书业务码，兼容 HTTP 4xx 与业务码 200 两种错误串。
pub fn feishu_error_code(err: &str) -> Option<i64> {
    let payload = if let Some(rest) = err.strip_prefix("HTTP ") {
        rest.split_once(" · 飞书 ").map(|(_, tail)| tail)?
    } else if let Some(rest) = err.strip_prefix("飞书错误 ") {
        rest
    } else {
        return None;
    };
    payload
        .split_once(':')
        .map(|(code, _)| code.trim().parse::<i64>().ok())?
}

/// 日程已经被服务端删除：删除操作应视为成功，不再回滚本地列表。
pub fn is_event_deleted_error(err: &str) -> bool {
    feishu_error_code(err) == Some(193003)
}

fn str_field(v: &serde_json::Value, key: &str) -> String {
    match v.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// 飞书时间戳大多是毫秒，本地统一用秒；13 位以上按毫秒折算。
fn normalize_secs(ts: i64) -> i64 {
    if ts > 100_000_000_000 { ts / 1000 } else { ts }
}

/// URL 编码（RFC 3986）：unreserved 字符保留，其余转 %XX。
pub fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

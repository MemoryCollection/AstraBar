//! @file       qweather.rs
//! @role       和风天气配置 + EdDSA JWT + HTTPS 实时天气读取
//! @functions
//!   - QWeatherConfig::default_path() -> PathBuf   默认 data/qweather.conf
//!   - QWeatherConfig::load(path) -> Result<Self, String>  读取 key=value 配置
//!   - QWeatherConfig::save(path) -> Result<(), String>   写回 key=value 配置
//!   - generate_keypair(private, public)                  生成 Ed25519 私钥/公钥 PEM
//!   - WeatherNow                              卡片/胶囊共用的实时快照（含 obs_time 观测时刻）
//!   - WeatherNow::short_temp() -> String             胶囊短数字（空值返回空串）
//!   - fetch_now(config) -> Result<WeatherNow, String>  签 JWT、请求、解析 JSON
//!   - make_jwt(config) -> Result<String, String>       (private) Ed25519 签发的 base64url JWT
//!   - keypair_from_pem(pem) -> Result<KeyPair, String> (private) 兼容 48/83 字节 PKCS#8 DER
//!   - b64url(bytes) -> String                         (private) URL-safe 无填充 base64
//! @depends    ureq 2 (rustls+gzip), serde_json, ed25519-compact, base64
//! @state      配置可保存、Ed25519 密钥对可生成；密钥仅在 data/，不进版本库

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_compact::{KeyPair, Seed};

/// 和风天气 Web API 配置。kid=凭据 ID，sub=项目 ID，host=控制台 API Host。
#[derive(Clone, Debug)]
pub struct QWeatherConfig {
    pub kid: String,
    pub sub: String,
    pub host: String,
    pub location: String,
    pub city: String,
    pub private_key: PathBuf,
    /// 生成的公钥落点（上传控制台用，不参与本地签名）。
    pub public_key: PathBuf,
    /// 分钟降水接口只接受经纬度；为空时由 Geo API 按 location 反查。
    pub lat: String,
    pub lon: String,
}

impl Default for QWeatherConfig {
    fn default() -> Self {
        Self {
            kid: String::new(),
            sub: String::new(),
            host: String::new(),
            location: "101010100".into(),
            city: "北京".into(),
            private_key: crate::core::support::data_path("qweather-ed25519-private.pem"),
            public_key: crate::core::support::data_path("qweather-ed25519-public.pem"),
            lat: String::new(),
            lon: String::new(),
        }
    }
}

/// 实时天气快照（胶囊数字、天气面板、桌面卡片共用）。
#[derive(Clone, Debug, Default)]
pub struct WeatherNow {
    pub temp: String,
    pub text: String,
    pub wind_dir: String,
    pub wind_scale: String,
    pub humidity: String,
    pub city: String,
    /// 和风实况的观测时刻（ISO 8601，带 +08:00），标题栏显示 HH:MM。
    pub obs_time: String,
}

impl WeatherNow {
    /// 胶囊模块上的短数字。
    pub fn short_temp(&self) -> String {
        if self.temp.is_empty() { String::new() } else { format!("{}°", self.temp) }
    }
}

impl QWeatherConfig {
    /// 默认配置位置：exe 同目录/data/qweather.conf（自启时工作目录不可靠）。
    pub fn default_path() -> PathBuf {
        crate::core::support::data_path("qweather.conf")
    }

    /// 读取简单 key=value 配置；忽略空行与 # 注释。
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("读取 {} 失败: {e}", path.display()))?;
        let mut kv = std::collections::HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                kv.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
        let get = |k: &str| -> Result<String, String> {
            let v = kv.get(k).cloned().unwrap_or_default();
            if v.is_empty() {
                Err(format!("{} 缺少 {k}", path.display()))
            } else {
                Ok(v)
            }
        };
        Ok(Self {
            kid: get("kid")?,
            sub: get("sub")?,
            host: get("host")?,
            location: kv.get("location").cloned().unwrap_or_else(|| "101010100".into()),
            city: kv.get("city").cloned().unwrap_or_else(|| "北京".into()),
            private_key: kv
                .get("private_key")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| crate::core::support::data_path("qweather-ed25519-private.pem")),
            public_key: kv
                .get("public_key")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| crate::core::support::data_path("qweather-ed25519-public.pem")),
            lat: kv.get("lat").cloned().unwrap_or_default(),
            lon: kv.get("lon").cloned().unwrap_or_default(),
        })
    }

    /// 写回 key=value 配置；注释掉的不是配置项的字段不落盘。
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建 {} 失败: {e}", parent.display()))?;
        }
        let text = format!(
            "# 和风天气配置（data/ 已 gitignore，勿提交）\n\
             kid={}\nsub={}\nhost={}\nlocation={}\ncity={}\n\
             private_key={}\npublic_key={}\nlat={}\nlon={}\n",
            self.kid,
            self.sub,
            self.host,
            self.location,
            self.city,
            self.private_key.display(),
            self.public_key.display(),
            self.lat,
            self.lon,
        );
        std::fs::write(path, text).map_err(|e| format!("写入 {} 失败: {e}", path.display()))
    }
}

/// 生成 Ed25519 密钥对：私钥 / 公钥分别落 PEM 文件（PEM 内容不进日志/界面）。
///
/// 和风控制台要求把公钥全文粘到「添加凭据」里；重新生成后旧凭据立即失效。
pub fn generate_keypair(
    private_path: impl AsRef<Path>,
    public_path: impl AsRef<Path>,
) -> Result<(PathBuf, PathBuf), String> {
    let private_path = private_path.as_ref().to_path_buf();
    let public_path = public_path.as_ref().to_path_buf();
    let pem = KeyPair::generate().to_pem();
    const PUB_MARK: &str = "-----BEGIN PUBLIC KEY-----";
    let (sk, pk) = pem
        .split_once(PUB_MARK)
        .ok_or_else(|| "密钥库返回的 PEM 缺少公钥段".to_string())?;
    let pk = format!("{PUB_MARK}{pk}");
    for (path, body) in [(&private_path, sk), (&public_path, pk.as_str())] {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建 {} 失败: {e}", parent.display()))?;
        }
        std::fs::write(path, body).map_err(|e| format!("写入 {} 失败: {e}", path.display()))?;
    }
    Ok((private_path, public_path))
}

/// 请求实时天气：EdDSA JWT 认证，ureq 默认开启 gzip 解压。
pub fn fetch_now(config: &QWeatherConfig) -> Result<WeatherNow, String> {
    let token = make_jwt(config)?;
    let url = format!(
        "https://{}/v7/weather/now?location={}",
        config.host, config.location
    );
    let response = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| format!("天气请求失败: {e}"))?
        .into_string()
        .map_err(|e| format!("天气响应读取失败: {e}"))?;
    let json: serde_json::Value =
        serde_json::from_str(&response).map_err(|e| format!("天气 JSON 解析失败: {e}"))?;
    let now = json.get("now").ok_or_else(|| {
        format!("天气响应缺少 now 字段: {}", response.chars().take(160).collect::<String>())
    })?;
    let field = |k: &str| now.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    Ok(WeatherNow {
        temp: field("temp"),
        text: field("text"),
        wind_dir: field("windDir"),
        wind_scale: field("windScale"),
        humidity: field("humidity"),
        city: config.city.clone(),
        obs_time: field("obsTime"),
    })
}

/// 按和风规范生成 JWT：Header(alg/kid) + Payload(sub/iat/exp) + Ed25519 签名。
pub(crate) fn make_jwt(config: &QWeatherConfig) -> Result<String, String> {
    let pem = std::fs::read_to_string(&config.private_key)
        .map_err(|e| format!("读取私钥失败: {e}"))?;
    let keys = keypair_from_pem(&pem)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("系统时间异常: {e}"))?
        .as_secs() as i64;
    let iat = now - 30;
    let exp = iat + 900;
    let header = serde_json::json!({ "alg": "EdDSA", "kid": config.kid }).to_string();
    let payload = serde_json::json!({
        "sub": config.sub,
        "iat": iat,
        "exp": exp,
    })
    .to_string();
    let unsigned = format!("{}.{}", b64url(header.as_bytes()), b64url(payload.as_bytes()));
    let signature = keys.sk.sign(unsigned.as_bytes(), None);
    Ok(format!("{}.{}", unsigned, b64url(signature.as_ref())))
}

/// 兼容两种 PKCS#8 Ed25519 PEM：ed25519-compact 只收 48 字节 DER，
/// 而部分工具导出的 83 字节版本把 publicKey 也附在 seed 之后。
fn keypair_from_pem(pem: &str) -> Result<KeyPair, String> {
    if let Ok(kp) = KeyPair::from_pem(pem) {
        return Ok(kp);
    }
    let body = pem
        .split("-----BEGIN PRIVATE KEY-----")
        .nth(1)
        .and_then(|s| s.split("-----END PRIVATE KEY-----").next())
        .ok_or_else(|| "私钥 PEM 缺少 BEGIN/END 标记".to_string())?;
    let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    let der = STANDARD
        .decode(compact.as_bytes())
        .map_err(|e| format!("私钥 base64 解码失败: {e}"))?;
    // 定位 PKCS#8 的 OCTET STRING(32)：04 20，其后 32 字节即 seed。
    let seed_pos = der
        .windows(2)
        .position(|w| w == [0x04, 0x20])
        .ok_or_else(|| "私钥 DER 找不到 32 字节 seed".to_string())?;
    let raw = der
        .get(seed_pos + 2..seed_pos + 34)
        .ok_or_else(|| "私钥 DER seed 长度不足".to_string())?;
    let seed = Seed::from_slice(raw).map_err(|e| format!("Ed25519 seed 无效: {e}"))?;
    KeyPair::try_from_seed(seed).map_err(|e| format!("Ed25519 密钥对构造失败: {e}"))
}

fn b64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_has_no_padding() {
        assert_eq!(b64url(b"f"), "Zg");
        assert_eq!(b64url(&[0xff, 0xef]), "_-8");
    }

    #[test]
    fn short_temp_is_empty_when_no_data() {
        assert_eq!(WeatherNow::default().short_temp(), "");
        let mut w = WeatherNow::default();
        w.temp = "6".into();
        assert_eq!(w.short_temp(), "6°");
    }
}

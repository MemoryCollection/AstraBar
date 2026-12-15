//! 百度翻译开放平台：通用文本翻译 API（UI 无关）。
//!
//! 凭据只从 exe 同目录 `data/translate.json` 读取，绝不写入代码或入库。
//! 接口：`POST https://fanyi-api.baidu.com/api/trans/vip/translate`
//! 鉴权：`sign = md5(appid + q + salt + 密钥)`，q 在签名时用原文、发送前才 URL encode。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

const API_URL: &str = "https://fanyi-api.baidu.com/api/trans/vip/translate";
static SALT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// `data/translate.json`：名称 / APPID / 密钥 / API KEY 都在这里，代码里只有字段名。
/// 通用翻译用 appid + secret 做 sign 鉴权；api_key 字段保留给将来切回大模型接口。
#[derive(Clone, Debug, Default, Deserialize)]
pub struct TranslateConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub appid: String,
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub api_key: String,
}

impl TranslateConfig {
    /// 部署后读 exe 同目录，开发期回退源码根 data/。
    pub fn path() -> PathBuf {
        let deployed = crate::core::support::data_path("translate.json");
        if deployed.exists() {
            return deployed;
        }
        // core 的 CARGO_MANIFEST_DIR 就是仓库根（ui 层才需要 parent()）。
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("data")
            .join("translate.json")
    }

    pub fn load() -> Result<Self, String> {
        let path = Self::path();
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
        let cfg: Self = serde_json::from_str(&text)
            .map_err(|e| format!("{} 格式错误：{e}", path.display()))?;
        if cfg.appid.is_empty() || cfg.secret.is_empty() {
            return Err("翻译配置缺少 appid 或 secret".to_string());
        }
        Ok(cfg)
    }
}

/// 把一段文本翻成目标语言。`from` 可为 `auto`，`to` 不能是 `auto`。
/// 调用方按 **字节** 控制单块上限：通用翻译默认 6000 字节（约 2000 汉字）。
pub fn translate(text: &str, from: &str, to: &str, cfg: &TranslateConfig) -> Result<String, String> {
    if text.trim().is_empty() {
        return Ok(String::new());
    }
    let salt = next_salt();
    let sign = md5_hex(format!("{}{}{}{}", cfg.appid, text, salt, cfg.secret).as_bytes());
    let body = format!(
        "q={}&from={}&to={}&appid={}&salt={}&sign={}",
        url_encode(text),
        url_encode(from),
        url_encode(to),
        url_encode(&cfg.appid),
        url_encode(&salt),
        sign,
    );
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .build();
    let response = agent
        .post(API_URL)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .send_string(&body)
        .map_err(translate_http_error)?;
    let value: serde_json::Value = response
        .into_string()
        .map_err(|e| format!("读取翻译响应失败：{e}"))?
        .parse()
        .map_err(|e| format!("翻译响应不是合法 JSON：{e}"))?;
    parse_response(&value)
}

fn next_salt() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}{}", nanos, SALT_COUNTER.fetch_add(1, Ordering::Relaxed))
}

fn translate_http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, response) => {
            let detail = response.into_string().unwrap_or_default();
            if detail.is_empty() {
                format!("翻译服务返回 HTTP {code}")
            } else {
                format!("翻译服务返回 HTTP {code}：{detail}")
            }
        }
        ureq::Error::Transport(t) => format!("翻译网络错误：{t}"),
    }
}

/// 成功时按原顺序拼接所有 `trans_result[].dst`——百度会按换行/分句拆成多条，
/// 只取第一条会丢掉邮件正文的绝大部分；失败时把 error_code/error_msg 拼成可读提示。
fn parse_response(value: &serde_json::Value) -> Result<String, String> {
    if let Some(code) = value.get("error_code") {
        let code = code
            .as_str()
            .map(str::to_string)
            .or_else(|| code.as_u64().map(|n| n.to_string()));
        if let Some(code) = code {
            if code != "52000" {
                let msg = value
                    .get("error_msg")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                return Err(if msg.is_empty() {
                    format!("翻译失败（{code}）")
                } else {
                    format!("翻译失败（{code}）：{msg}")
                });
            }
        }
    }
    let parts: Vec<&str> = value
        .get("trans_result")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("dst").and_then(|v| v.as_str()))
                .collect()
        })
        .unwrap_or_default();
    if parts.is_empty() {
        return Err("翻译响应缺少 trans_result.dst".to_string());
    }
    Ok(parts.join("\n"))
}

/// 发送前的 URL encode：只保留 RFC 3986 unreserved 字符，其余字节全部 %XX。
fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &b in text.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

/// 内置 MD5（约 60 行）：只为 sign 鉴权，避免为一个 16 字节摘要多拉一个依赖。
fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut msg = input.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) = (
        0x67452301u32,
        0xefcdab89u32,
        0x98badcfeu32,
        0x10325476u32,
    );
    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            b = b.wrapping_add(
                a.wrapping_add(f)
                    .wrapping_add(K[i])
                    .wrapping_add(m[g])
                    .rotate_left(S[i]),
            );
            a = tmp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = String::with_capacity(32);
    // 摘要按小端字节序输出：直接格式化 u32 会把两个字节对调。
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            out.push_str(&format!("{byte:02x}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_standard_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"hello"), "5d41402abc4b2a76b9719d911017c592");
    }

    #[test]
    fn url_encode_keeps_unreserved_and_encodes_utf8() {
        assert_eq!(url_encode("a b-c_1.~"), "a%20b-c_1.~");
        assert_eq!(url_encode("你好"), "%E4%BD%A0%E5%A5%BD");
    }

    #[test]
    fn parses_multi_line_results_in_order() {
        let ok = serde_json::json!({
            "trans_result": [
                { "src": "first line", "dst": "第一行" },
                { "src": "second line", "dst": "第二行" },
                { "src": "third line", "dst": "第三行" }
            ]
        });
        assert_eq!(parse_response(&ok).unwrap(), "第一行\n第二行\n第三行");
    }

    #[test]
    fn parses_success_and_errors() {
        let ok = serde_json::json!({
            "from": "en", "to": "zh",
            "trans_result": [{ "src": "hello", "dst": "你好" }]
        });
        assert_eq!(parse_response(&ok).unwrap(), "你好");
        let err = serde_json::json!({ "error_code": "54001", "error_msg": "Invalid Sign" });
        assert!(parse_response(&err).unwrap_err().contains("54001"));
        let empty = serde_json::json!({ "error_code": "52000" });
        assert!(parse_response(&empty).is_err());
    }

    /// ASTRABAR_TRANSLATE_LIVE=1 时用真实 data/translate.json 验证通用翻译接口。
    #[test]
    fn live_general_translate_when_enabled() {
        if std::env::var_os("ASTRABAR_TRANSLATE_LIVE").is_none() {
            return;
        }
        // cargo test 的工作目录与运行时不同，允许手工探针显式指定配置路径。
        let cfg = if let Ok(path) = std::env::var("ASTRABAR_TRANSLATE_CONFIG") {
            let text = std::fs::read_to_string(&path).expect("指定配置文件必须可读取");
            serde_json::from_str(&text).expect("指定配置格式错误")
        } else {
            TranslateConfig::load().expect("data/translate.json 必须可读取")
        };
        let dst = translate("hello\nworld", "en", "zh", &cfg).expect("通用翻译请求失败");
        assert!(!dst.is_empty());
        assert!(dst.contains('\n'), "多行原文应返回多行译文: {dst:?}");
        eprintln!("通用翻译在线验证: hello/world -> {dst:?}");
    }
}

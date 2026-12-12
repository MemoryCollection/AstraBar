use super::*;

/// UI 线程持有的纯展示快照，不含网络句柄，可跨线程克隆投递。
#[derive(Clone, Default)]
pub struct WeatherSnapshot {
    pub city: String,
    pub text: String,
    pub temp: String,
    pub wind: String,
    pub humidity: String,
    /// 本地取数时刻 HH:MM。
    pub updated: String,
    pub hourly: Vec<Hourly>,
    pub daily: Vec<Daily>,
    /// 当前生效预警，按发布时间取最近 MAX_SNAPSHOT_WARNINGS 条。
    pub warnings: Vec<Warning>,
    pub error: String,
}

impl WeatherSnapshot {
    /// 胶囊一行只放天气与温度；失败时给短文案，不把长错误信息塞进胶囊。
    pub fn capsule_text(&self) -> String {
        if !self.text.is_empty() {
            let temp = self.temp.trim();
            if temp.is_empty() {
                self.text.clone()
            } else {
                format!("{} {}°", self.text, temp.trim_end_matches('°'))
            }
        } else if !self.error.is_empty() {
            "天气获取失败".to_string()
        } else {
            "天气获取中".to_string()
        }
    }

    /// 拿到过实况才显示「和风天气」署名，避免无配置时冒充数据源。
    pub fn has_data(&self) -> bool {
        !self.text.is_empty()
    }
}

/// 配置文件：exe 同目录 data/ 优先；cargo run 时 exe 在 target/，回退到源码根 data/。
pub fn config_path() -> PathBuf {
    let deployed = data_path("qweather.conf");
    if deployed.exists() {
        return deployed;
    }
    let dev = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("data")
        .join("qweather.conf");
    if dev.exists() {
        return dev;
    }
    deployed
}

/// 配置文件里的私钥路径是相对写法；统一改成配置文件同目录的绝对路径，
/// 这样开机自启（工作目录 System32）也能签 JWT。
pub fn load_config() -> Result<QWeatherConfig, String> {
    let path = config_path();
    let mut config = QWeatherConfig::load(&path).map_err(|e| format!("天气配置读取失败: {e}"))?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    config.private_key = dir.join("qweather-ed25519-private.pem");
    Ok(config)
}

/// 预警等级 → 图标方块底色（ARGB）。和风 severity 是 1~4，红色最高。
pub fn warning_accent(w: &Warning) -> u32 {
    match w.severity_rank() {
        4 => 0xFFE5484D, // 红色：特别严重
        3 => 0xFFFF8A3D, // 橙色：严重
        2 => 0xFFF5C542, // 黄色：较重
        1 => 0xFF6FA8DC, // 蓝色：一般
        _ => 0xFF9AA4B2,
    }
}

/// 把一条和风预警转成通用通知；同一预警用 title+pubTime 做去重键。
/// 横幅层只认 Notice，不依赖天气类型——邮箱等其他模块同样可以投递。
pub fn warning_notice(w: &Warning) -> Notice {
    let id = format!("weather:{}:{}", w.title, w.pub_time);
    // 标题用「类型 + 等级」短名，避开接口里带发布单位和时间戳的长标题。
    let short_title = if w.type_name.is_empty() {
        w.title.clone()
    } else if w.level.is_empty() {
        format!("{}预警", w.type_name)
    } else {
        format!("{}{}预警", w.type_name, w.level)
    };
    // 正文给发布正文摘要，控制长度避免溢出卡片。
    let mut notice = Notice::new(id, NoticeIcon::Warning, warning_accent(w), short_title);
    if !w.text.is_empty() {
        let text: String = w.text.chars().take(46).collect();
        notice = notice.line(text);
    }
    notice
        .footer("点击查看天气详情")
        .action(NoticeAction::Weather)
}

/// 从接口结果里挑最近 N 条预警（pub_time 字典序即时间序），供快照就地展示。
pub fn newest_warnings(mut warnings: Vec<Warning>) -> Vec<Warning> {
    warnings.sort_by(|a, b| b.pub_time.cmp(&a.pub_time));
    warnings.truncate(MAX_SNAPSHOT_WARNINGS);
    warnings
}

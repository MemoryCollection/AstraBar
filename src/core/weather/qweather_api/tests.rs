use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub fn civil_from_days_matches_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20454), (2026, 1, 1));
        assert_eq!(civil_from_days(20792), (2026, 12, 5));
    }

    #[test]
    pub fn date_at_uses_beijing_offset() {
        let today = date_at(0);
        let yesterday = date_at(-1);
        assert_eq!(today.len(), 8);
        assert!(today.bytes().all(|b| b.is_ascii_digit()));
        assert_ne!(today, yesterday);
    }

    #[test]
    pub fn urlencode_keeps_coord_comma() {
        assert_eq!(urlencode("116.41,39.92"), "116.41,39.92");
        assert_eq!(urlencode("a b"), "a%20b");
    }

    #[test]
    pub fn summary_mentions_failed_service() {
        let mut b = WeatherBundle::default();
        b.status.push(ApiStatus { name: "空气质量", ok: true, detail: "1 条".into() });
        b.status.push(ApiStatus { name: "天文", ok: false, detail: "HTTP 403".into() });
        let s = b.summary();
        assert!(s.contains("1/2"));
        assert!(s.contains("天文: HTTP 403"));
    }

    #[test]
    pub fn hourly_hour_extracts_clock() {
        let h = Hourly { time: "2026-12-05T17:00+08:00".into(), ..Default::default() };
        assert_eq!(h.hour(), "17:00");
    }

    #[test]
    pub fn parse_hourly_reads_curve_fields() {
        let value: Value = serde_json::from_str(
            r#"{"code":"200","hourly":[
                {"fxTime":"2026-12-09T12:00+08:00","temp":"6","text":"晴","pop":"10","precip":"0.0"},
                {"fxTime":"2026-12-09T13:00+08:00","temp":"7","pop":"0"},
                {"temp":"8"}
            ]}"#,
        )
        .unwrap();
        let hours = parse_hourly(&value);
        assert_eq!(hours.len(), 2, "缺 fxTime 的条目不进曲线");
        assert_eq!(hours[0].temp_value(), Some(6.0));
        assert_eq!(hours[0].pop_value(), 10.0);
        assert_eq!(hours[1].text, "");
    }

    #[test]
    pub fn parse_warnings_sorts_by_severity_and_keeps_fields() {
        let value: Value = serde_json::from_str(
            r#"{"code":"200","warning":[
                {"title":"蓝色大风预警","text":"大风","severity":"1","level":"蓝色","typeName":"大风","pubTime":"2026-12-09 10:00","startTime":"2026-12-09T10:00+08:00","endTime":"2026-12-09T18:00+08:00"},
                {"title":"道路结冰黄色预警","text":"路面结冰","severity":"2","level":"黄色","typeName":"道路结冰","pubTime":"2026-12-09 16:13"},
                {"title":""}
            ]}"#,
        )
        .unwrap();
        let list = parse_warnings(&value);
        assert_eq!(list.len(), 2, "缺标题的条目不进横幅");
        assert_eq!(list[0].level, "黄色", "严重程度高的排在最前");
        assert_eq!(list[0].text, "路面结冰");
        assert_eq!(list[0].pub_time, "2026-12-09 16:13");
        assert_eq!(list[0].time_range(), "", "缺生效时段时不编造占位符");
        assert_eq!(list[1].time_range(), "2026-12-09 10:00 至 2026-12-09 18:00");
        assert_eq!(list[1].severity_rank(), 1);
    }

    #[test]
    pub fn config_roundtrip_keeps_new_fields() {
        let dir = std::env::temp_dir().join(format!("luminabar-qw-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let conf = dir.join("qweather.conf");
        let cfg = QWeatherConfig {
            kid: "K".into(),
            sub: "S".into(),
            host: "h.re.qweatherapi.com".into(),
            location: "101010100".into(),
            city: "北京".into(),
            private_key: dir.join("priv.pem"),
            public_key: dir.join("pub.pem"),
            lat: "39.92".into(),
            lon: "116.41".into(),
        };
        cfg.save(&conf).unwrap();
        let got = QWeatherConfig::load(&conf).unwrap();
        assert_eq!(got.kid, "K");
        assert_eq!(got.lat, "39.92");
        assert_eq!(got.lon, "116.41");
        assert_eq!(got.public_key, dir.join("pub.pem"));
    }

    /// 真机/真凭据验证：默认跳过；`ASTRABAR_QW_LIVE=1` 时读仓库 data/qweather.conf 请求全部接口。
    #[test]
    pub fn live_fetch_all_when_enabled() {
        if std::env::var_os("ASTRABAR_QW_LIVE").is_none() {
            return;
        }
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/qweather.conf");
        let cfg = QWeatherConfig::load(&path).expect("data/qweather.conf 必须可读取");
        let bundle = fetch_all(&cfg).expect("实时天气请求失败");
        assert!(!bundle.now.temp.is_empty(), "实时温度不应为空");
        assert!(!bundle.hourly.is_empty(), "逐小时预报不应为空");
        let report = format!(
            "now={}° {} hourlies={} minutely={} air={} history={} warnings={} indices={} astro={}\n{}\n",
            bundle.now.temp,
            bundle.now.text,
            bundle.hourly.len(),
            bundle.minutely.wet.len(),
            bundle.air.is_some(),
            bundle.history.is_some(),
            bundle.warnings.len(),
            bundle.indices.len(),
            bundle.astronomy.is_some(),
            bundle.summary(),
        );
        std::fs::write("target/qweather-live.txt", report).unwrap();
    }

    /// 真凭据验证独立逐时接口；默认跳过。
    #[test]
    pub fn live_fetch_hourly_when_enabled() {
        if std::env::var_os("ASTRABAR_QW_LIVE").is_none() {
            return;
        }
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/qweather.conf");
        let cfg = QWeatherConfig::load(&path).expect("data/qweather.conf 必须可读取");
        let hours = fetch_hourly(&cfg).expect("逐时预报请求失败");
        assert!(!hours.is_empty(), "逐时预报不应为空");
        assert!(hours.iter().any(|h| h.temp_value().is_some()), "应有可用于曲线的温度");
        std::fs::write(
            "target/qweather-hourly-live.txt",
            format!("{:#?}\n", hours.iter().take(12).collect::<Vec<_>>()),
        )
        .unwrap();
    }

    /// 真凭据验证独立预警接口；默认跳过。
    #[test]
    pub fn live_fetch_warnings_when_enabled() {
        if std::env::var_os("ASTRABAR_QW_LIVE").is_none() {
            return;
        }
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/qweather.conf");
        let cfg = QWeatherConfig::load(&path).expect("data/qweather.conf 必须可读取");
        let warnings = fetch_warnings(&cfg).expect("预警请求失败");
        // 当前北京可能有也可能没有生效预警，不强制非空，只校验解析出的字段自洽。
        let report = format!(
            "warnings={}\n{:#?}\n",
            warnings.len(),
            warnings.iter().collect::<Vec<_>>()
        );
        std::fs::write("target/qweather-warnings-live.txt", report).unwrap();
        for w in &warnings {
            assert!(!w.title.is_empty(), "预警标题不能为空");
            assert!(w.severity_rank() <= 4, "严重程度应在 1~4");
        }
    }

    #[test]
    pub fn city_lookup_parses_id_name_and_coordinates() {
        let value: Value = serde_json::from_str(
            r#"{"code":"200","location":[
                {"id":"101010100","name":"北京","adm1":"中国","adm2":"北京","lat":"39.9042","lon":"116.4074"},
                {"id":"101010300","name":"朝阳","adm1":"中国","adm2":"北京","lat":"39.9219","lon":"116.4435"},
                {"name":"缺 ID","lat":"1","lon":"2"}
            ]}"#,
        )
        .unwrap();
        let cities = parse_cities(&value);
        assert_eq!(cities.len(), 2, "缺 LocationID 的结果要过滤掉");
        assert_eq!(cities[0].id, "101010100");
        assert_eq!(cities[0].label(), "北京");
        assert_eq!(cities[1].label(), "北京 · 朝阳");
        assert_eq!(cities[0].lat, "39.9042");
        assert_eq!(cities[0].lon, "116.4074");
    }

    #[test]
    pub fn generated_keypair_is_loadable() {
        use ed25519_compact::KeyPair;
        let dir = std::env::temp_dir().join(format!("luminabar-qw-key-{}", std::process::id()));
        let (sk, pk) = crate::core::weather::qweather::generate_keypair(dir.join("p.pem"), dir.join("pub.pem")).unwrap();
        let private = std::fs::read_to_string(sk).unwrap();
        let public = std::fs::read_to_string(pk).unwrap();
        assert!(private.starts_with("-----BEGIN PRIVATE KEY-----"));
        assert!(public.starts_with("-----BEGIN PUBLIC KEY-----"));
        assert!(!private.contains("BEGIN PUBLIC KEY"));
        assert_eq!(KeyPair::from_pem(&private).unwrap().pk.to_pem(), public);
    }
}

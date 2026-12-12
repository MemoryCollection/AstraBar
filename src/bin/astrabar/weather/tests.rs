use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub fn capsule_text_is_short_and_sources_honest() {
        let mut snap = WeatherSnapshot::default();
        assert_eq!(snap.capsule_text(), "天气获取中");
        assert!(!snap.has_data());

        snap.text = "晴".into();
        snap.temp = "5".into();
        assert_eq!(snap.capsule_text(), "晴 5°");
        assert!(snap.has_data());

        snap.text.clear();
        snap.error = "请求失败".into();
        assert_eq!(snap.capsule_text(), "天气获取失败");
        assert!(!snap.has_data());
    }

    #[test]
    pub fn expanded_height_follows_scale() {
        // 479 详情内容 + 60 预警条预留 = 539。
        assert_eq!(expanded_height(1.0), 539);
        assert_eq!(expanded_height(1.25), 674);
    }

    #[test]
    pub fn snapshot_keeps_only_three_newest_warnings() {
        let mk = |t: &str| Warning { title: t.into(), pub_time: t.into(), ..Default::default() };
        let picked = newest_warnings(vec![
            mk("2026-12-09 10:00"),
            mk("2026-12-09 16:00"),
            mk("2026-12-09 12:00"),
            mk("2026-12-09 14:00"),
        ]);
        let times: Vec<&str> = picked.iter().map(|w| w.pub_time.as_str()).collect();
        assert_eq!(times, vec!["2026-12-09 16:00", "2026-12-09 14:00", "2026-12-09 12:00"]);
    }

    #[test]
    pub fn warning_band_reserves_space_and_grows_when_open() {
        let warnings: Vec<Warning> = Vec::new();
        assert_eq!(warning_band_h(&warnings, false), 60.0);
        assert_eq!(warning_band_h(&warnings, true), 60.0);

        let one = vec![Warning { text: " x".into(), ..Default::default() }];
        assert_eq!(warning_band_h(&one, false), 60.0);
        assert_eq!(warning_band_extra(&one, false), 0.0);
        // 即使只有一条，展开全文也要比收起态高，按钮点击才有可见效果。
        assert!(warning_band_h(&one, true) > warning_band_h(&one, false));
        assert!(warning_band_extra(&one, true) > 0.0);

        let three = vec![Warning::default(), Warning::default(), Warning::default()];
        // 展开 3 条时高度明显增长，超过收起态。
        assert!(warning_band_h(&three, true) > warning_band_h(&one, true));
        assert_eq!(warning_band_extra(&three, false), 0.0);
    }

    #[test]
    pub fn hit_warning_band_matches_geometry() {
        let one = vec![Warning::default()];
        // 预警条挪到展开区最下方：y0=44、s=1 时顶端 44+479=523，收起条高 60 → [523, 583]。
        assert!(hit_warning_band(260.0, 540.0, 520.0, 44.0, 1.0, 0.0, &one, false));
        assert!(!hit_warning_band(260.0, 60.0, 520.0, 44.0, 1.0, 0.0, &one, false));
        // 滚动后命中区跟着上移。
        assert!(hit_warning_band(260.0, 500.0, 520.0, 44.0, 1.0, 40.0, &one, false));
        assert!(!hit_warning_band(260.0, 500.0, 520.0, 44.0, 1.0, 0.0, &one, false));
        // 没有预警时整条都不吃点击。
        assert!(!hit_warning_band(260.0, 540.0, 520.0, 44.0, 1.0, 0.0, &[], false));
    }

    #[test]
    pub fn warning_notice_dedupes_on_title_and_pubtime() {
        let w = Warning {
            title: "道路结冰黄色预警".into(),
            text: "预计凌晨至上午出现小雪，部分地区路面结冰。".into(),
            severity: "2".into(),
            pub_time: "2026-12-09 16:13".into(),
            ..Default::default()
        };
        let n = warning_notice(&w);
        assert_eq!(n.id, "weather:道路结冰黄色预警:2026-12-09 16:13");
        assert_eq!(n.icon, NoticeIcon::Warning);
        assert!(n.title.contains("道路结冰"));
        assert!(!n.lines.is_empty());
        assert_eq!(n.accent, warning_accent(&w));

        // 同一预警再次取数得到同样的 id，横幅层据此去重。
        assert_eq!(warning_notice(&w).id, n.id);
    }

    #[test]
    pub fn day_rows_cover_every_parsed_daily_field() {
        let day = Daily {
            date: "2026-12-09".into(),
            text_day: "晴".into(),
            text_night: "多云".into(),
            temp_max: "8".into(),
            temp_min: "-1".into(),
            wind_dir: "北风".into(),
            wind_scale: "3".into(),
            wind_dir_night: "南风".into(),
            wind_scale_night: "2".into(),
            humidity: "68".into(),
            precip: "0.0".into(),
            pop: "10".into(),
            pressure: "1020".into(),
            vis: "20".into(),
            cloud: "20".into(),
            uv_index: "3".into(),
            sunrise: "07:21".into(),
            sunset: "16:53".into(),
            moonrise: "12:30".into(),
            moonset: "23:15".into(),
            moon_phase: "蛾眉月".into(),
        };
        let rows = day_rows(&day);
        assert_eq!(rows.len(), 17, "日期画在卡头，其余 17 项逐行铺开");
        let values: Vec<&str> = rows.iter().map(|(_, v)| v.as_str()).collect();
        for field in [
            "晴", "多云", "-1~8°", "07:21", "16:53", "12:30", "23:15", "蛾眉月",
            "北风3级", "南风2级", "68%", "0.0mm", "10%", "1020hPa", "20km", "20%", "3",
        ] {
            assert!(values.contains(&field), "缺少字段 {field}");
        }
        assert_eq!(day_rows(&Daily::default())[0].1, "—", "空值不显示孤立单位");
    }
}

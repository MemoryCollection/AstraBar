//! 农历/节气/节日等信息封装。
//!
//! 全部由 lunar-rs 本地天文算法算出，不依赖飞书或任何网络接口。
//! 一次算出整天的所有维度，供月历格子（短标签）和选中日详情栏（完整信息）复用。

use chrono::{Datelike, NaiveDate};
use lunar_rs::{holiday_util, Solar};

/// 某一天的全部历法信息。
#[derive(Clone, Debug, Default)]
pub struct DayInfo {
    /// 月历格子短标签：初一显示月份（如「正月」），其余显示农历日（如「初九」）。
    pub badge: String,
    /// 农历全称（含干支年），如「丙午年正月初九」。
    pub lunar_full: String,
    /// 当天节气（仅当天，非所在节气）；为空表示今天不是节气日。
    pub solar_term: String,
    /// 节日（农历节日 + 公历节日 + 法定假日），可多条。
    pub festivals: Vec<String>,
    /// 调休/法定假日标记，如「劳动节」「调休上班」。
    pub holiday: String,
    /// 日历角标：休（法定假日/周末）、班（调休上班）、空（普通工作日）。
    pub day_type: String,
    /// 宜。
    pub yi: Vec<String>,
    /// 忌。
    pub ji: Vec<String>,
    /// 数九，如「一九第3天」；非数九期为空。
    pub shu_jiu: String,
    /// 三伏，如「初伏第2天」；非三伏期为空。
    pub fu: String,
    /// 七十二候，如「立春 东风解冻」。
    pub hou: String,
}

/// 计算某一天的全部历法信息；日期非法时返回全空结构。
pub fn day_info(d: NaiveDate) -> DayInfo {
    let solar = match Solar::from_ymd(d.year(), d.month() as i32, d.day() as i32) {
        Ok(s) => s,
        Err(_) => return DayInfo::default(),
    };
    let l = solar.lunar();

    let lunar_day = l.day_in_chinese().to_string();
    // month_in_chinese 返回单字（正/二/…/冬/腊），补「月」更符合习惯。
    let month_raw = l.month_in_chinese();
    let lunar_month = if month_raw.starts_with("闰") {
        format!("{month_raw}月")
    } else {
        format!("{month_raw}月")
    };
    let lunar_text = format!("{lunar_month}{lunar_day}");
    // 初一显示月份名（正月/闰四月），更符合日历习惯。
    let badge = if l.day() == 1 {
        lunar_month.clone()
    } else {
        lunar_day
    };

    // 节日：农历节日 + 公历节日 + 法定假日。
    let mut festivals: Vec<String> = Vec::new();
    for f in l.festivals() {
        push_unique(&mut festivals, f);
    }
    for f in solar.festivals() {
        push_unique(&mut festivals, f);
    }
    let mut holiday = String::new();
    let mut day_type = String::new();
    if let Some(h) = holiday_util::get_holiday_by_ymd(d.year(), d.month() as i32, d.day() as i32) {
        let name = h.name().to_string();
        if h.is_work() {
            holiday = format!("{name} · 调休上班");
            day_type = "班".to_string();
        } else {
            holiday = name.clone();
            day_type = "休".to_string();
        }
        push_unique(&mut festivals, &holiday);
    }
    // 法定假日数据未覆盖的周末也标「休」。
    if day_type.is_empty()
        && matches!(d.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun)
    {
        day_type = "休".to_string();
    }

    DayInfo {
        badge,
        lunar_full: format!("{}年{}", l.year_in_gan_zhi(), lunar_text),
        solar_term: l.jie_qi().to_string(),
        festivals,
        holiday,
        day_type,
        yi: l.day_yi().into_iter().map(str::to_string).collect(),
        ji: l.day_ji().into_iter().map(str::to_string).collect(),
        shu_jiu: solar
            .get_nine_day()
            .map(|n| n.name().to_string())
            .unwrap_or_default(),
        fu: solar
            .get_dog_day()
            .map(|f| f.name().to_string())
            .unwrap_or_default(),
        hou: l.hou(),
    }
}

fn push_unique(v: &mut Vec<String>, s: &str) {
    if !s.is_empty() && !v.iter().any(|x| x == s) {
        v.push(s.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_info_2026_spring_festival() {
        // 2026-02-17 农历正月初一，春节。
        let info = day_info(NaiveDate::from_ymd_opt(2026, 2, 17).unwrap());
        assert_eq!(info.lunar_full, "丙午年正月初一");
        assert_eq!(info.badge, "正月");
        assert!(info.festivals.iter().any(|f| f.contains("春节")), "festivals={:?}", info.festivals);
        assert!(!info.yi.is_empty(), "宜不应为空");
        assert!(!info.ji.is_empty(), "忌不应为空");
        assert!(!info.hou.is_empty());
    }

    #[test]
    fn day_info_solar_term_and_holiday() {
        // 2026-04-05 清明节（当天为节气）。
        let info = day_info(NaiveDate::from_ymd_opt(2026, 4, 5).unwrap());
        assert_eq!(info.solar_term, "清明", "term={}", info.solar_term);
        assert!(!info.holiday.is_empty(), "清明节应有法定假日标记");
        assert!(info.badge.len() <= 6);
    }

    #[test]
    fn day_type_rest_and_work() {
        // 2026-10-10 周六是国庆调休上班日 → 班。
        let work = day_info(NaiveDate::from_ymd_opt(2026, 10, 10).unwrap());
        assert_eq!(work.day_type, "班", "holiday={}", work.holiday);
        // 2026-10-01 国庆法定假日 → 休。
        let rest = day_info(NaiveDate::from_ymd_opt(2026, 10, 1).unwrap());
        assert_eq!(rest.day_type, "休", "holiday={}", rest.holiday);
        // 2026-12-12 普通周六（无调休数据）→ 休。
        let weekend = day_info(NaiveDate::from_ymd_opt(2026, 12, 12).unwrap());
        assert_eq!(weekend.day_type, "休");
        // 2026-12-10 普通工作日 → 空。
        let plain = day_info(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap());
        assert_eq!(plain.day_type, "");
    }

    #[test]
    fn day_info_dump_today() {
        // 打印一天的全部维度，便于人工核对（cargo test -- --nocapture）。
        let info = day_info(NaiveDate::from_ymd_opt(2026, 12, 13).unwrap());
        println!("badge={} full={} term={} festivals={:?} holiday={}",
            info.badge, info.lunar_full, info.solar_term, info.festivals, info.holiday);
        println!("shujiu={} fu={}", info.shu_jiu, info.fu);
        println!("yi={:?} ji={:?}", info.yi, info.ji);
        println!("hou={}", info.hou);
        assert!(!info.lunar_full.is_empty());
    }
}

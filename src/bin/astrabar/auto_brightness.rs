//! 自动亮度：工作时间内按固定时间曲线调节内屏，用户手动改动优先。
//! 曲线只在 9:00–19:00 生效并保留 75% 下限；窗口外不碰亮度。

use std::time::{Duration, Instant};

use astrabar::core::system::brightness;
use chrono::{Local, Timelike};

/// 采样间隔：曲线最陡段每小时约 8%，一分钟一次足够平滑。
const TICK_SECS: u64 = 60;
/// 调度器注册用的周期。
pub const TICK_INTERVAL: Duration = Duration::from_secs(TICK_SECS);
/// 进入工作窗口后从当前亮度爬到曲线目标的过渡时长。
const RAMP_SECS: u64 = 30 * 60;
/// 检测到亮度被别处改动后暂停接管的时长。
const MANUAL_PAUSE_SECS: u64 = 30 * 60;
/// 连续写入失败后的退避时长，避免反复打 WMI。
const FAIL_PAUSE_SECS: u64 = 10 * 60;
/// 当前值与上次写入值差到这个幅度，认为用户/系统手动改了亮度。
pub const MANUAL_DELTA: u8 = 5;
/// 曲线下限：任何时刻都不低于它。
pub const FLOOR: u8 = 75;

/// 时间曲线锚点（分钟数, 百分比）。锚点之间线性插值。
const ANCHORS: &[(u32, u8)] = &[
    (9 * 60, 82),
    (10 * 60, 90),
    (11 * 60, 95),
    (12 * 60, 100),
    (14 * 60, 100),
    (15 * 60, 95),
    (16 * 60, 92),
    (17 * 60, 88),
    (18 * 60, 82),
    (19 * 60, 75),
];

/// 给定当天分钟数返回目标亮度；窗口外返回 None（不接管）。
pub fn curve_target(minute_of_day: u32) -> Option<u8> {
    let first = ANCHORS.first()?;
    let last = ANCHORS.last()?;
    if minute_of_day < first.0 || minute_of_day > last.0 {
        return None;
    }
    for pair in ANCHORS.windows(2) {
        let (m0, v0) = pair[0];
        let (m1, v1) = pair[1];
        if minute_of_day >= m0 && minute_of_day <= m1 {
            let t = (minute_of_day - m0) as f32 / (m1 - m0) as f32;
            let value = v0 as f32 + (v1 as f32 - v0 as f32) * t;
            return Some((value.round() as u8).max(FLOOR).min(100));
        }
    }
    Some(last.1)
}

/// 进入工作窗口时的过渡：从 from 线性爬到 target，最多用满 RAMP_SECS。
/// 当前值已经高于目标时直接落回目标，不做向上过渡。
pub fn ramp_value(from: u8, target: u8, elapsed_secs: u64) -> u8 {
    if from >= target {
        return target;
    }
    if elapsed_secs >= RAMP_SECS {
        return target;
    }
    let span = (target - from) as u64;
    let step = ((span * elapsed_secs.min(RAMP_SECS)) / RAMP_SECS).max(1) as u8;
    from.saturating_add(step).min(target)
}

/// 当前值与最后一次自动写入值偏离过大，说明亮度被用户或系统改过。
pub fn is_manual_change(current: u8, last_written: u8) -> bool {
    current.abs_diff(last_written) >= MANUAL_DELTA
}

/// 自动亮度的运行状态；由统一调度器每 60 秒调一次 tick。
pub struct Runner {
    was_outside: bool,
    ramp: Option<(Instant, u8)>,
    last_written: Option<u8>,
    paused_until: Option<Instant>,
    fail_streak: u32,
}

impl Runner {
    pub fn new() -> Self {
        Self {
            was_outside: true,
            ramp: None,
            last_written: None,
            paused_until: None,
            fail_streak: 0,
        }
    }

    pub fn tick(&mut self) {
        let now_local = Local::now();
        let minute = now_local.hour() * 60 + now_local.minute();
        let target = curve_target(minute);
        if !crate::settings::load_auto_brightness() || target.is_none() {
            self.was_outside = true;
            self.ramp = None;
            self.last_written = None;
            self.paused_until = None;
            self.fail_streak = 0;
            return;
        }

        let now = Instant::now();
        if let Some(until) = self.paused_until {
            if now < until {
                return;
            }
            self.paused_until = None;
        }

        let state = brightness::get_brightness();
        if !state.available {
            return;
        }
        let current = state.percent;
        if let Some(last) = self.last_written {
            if is_manual_change(current, last) {
                self.paused_until = Some(now + Duration::from_secs(MANUAL_PAUSE_SECS));
                self.last_written = None;
                self.ramp = None;
                return;
            }
        }

        if self.was_outside {
            self.ramp = Some((now, current));
            self.was_outside = false;
        }
        let target = target.unwrap_or(FLOOR);
        let desired = match self.ramp {
            Some((start, from)) if now.duration_since(start).as_secs() < RAMP_SECS => {
                ramp_value(from, target, now.duration_since(start).as_secs())
            }
            _ => {
                self.ramp = None;
                target
            }
        };
        if desired == current {
            return;
        }

        if brightness::set_brightness(desired) {
            self.last_written = Some(desired);
            self.fail_streak = 0;
        } else {
            self.fail_streak += 1;
            if self.fail_streak >= 2 {
                self.paused_until = Some(now + Duration::from_secs(FAIL_PAUSE_SECS));
                self.fail_streak = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_stays_inside_work_window_with_floor() {
        assert_eq!(curve_target(8 * 60), None);
        assert_eq!(curve_target(9 * 60), Some(82));
        assert_eq!(curve_target(9 * 60 + 30), Some(86));
        assert_eq!(curve_target(10 * 60), Some(90));
        assert_eq!(curve_target(12 * 60), Some(100));
        assert_eq!(curve_target(14 * 60), Some(100));
        assert_eq!(curve_target(17 * 60), Some(88));
        assert_eq!(curve_target(19 * 60), Some(75));
        assert_eq!(curve_target(19 * 60 + 1), None);
        for minute in (9 * 60)..=(19 * 60) {
            let value = curve_target(minute).expect("窗口内应有目标");
            assert!((FLOOR..=100).contains(&value));
        }
    }

    #[test]
    fn ramp_never_exceeds_target() {
        assert_eq!(ramp_value(40, 82, 0), 41);
        assert_eq!(ramp_value(40, 82, RAMP_SECS / 2), 61);
        assert_eq!(ramp_value(40, 82, RAMP_SECS), 82);
        assert_eq!(ramp_value(100, 82, 0), 82);
    }

    #[test]
    fn manual_change_uses_five_percent_deadzone() {
        assert!(!is_manual_change(80, 82));
        assert!(!is_manual_change(82, 78));
        assert!(is_manual_change(75, 82));
        assert!(is_manual_change(90, 82));
    }
}

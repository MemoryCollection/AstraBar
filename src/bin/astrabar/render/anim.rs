//! 统一的动画进度 / 缓动抽象。
//!
//! 胶囊、横幅、Dock 共用这里的 `AnimState` / `ease_out_cubic` /
//! `phase_progress`：进度线性、缓动 ease-out cubic。

use std::time::{Duration, Instant};

/// 一段有固定时长的动画。重启时从「当前时刻」重新计时，中途切换不跳变。
#[derive(Clone, Copy, Debug)]
pub struct AnimState {
    start: Instant,
    duration: Duration,
}

impl AnimState {
    pub fn new(duration: Duration) -> Self {
        Self { start: Instant::now(), duration }
    }

    /// 从当前时刻重新开始；起点由调用方先把 from_* 设成当前值。
    pub fn restart(&mut self) {
        self.start = Instant::now();
    }

    /// 归一化进度，钳到 [0,1]。
    pub fn progress(&self, now: Instant) -> f32 {
        phase_progress(now, self.start, self.duration)
    }

    pub fn done(&self, now: Instant) -> bool {
        self.progress(now) >= 1.0
    }

    pub fn duration(&self) -> Duration {
        self.duration
    }
}

/// 任意阶段的归一化进度（滑入、停留、淡出都复用）。
pub fn phase_progress(now: Instant, start: Instant, duration: Duration) -> f32 {
    if duration.is_zero() {
        return 1.0;
    }
    let elapsed = now.saturating_duration_since(start).as_secs_f32();
    (elapsed / duration.as_secs_f32()).clamp(0.0, 1.0)
}

/// ease-out cubic：起步快、收尾稳。
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubic_matches_legacy_formula() {
        for x in [0.0f32, 0.13, 0.5, 0.87, 1.0] {
            let legacy = 1.0 - (1.0 - x).powi(3);
            assert!((ease_out_cubic(x) - legacy).abs() < 1e-6);
        }
    }

    #[test]
    fn phase_progress_clamps_and_handles_zero_duration() {
        let now = Instant::now();
        assert_eq!(phase_progress(now, now, Duration::from_millis(100)), 0.0);
        assert_eq!(
            phase_progress(now + Duration::from_millis(500), now, Duration::from_millis(100)),
            1.0
        );
        assert_eq!(phase_progress(now, now, Duration::ZERO), 1.0);
    }
}

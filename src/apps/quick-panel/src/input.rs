//! 命中测试：只做几何判断，不改状态。绘制与点击共用 Layout，天然对齐。

use crate::layout::{self, Layout, Rect};
use crate::state::{Hit, PanelState};

/// 亮度/音量统一按 5% 一档，拖拽与点击共用。
pub const SLIDER_STEP: u8 = 5;

fn padded(r: Rect, p: f32) -> Rect {
    Rect::new(r.x - p, r.y - p, r.w + p * 2.0, r.h + p * 2.0)
}

pub fn hit_test(l: &Layout, st: &PanelState, x: f32, y: f32) -> Hit {
    if l.close.contains(x, y) {
        return Hit::Close;
    }
    if l.mute.contains(x, y) {
        return Hit::Mute;
    }
    if l.refresh.contains(x, y) {
        return Hit::WifiRefresh;
    }
    for (i, seg) in l.seg.iter().enumerate() {
        if seg.contains(x, y) {
            return Hit::PowerMode(i);
        }
    }
    if st.password_for.is_some() {
        if l.pwd_input.contains(x, y) {
            return Hit::PasswordInput;
        }
        if l.connect.contains(x, y) {
            return Hit::Connect;
        }
        if l.cancel.contains(x, y) {
            return Hit::CancelPassword;
        }
    }
    let bright = layout::slider_travel(l.bright_track, l.scale);
    let volume = layout::slider_travel(l.vol_track, l.scale);
    if padded(bright, 9.0 * l.scale).contains(x, y) {
        return Hit::BrightnessSlider;
    }
    if padded(volume, 9.0 * l.scale).contains(x, y) {
        return Hit::VolumeSlider;
    }

    let viewport = l.active_list(st.password_for.is_some());
    let bar = l.active_scrollbar(st.password_for.is_some());
    let max = st.max_scroll(l.row_h, viewport.h);
    if max > 0.0 && padded(bar, 4.0 * l.scale).contains(x, y) {
        return Hit::Scrollbar((y - bar.y) / bar.h);
    }
    if viewport.contains(x, y) {
        let step = l.row_h + l.row_gap;
        let i = ((y - viewport.y + st.scroll) / step).floor() as isize;
        if i >= 0 {
            let row_y = viewport.y + i as f32 * step - st.scroll;
            if y >= row_y && y < row_y + l.row_h {
                return Hit::Network(i as usize);
            }
        }
    }
    Hit::None
}

/// 把鼠标位置换算为按 5% 对齐的百分比（0~100）。
pub fn slider_percent(track: Rect, scale: f32, x: f32) -> u8 {
    let travel = layout::slider_travel(track, scale);
    let raw = ((x - travel.x) / travel.w.max(1.0)).clamp(0.0, 1.0) * 100.0;
    ((raw / SLIDER_STEP as f32).round() as u8 * SLIDER_STEP).min(100)
}

/// 点滚动条某处后对应的滚动偏移，扣掉滑块自身高度让拇指中心落在点击点。
pub fn scroll_from_fraction(l: &Layout, st: &PanelState, fraction: f32) -> f32 {
    let bar = l.active_scrollbar(st.password_for.is_some());
    let viewport = l.active_list(st.password_for.is_some());
    let max = st.max_scroll(l.row_h, viewport.h);
    let thumb_h = (bar.h * viewport.h / (viewport.h + max)).max(24.0 * l.scale);
    let travel = (bar.h - thumb_h).max(1.0);
    ((fraction * bar.h - thumb_h / 2.0) / travel * max).clamp(0.0, max)
}

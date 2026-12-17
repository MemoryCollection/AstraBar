//! 面板几何：96 DPI 设计像素 -> 当前 DPI 物理像素的唯一来源。
//! 绘制与命中测试都读这里，改一处即可，不会出现「画在这、点在别处」。

/// 设计尺寸（逻辑像素，96 DPI）。
const W: f32 = 400.0;
const H: f32 = 520.0;
const PAD: f32 = 16.0;
const CARD_GAP: f32 = 10.0;
const CARD_H: f32 = 84.0;
const ROW_H: f32 = 34.0;
const ROW_GAP: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// 滑块拇指半径（设计像素）。轨道两端收进这个距离，满值时拇指才不会越出卡片。
pub fn slider_thumb_radius(scale: f32) -> f32 {
    7.0 * scale
}

/// 滑块中心的实际行程；Layout 里保存的是包含拇指余量的外层轨道。
pub fn slider_travel(track: Rect, scale: f32) -> Rect {
    let r = slider_thumb_radius(scale);
    Rect::new(track.x + r, track.y, (track.w - 2.0 * r).max(1.0), track.h)
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub scale: f32,
    pub width: i32,
    pub height: i32,
    pub panel: Rect,
    pub title: Rect,
    pub sub: Rect,
    pub close: Rect,
    pub bright_card: Rect,
    pub bright_head: Rect,
    pub bright_track: Rect,
    pub vol_card: Rect,
    pub vol_head: Rect,
    pub mute: Rect,
    pub vol_track: Rect,
    pub power_card: Rect,
    pub power_head: Rect,
    pub seg: [Rect; 3],
    pub wifi_card: Rect,
    pub wifi_head: Rect,
    pub refresh: Rect,
    pub list: Rect,
    pub list_with_pwd: Rect,
    pub scrollbar: Rect,
    pub pwd_box: Rect,
    pub pwd_label: Rect,
    pub pwd_input: Rect,
    pub connect: Rect,
    pub cancel: Rect,
    pub footer: Rect,
    pub row_h: f32,
    pub row_gap: f32,
}

impl Layout {
    pub fn new(scale: f32) -> Self {
        let s = |v: f32| v * scale;
        let r = |x: f32, y: f32, w: f32, h: f32| Rect::new(s(x), s(y), s(w), s(h));
        let col_w = (W - PAD * 2.0 - CARD_GAP) / 2.0;
        let right_x = PAD + col_w + CARD_GAP;
        let inner_w = W - PAD * 2.0 - 20.0;
        let list_x = PAD + 10.0;
        let list_w = W - PAD * 2.0 - 20.0 - 8.0;

        // 三档电源按钮：整行等分，中间留 6px 缝。
        let seg_w = (inner_w - 12.0) / 3.0;
        let seg_y = 142.0 + 36.0;
        let seg = [
            r(PAD + 10.0, seg_y, seg_w, 36.0),
            r(PAD + 10.0 + seg_w + 6.0, seg_y, seg_w, 36.0),
            r(PAD + 10.0 + (seg_w + 6.0) * 2.0, seg_y, seg_w, 36.0),
        ];

        let list = r(list_x, 276.0, list_w, 202.0);
        Self {
            scale,
            width: (W * scale).round() as i32,
            height: (H * scale).round() as i32,
            panel: r(0.0, 0.0, W, H),
            title: r(PAD, 13.0, 200.0, 24.0),
            sub: r(296.0, 15.0, 62.0, 20.0),
            close: r(W - PAD - 26.0, 12.0, 26.0, 26.0),
            bright_card: r(PAD, 48.0, col_w, CARD_H),
            bright_head: r(PAD + 10.0, 56.0, inner_w / 2.0 - 10.0, 20.0),
            bright_track: r(PAD + 10.0, 96.0, inner_w / 2.0 - 10.0, 6.0),
            vol_card: r(right_x, 48.0, col_w, CARD_H),
            vol_head: r(right_x + 10.0, 56.0, inner_w / 2.0 - 10.0, 20.0),
            mute: r(right_x + 10.0, 55.0, 20.0, 22.0),
            vol_track: r(right_x + 10.0, 96.0, inner_w / 2.0 - 10.0, 6.0),
            power_card: r(PAD, 142.0, W - PAD * 2.0, CARD_H),
            power_head: r(PAD + 10.0, 150.0, inner_w, 18.0),
            seg,
            wifi_card: r(PAD, 236.0, W - PAD * 2.0, 252.0),
            wifi_head: r(PAD + 10.0, 244.0, inner_w, 24.0),
            refresh: r(W - PAD - 10.0 - 22.0, 245.0, 22.0, 22.0),
            scrollbar: r(W - PAD - 10.0 - 6.0, 276.0, 6.0, 202.0),
            list,
            list_with_pwd: r(list_x, 352.0, list_w, 126.0),
            pwd_box: r(PAD + 10.0, 276.0, inner_w, 70.0),
            pwd_label: r(PAD + 18.0, 281.0, inner_w - 16.0, 16.0),
            pwd_input: r(PAD + 18.0, 301.0, 220.0, 28.0),
            connect: r(PAD + 244.0, 301.0, 54.0, 28.0),
            cancel: r(PAD + 302.0, 301.0, 54.0, 28.0),
            footer: r(PAD, 496.0, W - PAD * 2.0, 16.0),
            row_h: s(ROW_H),
            row_gap: s(ROW_GAP),
        }
    }

    /// 当前是否显示密码输入区（列表视口随之上移）。
    pub fn active_list(&self, has_password: bool) -> Rect {
        if has_password { self.list_with_pwd } else { self.list }
    }

    pub fn active_scrollbar(&self, has_password: bool) -> Rect {
        let mut bar = self.scrollbar;
        if has_password {
            bar.y = self.list_with_pwd.y;
            bar.h = self.list_with_pwd.h;
        }
        bar
    }
}

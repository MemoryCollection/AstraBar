//! 面板绘制：卡片、滑块、分段按钮、Wi-Fi 列表与矢量图标。
//! 所有几何来自 Layout，所有颜色来自设计令牌，不在这里写死像素/色值。

use astrabar::core::system::power::PowerMode;
use astrabar::core::system::wifi::WifiNetwork;

use crate::layout::{self, Layout, Rect};
use crate::paint::{color, Canvas, Fonts};
use crate::state::{Drag, Hit, PanelState};

fn c(token: &str, light: bool) -> u32 {
    color(token, light)
}

fn fit(text: &str, max_w: f32, canvas: &Canvas, font: *mut windows::Win32::Graphics::GdiPlus::GpFont, fmt: *mut windows::Win32::Graphics::GdiPlus::GpStringFormat) -> String {
    if canvas.measure(text, font, fmt) <= max_w {
        return text.to_string();
    }
    let mut out: String = text.chars().collect();
    while !out.is_empty() && canvas.measure(&format!("{out}…"), font, fmt) > max_w {
        out.pop();
    }
    out.push('…');
    out
}

fn card(canvas: &Canvas, r: Rect, light: bool) {
    canvas.fill_rounded(r, 10.0 * canvas_scale(), c("--ab-surface", light));
    canvas.outline_rounded(
        Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0),
        10.0 * canvas_scale(),
        c("--ab-line", light),
        canvas_scale(),
    );
}

/// 绘制期读取缩放：Layout 已把几何换算成物理像素，这里只用于线宽/圆角。
fn canvas_scale() -> f32 {
    DRAW_SCALE.with(|v| *v.borrow())
}

thread_local! {
    static DRAW_SCALE: std::cell::RefCell<f32> = const { std::cell::RefCell::new(1.0) };
}

fn label_right(canvas: &Canvas, text: &str, r: Rect, font: *mut windows::Win32::Graphics::GdiPlus::GpFont, fmt: *mut windows::Win32::Graphics::GdiPlus::GpStringFormat, fill: u32) {
    let w = canvas.measure(text, font, fmt);
    canvas.text(text, Rect::new(r.x + r.w - w, r.y, w, r.h), font, fmt, fill);
}

fn sun(canvas: &Canvas, cx: f32, cy: f32, s: f32, light: bool) {
    let col = c("--ab-warning", light);
    let r = 3.0 * s;
    canvas.ellipse(Rect::new(cx - r, cy - r, r * 2.0, r * 2.0), col);
    for i in 0..8 {
        let a = (i as f32) * std::f32::consts::FRAC_PI_4;
        let (sin, cos) = a.sin_cos();
        canvas.line(
            cx + cos * 5.5 * s,
            cy + sin * 5.5 * s,
            cx + cos * 8.0 * s,
            cy + sin * 8.0 * s,
            col,
            1.6 * s,
        );
    }
}

fn speaker(canvas: &Canvas, cx: f32, cy: f32, s: f32, muted: bool, light: bool) {
    let col = if muted { c("--ab-warning", light) } else { c("--ab-signal-bar", light) };
    canvas.polygon(
        &[
            (cx - 7.0 * s, cy - 3.0 * s),
            (cx - 4.0 * s, cy - 3.0 * s),
            (cx, cy - 7.0 * s),
            (cx, cy + 7.0 * s),
            (cx - 4.0 * s, cy + 3.0 * s),
            (cx - 7.0 * s, cy + 3.0 * s),
        ],
        col,
    );
    if muted {
        canvas.line(cx + 2.0 * s, cy - 4.0 * s, cx + 8.0 * s, cy + 4.0 * s, col, 1.8 * s);
        canvas.line(cx + 8.0 * s, cy - 4.0 * s, cx + 2.0 * s, cy + 4.0 * s, col, 1.8 * s);
    } else {
        canvas.arc(cx - 1.0 * s, cy, 5.0 * s, 310.0, 100.0, col, 1.6 * s);
        canvas.arc(cx - 1.0 * s, cy, 8.0 * s, 310.0, 100.0, col, 1.6 * s);
    }
}

fn bolt(canvas: &Canvas, cx: f32, cy: f32, s: f32, light: bool) {
    let col = c("--ab-warning", light);
    canvas.polygon(
        &[
            (cx + 1.0 * s, cy - 8.0 * s),
            (cx - 5.0 * s, cy + 1.0 * s),
            (cx - 1.0 * s, cy + 1.0 * s),
            (cx - 2.0 * s, cy + 8.0 * s),
            (cx + 5.0 * s, cy - 2.0 * s),
            (cx + 1.0 * s, cy - 2.0 * s),
        ],
        col,
    );
}

fn wifi_glyph(canvas: &Canvas, cx: f32, cy: f32, s: f32, light: bool) {
    let col = c("--ab-signal-bar", light);
    canvas.arc(cx, cy + 4.0 * s, 9.0 * s, 210.0, 120.0, col, 1.7 * s);
    canvas.arc(cx, cy + 4.0 * s, 6.0 * s, 215.0, 110.0, col, 1.7 * s);
    canvas.arc(cx, cy + 4.0 * s, 3.0 * s, 220.0, 100.0, col, 1.7 * s);
}

/// 顶部「更多」按钮：三个横排圆点。
fn more_dots(canvas: &Canvas, cx: f32, cy: f32, s: f32, light: bool) {
    let col = c("--ab-text-muted", light);
    for i in -1..=1 {
        let dx = cx + i as f32 * 4.5 * s;
        canvas.ellipse(Rect::new(dx - 1.5 * s, cy - 1.5 * s, 3.0 * s, 3.0 * s), col);
    }
}

/// 加密网络的橙黄小锁：锁梁（倒 U 弧）+ 锁体 + 锁孔。
fn lock_icon(canvas: &Canvas, cx: f32, cy: f32, s: f32, light: bool) {
    let gold = c("--ab-warning", light);
    canvas.arc(cx, cy - 1.5 * s, 3.6 * s, 180.0, 180.0, gold, 2.0 * s);
    canvas.fill_rounded(Rect::new(cx - 6.0 * s, cy - 1.5 * s, 12.0 * s, 9.0 * s), 2.0 * s, gold);
    canvas.ellipse(Rect::new(cx - 1.1 * s, cy + 1.0 * s, 2.2 * s, 3.2 * s), c("--ab-input", light));
}

fn signal(canvas: &Canvas, x: f32, bottom: f32, percent: u32, s: f32, light: bool) {
    let level = match percent {
        85.. => 4,
        60..=84 => 3,
        35..=59 => 2,
        12..=34 => 1,
        _ => 0,
    };
    let on = if level <= 1 { c("--ab-warning", light) } else { c("--ab-signal-bar", light) };
    let off = c("--ab-line-strong", light);
    for i in 0..4usize {
        let h = (4 + i * 2) as f32 * s;
        let col = if i < level { on } else { off };
        canvas.fill_rounded(
            Rect::new(x + i as f32 * 4.0 * s, bottom - h, 3.0 * s, h),
            1.0 * s,
            col,
        );
    }
}

fn slider(canvas: &Canvas, r: Rect, value: f32, disabled: bool, light: bool, s: f32) {
    // 轨道按拇指半径内缩，画和点击都落在这段行程上；拇指不会顶出卡片。
    let outer = Rect::new(r.x, r.y, r.w, r.h * 0.7);
    let track = layout::slider_travel(outer, s);
    canvas.fill_rounded(track, track.h / 2.0, if disabled { c("--ab-surface-2", light) } else { c("--ab-line-strong", light) });
    if !disabled && value > 0.0 {
        canvas.fill_rounded(
            Rect::new(track.x, track.y, track.w * value.clamp(0.0, 1.0), track.h),
            track.h / 2.0,
            c("--ab-signal-bar", light),
        );
    }
    let cx = track.x + track.w * value.clamp(0.0, 1.0);
    let cy = track.y + track.h / 2.0;
    let rad = layout::slider_thumb_radius(s);
    canvas.ellipse(
        Rect::new(cx - rad, cy - rad, rad * 2.0, rad * 2.0),
        if disabled { c("--ab-text-faint", light) } else { c("--ab-signal-bar", light) },
    );
}

/// 主绘制入口。一次画完整帧，随后由调用方统一 present。
pub fn draw(canvas: &Canvas, fonts: &Fonts, l: &Layout, st: &PanelState, hover: Hit, drag: Option<Drag>, light: bool) {
    DRAW_SCALE.with(|v| *v.borrow_mut() = l.scale);
    let s = l.scale;
    canvas.clear();
    canvas.fill_rounded(l.panel, 16.0 * s, c("--ab-frame", light));
    canvas.outline_rounded(
        Rect::new(0.5, 0.5, l.panel.w - 1.0, l.panel.h - 1.0),
        16.0 * s,
        c("--ab-line", light),
        s,
    );

    canvas.text("快速设置", l.title, fonts.title, fonts.format, c("--ab-text", light));
    canvas.text("星坞", l.sub, fonts.small, fonts.center, c("--ab-text-subtle", light));
    if hover == Hit::Close {
        canvas.fill_rounded(l.close, 6.0 * s, c("--ab-surface-hover", light));
    }
    canvas.text("×", l.close, fonts.body, fonts.center, c("--ab-text-muted", light));

    draw_brightness(canvas, fonts, l, st, light);
    draw_volume(canvas, fonts, l, st, hover, light);
    draw_power(canvas, fonts, l, st, hover, light);
    draw_wifi(canvas, fonts, l, st, hover, drag, light);

    canvas.text(&st.notice, l.footer, fonts.small, fonts.format, c("--ab-info-text", light));
}

fn draw_brightness(canvas: &Canvas, fonts: &Fonts, l: &Layout, st: &PanelState, light: bool) {
    card(canvas, l.bright_card, light);
    sun(canvas, l.bright_head.x + 8.0 * l.scale, l.bright_head.y + l.bright_head.h / 2.0, l.scale, light);
    canvas.text("亮度", Rect::new(l.bright_head.x + 22.0 * l.scale, l.bright_head.y, 60.0 * l.scale, l.bright_head.h), fonts.head, fonts.format, c("--ab-text", light));
    let value = format!("{}%", st.brightness.percent);
    label_right(canvas, &value, l.bright_head, fonts.small, fonts.format, c("--ab-signal-bar", light));
    slider(canvas, l.bright_track, st.brightness.percent as f32 / 100.0, !st.brightness.available, light, l.scale);
}

fn draw_volume(canvas: &Canvas, fonts: &Fonts, l: &Layout, st: &PanelState, hover: Hit, light: bool) {
    card(canvas, l.vol_card, light);
    if hover == Hit::Mute {
        canvas.fill_rounded(l.mute, 5.0 * l.scale, c("--ab-surface-hover", light));
    }
    speaker(canvas, l.mute.x + l.mute.w / 2.0, l.mute.y + l.mute.h / 2.0, l.scale, st.volume.muted, light);
    let name_x = l.vol_head.x + 26.0 * l.scale;
    canvas.text("音量", Rect::new(name_x, l.vol_head.y, 60.0 * l.scale, l.vol_head.h), fonts.head, fonts.format, c("--ab-text", light));
    let value = format!("{}%", (st.volume.level * 100.0).round() as u8);
    if st.volume.muted {
        let tag = "静音";
        let w = canvas.measure(tag, fonts.small, fonts.format);
        label_right(canvas, tag, Rect::new(l.vol_head.x, l.vol_head.y, l.vol_head.w - w - 42.0 * l.scale, l.vol_head.h), fonts.small, fonts.format, c("--ab-warning", light));
    }
    label_right(canvas, &value, l.vol_head, fonts.small, fonts.format, c("--ab-signal-bar", light));
    slider(canvas, l.vol_track, st.volume.level, false, light, l.scale);
}

fn draw_power(canvas: &Canvas, fonts: &Fonts, l: &Layout, st: &PanelState, hover: Hit, light: bool) {
    card(canvas, l.power_card, light);
    bolt(canvas, l.power_head.x + 8.0 * l.scale, l.power_head.y + l.power_head.h / 2.0, l.scale, light);
    canvas.text("电源模式", Rect::new(l.power_head.x + 22.0 * l.scale, l.power_head.y, 100.0 * l.scale, l.power_head.h), fonts.head, fonts.format, c("--ab-text", light));
    let power_label = if st.power.battery_available {
        if st.power.on_ac { format!("已接电源 · {}%", st.power.battery_percent) } else { format!("电池 · {}%", st.power.battery_percent) }
    } else if st.power.on_ac { "已接电源".to_string() } else { "电池".to_string() };
    label_right(canvas, &power_label, l.power_head, fonts.small, fonts.format, c("--ab-signal-bar", light));

    let modes = [
        (PowerMode::BestEfficiency, "最佳能效"),
        (PowerMode::Balanced, "平衡"),
        (PowerMode::BestPerformance, "最佳性能"),
    ];
    for (i, (mode, text)) in modes.iter().enumerate() {
        let r = l.seg[i];
        let on = st.power.mode == *mode;
        let hot = hover == Hit::PowerMode(i);
        let bg = if on { c("--ab-signal", light) } else if hot { c("--ab-surface-hover", light) } else { c("--ab-surface-2", light) };
        canvas.fill_rounded(r, 6.0 * l.scale, bg);
        canvas.outline_rounded(
            Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0),
            6.0 * l.scale,
            if on { c("--ab-signal-hover", light) } else { c("--ab-line-strong", light) },
            l.scale,
        );
        canvas.text(text, r, fonts.body, fonts.center, if on { c("--ab-on-signal", light) } else { c("--ab-text-muted", light) });
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_wifi(canvas: &Canvas, fonts: &Fonts, l: &Layout, st: &PanelState, hover: Hit, drag: Option<Drag>, light: bool) {
    card(canvas, l.wifi_card, light);
    wifi_glyph(canvas, l.wifi_head.x + 9.0 * l.scale, l.wifi_head.y + l.wifi_head.h / 2.0, l.scale, light);
    canvas.text("Wi-Fi", Rect::new(l.wifi_head.x + 24.0 * l.scale, l.wifi_head.y, 70.0 * l.scale, l.wifi_head.h), fonts.head, fonts.format, c("--ab-text", light));
    let connected = if st.wifi.connected_ssid.is_empty() { "未连接".to_string() } else { st.wifi.connected_ssid.clone() };
    let signal_pct = st.wifi.networks.iter().find(|n| n.connected).map(|n| n.signal).unwrap_or(0);
    let value_r = Rect::new(l.wifi_head.x + 100.0 * l.scale, l.wifi_head.y, l.wifi_head.w - 134.0 * l.scale, l.wifi_head.h);
    signal(canvas, value_r.x, value_r.y + value_r.h / 2.0 + 5.0 * l.scale, signal_pct, l.scale, light);
    let text_r = Rect::new(value_r.x + 18.0 * l.scale, value_r.y, value_r.w - 18.0 * l.scale, value_r.h);
    label_right(canvas, &fit(&connected, text_r.w, canvas, fonts.small, fonts.format), text_r, fonts.small, fonts.format, c("--ab-signal-text", light));

    if hover == Hit::WifiRefresh {
        canvas.fill_rounded(l.refresh, 5.0 * l.scale, c("--ab-surface-hover", light));
    }
    more_dots(canvas, l.refresh.x + l.refresh.w / 2.0, l.refresh.y + l.refresh.h / 2.0, l.scale, light);

    if st.password_for.is_some() {
        draw_password(canvas, fonts, l, st, hover, light);
    }
    if !st.wifi.error.is_empty() {
        canvas.text(&st.wifi.error, Rect::new(l.list.x, l.list.y, l.list.w, 16.0 * l.scale), fonts.small, fonts.format, c("--ab-warning", light));
    }

    let viewport = l.active_list(st.password_for.is_some());
    canvas.push_clip(viewport);
    let networks = st.ordered_networks();
    let step = l.row_h + l.row_gap;
    let first = (st.scroll / step).floor() as usize;
    let last = ((st.scroll + viewport.h) / step).ceil() as usize + 1;
    for i in first..last.min(networks.len()) {
        let y = viewport.y + i as f32 * step - st.scroll;
        let row = Rect::new(viewport.x, y, viewport.w, l.row_h);
        draw_network(canvas, fonts, l, i, hover, light, &networks[i], row);
    }
    if networks.is_empty() {
        let hint = if st.scanning { "正在扫描 Wi-Fi…" } else { "没有发现可用网络，点右上角 ⟳ 重试" };
        canvas.text(hint, viewport, fonts.small, fonts.center, c("--ab-text-subtle", light));
    }
    canvas.pop_clip();
    draw_scrollbar(canvas, l, st, hover, drag, light);
}

fn draw_password(canvas: &Canvas, fonts: &Fonts, l: &Layout, st: &PanelState, hover: Hit, light: bool) {
    canvas.fill_rounded(l.pwd_box, 7.0 * l.scale, c("--ab-surface-2", light));
    let ssid = st.password_for.as_deref().unwrap_or("");
    canvas.text(&format!("连接到 {ssid}"), l.pwd_label, fonts.small, fonts.format, c("--ab-text-muted", light));
    canvas.fill_rounded(l.pwd_input, 5.0 * l.scale, c("--ab-input", light));
    canvas.outline_rounded(l.pwd_input, 5.0 * l.scale, c("--ab-line-strong", light), l.scale);
    let masked = "●".repeat(st.password.chars().count().min(24));
    let text_r = Rect::new(l.pwd_input.x + 8.0 * l.scale, l.pwd_input.y, l.pwd_input.w - 16.0 * l.scale, l.pwd_input.h);
    canvas.text(&masked, text_r, fonts.body, fonts.format, c("--ab-text", light));
    // 输入焦点恒在密码框：画一根简单光标，让「这里能打字」一眼可见。
    let caret_x = text_r.x + canvas.measure(&masked, fonts.body, fonts.format);
    canvas.line(caret_x, text_r.y + 5.0 * l.scale, caret_x, text_r.y + text_r.h - 5.0 * l.scale, c("--ab-signal-bar", light), l.scale);

    let primary = hover == Hit::Connect;
    canvas.fill_rounded(l.connect, 5.0 * l.scale, if primary { c("--ab-signal-hover", light) } else { c("--ab-signal", light) });
    canvas.text("连接", l.connect, fonts.body, fonts.center, c("--ab-on-signal", light));
    canvas.fill_rounded(l.cancel, 5.0 * l.scale, if hover == Hit::CancelPassword { c("--ab-surface-hover", light) } else { c("--ab-surface-2", light) });
    canvas.text("取消", l.cancel, fonts.body, fonts.center, c("--ab-text-muted", light));
}

#[allow(clippy::too_many_arguments)]
fn draw_network(canvas: &Canvas, fonts: &Fonts, l: &Layout, index: usize, hover: Hit, light: bool, net: &WifiNetwork, row: Rect) {
    if hover == Hit::Network(index) {
        canvas.fill_rounded(row, 7.0 * l.scale, c("--ab-surface-hover", light));
    } else {
        canvas.fill_rounded(row, 7.0 * l.scale, c("--ab-surface-2", light));
    }
    if net.connected {
        canvas.rect(Rect::new(row.x, row.y + 3.0 * l.scale, 3.0 * l.scale, row.h - 6.0 * l.scale), c("--ab-signal", light));
    }
    let s = l.scale;
    // 四列共用固定的左右边界：信号格 | 名称 | 状态 | 百分比，行与行严格对齐。
    // 信号格最高一根 10*s，底边取中心 +5*s 才能让图形视觉中心与文字基线居中。
    signal(canvas, row.x + 12.0 * s, row.y + row.h / 2.0 + 5.0 * s, net.signal, s, light);
    // 四列文字统一字号，行内高低一致看着整齐；只有图标（信号格/锁）不占字号。
    let name_r = Rect::new(row.x + 34.0 * s, row.y, row.w - 138.0 * s, row.h);
    canvas.text(&fit(&net.ssid, name_r.w, canvas, fonts.small, fonts.format), name_r, fonts.small, fonts.format, c("--ab-text", light));
    // 状态列与百分比列各占固定宽、中心固定，两列之间留 8*s 空隙，不再重叠。
    let status_r = Rect::new(row.x + row.w - 104.0 * s, row.y, 44.0 * s, row.h);
    let status_cx = status_r.x + status_r.w / 2.0;
    let status_cy = row.y + row.h / 2.0;
    if net.connected {
        canvas.text("已连接", status_r, fonts.small, fonts.center, c("--ab-text-subtle", light));
    } else if net.secured {
        lock_icon(canvas, status_cx, status_cy, s, light);
    }
    let pct_r = Rect::new(row.x + row.w - 52.0 * s, row.y, 44.0 * s, row.h);
    let pct = format!("{}%", net.signal);
    canvas.text(&pct, pct_r, fonts.small, fonts.center, c("--ab-text-subtle", light));
}

fn draw_scrollbar(canvas: &Canvas, l: &Layout, st: &PanelState, hover: Hit, drag: Option<Drag>, light: bool) {
    let bar = l.active_scrollbar(st.password_for.is_some());
    let viewport = l.active_list(st.password_for.is_some());
    let max = st.max_scroll(l.row_h, viewport.h);
    if max <= 0.0 {
        return;
    }
    canvas.fill_rounded(bar, bar.w / 2.0, c("--ab-surface-2", light));
    let thumb_h = (bar.h * viewport.h / (viewport.h + max)).max(24.0 * l.scale);
    let y = bar.y + (st.scroll / max) * (bar.h - thumb_h);
    let hot = matches!(drag, Some(Drag::Scrollbar { .. })) || matches!(hover, Hit::Scrollbar(_));
    canvas.fill_rounded(
        Rect::new(bar.x, y, bar.w, thumb_h),
        bar.w / 2.0,
        if hot { c("--ab-scroll-thumb-hover", light) } else { c("--ab-scroll-thumb", light) },
    );
}

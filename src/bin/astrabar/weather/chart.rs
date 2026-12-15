use super::*;

/// 胶囊展开区高度（96 DPI 设计值），接在首行下面；展开后总高 = 胶囊高 + 本高度。
///
/// 垂直预算：头行 24 + 实况 66 + 分隔 8 + 逐时标题 14 + 图表 68
///          + 分隔 14 + 三日标题 14 + 日卡 249 + 脚注 14 + 底部留白 8 = 479
///          + 最下方预警条 60 = 539。
/// 预警条挪到展开区最下方、压在脚注之后，高度固定预留（有无预警都不改上面布局），
/// 有预警就地展示最新一条，点开看全文；高于屏幕时整体滚轮兜底。
/// 日卡行高 13 配合 10px 字号在 125% 下清晰。
pub const EXPANDED_HEIGHT: f32 = 539.0;

/// 展开区物理高度。
pub fn expanded_height(scale: f32) -> i32 {
    (EXPANDED_HEIGHT * scale).round() as i32
}

/// 空字段统一显示破折号，避免 "%" / "hPa" 挂在孤立占位符后面。
pub fn val(s: &str) -> &str {
    if s.is_empty() { "—" } else { s }
}

/// 带单位字段：空值只显示破折号。
pub fn unit(s: &str, suffix: &str) -> String {
    if s.is_empty() { "—".to_string() } else { format!("{s}{suffix}") }
}

/// 风向 + 风级合成一行，缺任一项也不留尴尬空格。
pub fn wind(dir: &str, scale: &str) -> String {
    match (dir.is_empty(), scale.is_empty()) {
        (true, true) => "—".to_string(),
        (true, false) => format!("{scale}级"),
        (false, true) => dir.to_string(),
        (false, false) => format!("{dir}{scale}级"),
    }
}

/// 把一天的 20 个 API 字段按固定顺序排成 (标签, 值)，三列共用同一套行高。
pub fn day_rows(day: &Daily) -> Vec<(String, String)> {
    vec![
        ("白天".into(), val(&day.text_day).to_string()),
        ("夜间".into(), val(&day.text_night).to_string()),
        (
            "气温".into(),
            if day.temp_min.is_empty() || day.temp_max.is_empty() {
                "—".into()
            } else {
                format!("{}~{}°", day.temp_min, day.temp_max)
            },
        ),
        ("日出".into(), day.sunrise.clone()),
        ("日落".into(), day.sunset.clone()),
        ("月升".into(), day.moonrise.clone()),
        ("月落".into(), day.moonset.clone()),
        ("月相".into(), val(&day.moon_phase).to_string()),
        ("日风".into(), wind(&day.wind_dir, &day.wind_scale)),
        ("夜风".into(), wind(&day.wind_dir_night, &day.wind_scale_night)),
        ("湿度".into(), unit(&day.humidity, "%")),
        ("降水".into(), unit(&day.precip, "mm")),
        ("概率".into(), unit(&day.pop, "%")),
        ("气压".into(), unit(&day.pressure, "hPa")),
        ("能见".into(), unit(&day.vis, "km")),
        ("云量".into(), unit(&day.cloud, "%")),
        ("紫外".into(), val(&day.uv_index).to_string()),
    ]
}

/// 居中文本：量完宽度再落笔，列宽变化时不会跑偏。
pub fn draw_centered(
    canvas: &Canvas,
    text: &str,
    cx: f32,
    y: f32,
    h: f32,
    font: *mut windows::Win32::Graphics::GdiPlus::GpFont,
    fonts: &Fonts,
    color: u32,
) {
    let tw = canvas.measure_text(text, font, fonts.format);
    canvas.draw_text(text, cx - tw / 2.0, y, tw + 4.0, h, font, fonts.format, color);
}

/// 逐小时温度曲线：平滑折线 + 淡色面积 + 采样点 + 概率柱 + 时间轴。
/// 返回是否画出了曲线（点数不足时由调用方画占位提示）。
pub fn draw_hourly_chart(
    canvas: &Canvas,
    fonts: &Fonts,
    s: f32,
    left: f32,
    top: f32,
    width: f32,
    hourly: &[Hourly],
) -> bool {
    canvas.fill_rounded_rect(left, top, width, 66.0 * s, 10.0 * s, CHART_BG());
    canvas.draw_text(
        "逐小时气温 · 降水概率",
        left + 10.0 * s,
        top + 3.0 * s,
        width - 20.0 * s,
        14.0 * s,
        fonts.tiny,
        fonts.format,
        TEXT_FAINT(),
    );

    pub const MAX_POINTS: usize = 12;
    let samples: Vec<&Hourly> = hourly
        .iter()
        .filter(|h| h.temp_value().is_some())
        .take(MAX_POINTS)
        .collect();
    if samples.len() < 2 {
        canvas.draw_text(
            "逐小时预报暂不可用",
            left,
            top + 20.0 * s,
            width,
            30.0 * s,
            fonts.small,
            fonts.center_format,
            TEXT_FAINT(),
        );
        return false;
    }

    let plot_left = left + 12.0 * s;
    let plot_right = left + width - 12.0 * s;
    let plot_top = top + 22.0 * s;
    let plot_bottom = top + 46.0 * s;
    let plot_h = plot_bottom - plot_top;

    let temps: Vec<f32> = samples.iter().map(|h| h.temp_value().unwrap()).collect();
    let mut lo = temps.iter().copied().fold(f32::INFINITY, f32::min);
    let mut hi = temps.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if (hi - lo).abs() < 1.0 {
        lo -= 2.0;
        hi += 2.0;
    } else {
        lo -= 1.0;
        hi += 1.0;
    }
    let y_of = |t: f32| plot_bottom - (t - lo) / (hi - lo) * plot_h;

    // 网格：上下边界 + 中线，弱到不抢曲线。
    for y in [plot_top, (plot_top + plot_bottom) / 2.0, plot_bottom] {
        canvas.draw_line(plot_left, y, plot_right, y, GRID(), s.max(1.0));
    }

    let step = if samples.len() == 1 {
        0.0
    } else {
        (plot_right - plot_left) / (samples.len() - 1) as f32
    };
    let points: Vec<(f32, f32)> = temps
        .iter()
        .enumerate()
        .map(|(i, t)| (plot_left + step * i as f32, y_of(*t)))
        .collect();

    // 降水概率柱：画在曲线下层，颜色压得很淡，只作背景信息。
    let bar_w = (5.0 * s).max(2.0);
    for (i, h) in samples.iter().enumerate() {
        let pop = h.pop_value();
        if pop <= 0.0 {
            continue;
        }
        let bh = (pop / 100.0 * 14.0 * s).max(1.0);
        canvas.fill_rect(
            points[i].0 - bar_w / 2.0,
            plot_bottom - bh,
            bar_w,
            bh,
            BAR(),
        );
    }

    // 面积 + 曲线 + 采样点。
    let mut area = points.clone();
    area.push((plot_right, plot_bottom));
    area.push((plot_left, plot_bottom));
    canvas.fill_polygon(&area, AREA());
    canvas.draw_curve(&points, ACCENT(), 1.6 * s, 0.5);
    for (x, y) in &points {
        canvas.draw_dot(*x, *y, 2.2 * s, ACCENT());
    }

    // 温度标签：按点的高低自动放到上方或下方，避免压到标题/时间轴。
    for (i, (x, y)) in points.iter().enumerate() {
        if i % 2 != 0 && i != points.len() - 1 {
            continue;
        }
        let label = format!("{}°", temps[i].round() as i32);
        let ty = if *y < top + 34.0 * s { *y + 3.0 * s } else { *y - 14.0 * s };
        draw_centered(canvas, &label, *x, ty, 12.0 * s, fonts.tiny, fonts, TEXT_DIM());
    }

    // 时间轴：隔一个点标一次，整点时只显示 HH。
    for (i, h) in samples.iter().enumerate() {
        if i % 2 != 0 && i != samples.len() - 1 {
            continue;
        }
        let hour = h.hour();
        let label = hour.strip_suffix(":00").unwrap_or(hour);
        draw_centered(
            canvas,
            &format!("{label}时"),
            points[i].0,
            top + 50.0 * s,
            12.0 * s,
            fonts.tiny,
            fonts,
            TEXT_FAINT(),
        );
    }
    true
}

//! 面板级绘制原语：圆角矩形渐变填充 / 描边、圆头折线。
//!
//! 放在 Canvas 之外，是因为 canvas.rs 已经到拆分上限，而这里都是「偶尔用一次」的
//! 装饰性原语（每个面板一帧才几笔），不值得往通用画布接口里塞。

use super::*;
use crate::render::pool;

/// 玻璃面板统一配色：胶囊与 Dock 共用，深浅取值集中在 palette，两处底材观感一致。
/// 投影是纯黑半透明，深浅主题通用，留作常量。
const GLASS_SHEEN_BOTTOM: u32 = 0x00FFFFFF;
const GLASS_SHADOW_OUTER: u32 = 0x1C000000;
const GLASS_SHADOW: u32 = 0x40000000;

/// 玻璃面板的轮廓：普通四角圆角，或吸顶胶囊的双肩外形。
#[derive(Clone, Copy)]
pub enum GlassShape {
    Rounded { radius: f32 },
    Sticky { shoulder_w: f32, shoulder_h: f32, bottom_r: f32 },
}

/// 造一条圆角矩形路径；四个角用 90° 圆弧拼，和 fill_rounded_rect 一致。
pub(super) fn rounded_path(path: *mut GpPath, x: f32, y: f32, w: f32, h: f32, radius: f32) {
    let d = (radius.max(0.5) * 2.0).min(w.max(1.0)).min(h.max(1.0));
    unsafe {
        let _ = GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
        let _ = GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        let _ = GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        let _ = GdipClosePathFigure(path);
    }
}

/// 吸顶胶囊外形路径：顶边铺满，两角内凹收肩，底部大圆角。
/// 实色填充与玻璃面板共用同一条路径，切换主题时轮廓不会漂移。
pub(super) fn sticky_path(
    path: *mut GpPath,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    shoulder_w: f32,
    shoulder_h: f32,
    bottom_r: f32,
) {
    let sw = shoulder_w.min(w / 3.0).max(1.0);
    let sh = shoulder_h.min(h / 3.0).max(1.0);
    let br = bottom_r.min((h - sh) / 2.0).max(1.0);
    unsafe {
        // 顶边贴住屏幕上沿，整条铺满。
        let _ = GdipAddPathLine(path, x, y, x + w, y);
        // 右肩：从右上角内收到主体宽度。
        let _ = GdipAddPathBezier(
            path, x + w, y, x + w - sw * 0.5, y, x + w - sw, y + sh * 0.35, x + w - sw, y + sh,
        );
        let _ = GdipAddPathLine(path, x + w - sw, y + sh, x + w - sw, y + h - br);
        let d = br * 2.0;
        let _ = GdipAddPathArc(path, x + w - sw - d, y + h - d, d, d, 0.0, 90.0);
        let _ = GdipAddPathLine(path, x + w - sw - br, y + h, x + sw + br, y + h);
        let _ = GdipAddPathArc(path, x + sw, y + h - d, d, d, 90.0, 90.0);
        let _ = GdipAddPathLine(path, x + sw, y + h - br, x + sw, y + sh);
        // 左肩：凹曲线回到左上角。
        let _ = GdipAddPathBezier(
            path, x + sw, y + sh, x + sw, y + sh * 0.35, x + sw * 0.5, y, x, y,
        );
        let _ = GdipClosePathFigure(path);
    }
}

pub(super) fn build_glass_path(path: *mut GpPath, x: f32, y: f32, w: f32, h: f32, shape: GlassShape) {
    match shape {
        GlassShape::Rounded { radius } => rounded_path(path, x, y, w, h, radius),
        GlassShape::Sticky { shoulder_w, shoulder_h, bottom_r } => {
            sticky_path(path, x, y, w, h, shoulder_w, shoulder_h, bottom_r)
        }
    }
}

pub(super) fn inset_shape(shape: GlassShape, inset: f32) -> GlassShape {
    match shape {
        GlassShape::Rounded { radius } => GlassShape::Rounded { radius: (radius - inset).max(1.0) },
        GlassShape::Sticky { shoulder_w, shoulder_h, bottom_r } => GlassShape::Sticky {
            shoulder_w: (shoulder_w - inset).max(1.0),
            shoulder_h: (shoulder_h - inset).max(1.0),
            bottom_r: (bottom_r - inset).max(1.0),
        },
    }
}

/// 沿路径做竖直渐变；渐变矩形决定起止色，不受路径边界影响。
pub(super) fn fill_path_vertical(
    canvas: &Canvas,
    path: *mut GpPath,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    top: u32,
    bottom: u32,
) {
    let rect = RectF { X: x, Y: y, Width: w, Height: h.max(1.0) };
    let mut brush: *mut GpLineGradient = std::ptr::null_mut();
    let status = unsafe {
        GdipCreateLineBrushFromRect(
            &rect,
            top,
            bottom,
            LinearGradientModeVertical,
            WrapModeTile,
            &mut brush,
        )
    };
    if status_ok(status) && !brush.is_null() {
        unsafe {
            let _ = GdipFillPath(canvas.graphics, brush as *mut GpBrush, path);
            let _ = GdipDeleteBrush(brush as *mut GpBrush);
        }
    }
}

/// 追加一层裁剪，不替换外层裁剪：Dock 动画期局部重绘已经推入了一层 clip。
pub(super) fn push_intersect_clip(canvas: &Canvas, x: f32, y: f32, w: f32, h: f32) -> Option<u32> {
    let mut state = 0u32;
    if !status_ok(unsafe { GdipSaveGraphics(canvas.graphics, &mut state) }) {
        return None;
    }
    unsafe {
        GdipSetClipRectI(
            canvas.graphics,
            x.round() as i32,
            y.round() as i32,
            w.round() as i32,
            h.max(1.0).round() as i32,
            CombineModeIntersect,
        );
    }
    Some(state)
}

pub(super) fn pop_intersect_clip(canvas: &Canvas, state: Option<u32>) {
    if let Some(state) = state {
        unsafe {
            let _ = GdipRestoreGraphics(canvas.graphics, state);
        }
    }
}

/// 玻璃面板：半透明渐变底 + 上沿高光 + 细描边。
/// 收起态胶囊与 Dock 走这里；展开态胶囊走 `glass_panel_solid`。
/// 两者的差异只是底材填充色，外形与高光、描边完全一致。
pub fn glass_panel(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    shape: GlassShape,
    scale: f32,
    highlight_h: f32,
) {
    glass_panel_with_fill(
        canvas,
        x,
        y,
        w,
        h,
        shape,
        scale,
        highlight_h,
        crate::palette::glass_fill_top(),
        crate::palette::glass_fill_bottom(),
    );
}

/// 展开态玻璃面板：底材沿用 glass_fill 令牌的 RGB 但 α 提到 FF。
/// 大面积半透明会让下层窗口内容透到正文后面，展开态必须实底。
pub fn glass_panel_solid(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    shape: GlassShape,
    scale: f32,
    highlight_h: f32,
) {
    glass_panel_with_fill(
        canvas,
        x,
        y,
        w,
        h,
        shape,
        scale,
        highlight_h,
        crate::palette::glass_fill_top_solid(),
        crate::palette::glass_fill_bottom_solid(),
    );
}

#[allow(clippy::too_many_arguments)]
fn glass_panel_with_fill(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    shape: GlassShape,
    scale: f32,
    highlight_h: f32,
    fill_top: u32,
    fill_bottom: u32,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    canvas.mark_dirty(x - 2.0, y - 2.0, w + 4.0, h + 4.0);
    let inset = scale.max(1.0);
    // 展开态胶囊比收起态高得多，高光必须锁在首行附近，不能铺满半块面板。
    let highlight_h = highlight_h.clamp(inset * 2.0, h);

    pool::with_path(|path| {
        build_glass_path(path, x, y, w, h, shape);
        fill_path_vertical(canvas, path, x, y, w, h, fill_top, fill_bottom);
    });

    // 上半部一层极淡的白光，让面板有「玻璃厚度」，不是纯色蒙版。
    let state = push_intersect_clip(canvas, x, y, w, highlight_h);
    pool::with_path(|path| {
        build_glass_path(path, x, y, w, h, shape);
        fill_path_vertical(
            canvas,
            path,
            x,
            y,
            w,
            highlight_h,
            crate::palette::glass_sheen_top(),
            GLASS_SHEEN_BOTTOM,
        );
    });
    pop_intersect_clip(canvas, state);

    // 描边往里收一格，整条线都落在窗口内，不会被分层窗边缘裁掉一半。
    let inner = inset_shape(shape, inset);
    let ix = x + inset;
    let iy = y + inset;
    let iw = (w - inset * 2.0).max(1.0);
    let ih = (h - inset * 2.0).max(1.0);
    pool::with_path(|path| {
        build_glass_path(path, ix, iy, iw, ih, inner);
        pool::with_pen(crate::palette::glass_edge(), inset, |pen| unsafe {
            let _ = GdipDrawPath(canvas.graphics, pen, path);
        });
    });
    let state = push_intersect_clip(canvas, x, y, w, highlight_h);
    pool::with_path(|path| {
        build_glass_path(path, ix, iy, iw, ih, inner);
        pool::with_pen(crate::palette::glass_top_edge(), inset, |pen| unsafe {
            let _ = GdipDrawPath(canvas.graphics, pen, path);
        });
    });
    pop_intersect_clip(canvas, state);
}

/// 玻璃主题的图标底板：圆角色块 + 两层错开的淡黑投影。
/// Dock 图标与胶囊悬停芯片共用，保证「浮在磨砂面板上」的观感一致。
#[allow(clippy::too_many_arguments)]
pub fn glass_icon_tile(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    scale: f32,
    highlighted: bool,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let pad = scale.max(1.0);
    canvas.mark_dirty(x - pad * 2.0, y - pad * 2.0, w + pad * 4.0, h + pad * 5.0);

    // 外层散得开、内层贴着底板，两层叠出柔和的浮起感。
    pool::with_path(|path| {
        rounded_path(path, x - pad, y - pad, w + pad * 2.0, h + pad * 2.0, radius + pad);
        pool::with_brush(GLASS_SHADOW_OUTER, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });
    pool::with_path(|path| {
        rounded_path(path, x - pad * 0.5, y, w + pad, h + pad, radius + pad * 0.5);
        pool::with_brush(GLASS_SHADOW, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });

    let color = if highlighted { crate::palette::glass_tile_hover() } else { crate::palette::glass_tile() };
    pool::with_path(|path| {
        rounded_path(path, x, y, w, h, radius);
        pool::with_brush(color, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });
}

/// 竖直渐变填充的圆角矩形：`top` 在上、`bottom` 在下。
/// 给面板一层很淡的由上到下压暗，纯实色大面积看起来太平。
#[allow(clippy::too_many_arguments)]
pub fn rounded_gradient(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    top: u32,
    bottom: u32,
) {
    canvas.set_dirty(x, y, w, h);
    pool::with_path(|path| {
        rounded_path(path, x, y, w, h, radius);
        fill_path_vertical(canvas, path, x, y, w, h, top, bottom);
    });
}

/// 圆角描边（四条边连着画，圆角处不会断）。曲线各边略往里收，
/// 所以调用方一般传 `0.5` 起点 + `w-1` 宽度，让 1px 线刚好压住窗口边缘。
#[allow(clippy::too_many_arguments)]
pub fn rounded_outline(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: u32,
    width: f32,
) {
    let pad = width + 2.0;
    canvas.set_dirty(x - pad, y - pad, w + pad * 2.0, h + pad * 2.0);
    pool::with_path(|path| {
        rounded_path(path, x, y, w, h, radius);
        pool::with_pen(color, width, |pen| unsafe {
            let _ = GdipDrawPath(canvas.graphics, pen, path);
        });
    });
}

/// 浮层卡片：柔和外投影 + 圆角底材 + 完整一圈细描边，供通知横幅等浮层复用。
/// 与 `glass_icon_tile` 的区别：投影更外扩、向下偏移更多（对齐 CSS
/// `--ab-elev-float`），且描边是闭合的一圈，不是只画上下两条。
/// 三层都用 `mark_dirty` 累加脏区，不碰 `set_dirty`，避免覆盖前面已落的墨。
/// 调用方须在画布四周留出阴影空间（横幅用 DESIGN_SHADOW_PAD）。
#[allow(clippy::too_many_arguments)]
pub fn float_card(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    scale: f32,
    shadow_far: u32,
    shadow_near: u32,
    bg: u32,
    border: u32,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let p = scale.max(1.0);

    // 投影包络先并进脏区：左右外扩 3p、底部因向下偏移再多留 2p。
    canvas.mark_dirty(x - p * 3.0 - 2.0, y - 2.0, w + p * 6.0 + 4.0, h + p * 9.0 + 4.0);
    // 外层散得开、向下偏移大；内层贴着底材。两层叠出柔和的悬浮感。
    pool::with_path(|path| {
        rounded_path(path, x - p * 3.0, y + p * 2.0, w + p * 6.0, h + p * 6.0, radius + p * 3.0);
        pool::with_brush(shadow_far, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });
    pool::with_path(|path| {
        rounded_path(path, x - p * 1.5, y + p, w + p * 3.0, h + p * 3.0, radius + p * 1.5);
        pool::with_brush(shadow_near, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });

    // 底材
    canvas.mark_dirty(x - 2.0, y - 2.0, w + 4.0, h + 4.0);
    pool::with_path(|path| {
        rounded_path(path, x, y, w, h, radius);
        pool::with_brush(bg, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });

    // 完整一圈描边：线宽 1px、路径内收半格压在边缘，圆角处不裂。
    pool::with_path(|path| {
        rounded_path(path, x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius);
        pool::with_pen(border, 1.0, |pen| unsafe {
            let _ = GdipDrawPath(canvas.graphics, pen, path);
        });
    });
}

/// 圆头圆角的折线：开始菜单的折叠箭头用它，比两段独立线段少一个拐角豁口。
pub fn polyline(canvas: &Canvas, points: &[(f32, f32)], color: u32, width: f32) {
    if points.len() < 2 {
        return;
    }
    let (mut x0, mut y0) = (f32::MAX, f32::MAX);
    let (mut x1, mut y1) = (f32::MIN, f32::MIN);
    for (x, y) in points {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }
    let pad = width + 2.0;
    canvas.set_dirty(x0 - pad, y0 - pad, x1 - x0 + pad * 2.0, y1 - y0 + pad * 2.0);

    // 画笔不借池：圆头/圆角属性会留在池里的对象上，影响同样宽度的其他直线。
    let mut pen: *mut GpPen = std::ptr::null_mut();
    if !status_ok(unsafe { GdipCreatePen1(color, width, UnitPixel, &mut pen) }) {
        return;
    }
    let pts: Vec<Point> =
        points.iter().map(|(x, y)| Point { X: x.round() as i32, Y: y.round() as i32 }).collect();
    unsafe {
        let _ = GdipSetPenStartCap(pen, LineCapRound);
        let _ = GdipSetPenEndCap(pen, LineCapRound);
        let _ = GdipSetPenLineJoin(pen, LineJoinRound);
        let _ = GdipDrawLinesI(canvas.graphics, pen, pts.as_ptr(), pts.len() as i32);
        let _ = GdipDeletePen(pen);
    }
}

//! 面板级绘制原语：圆角矩形渐变填充 / 描边、圆头折线。
//!
//! 放在 Canvas 之外，是因为 canvas.rs 已经到拆分上限，而这里都是「偶尔用一次」的
//! 装饰性原语（每个面板一帧才几笔），不值得往通用画布接口里塞。

use super::*;
use crate::render::pool;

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
    let rect = RectF { X: x, Y: y, Width: w, Height: h };
    pool::with_path(|path| {
        rounded_path(path, x, y, w, h, radius);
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

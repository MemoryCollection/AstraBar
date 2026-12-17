//! 拟态主题绘制：比玻璃更饱和的彩色底材 + 冷暖辉光 + 更强高光 + 亮描边。
//!
//! 与玻璃共用 `paint` 的轮廓路径和裁剪辅助，差别只在叠的层数与配色。
//! 胶囊与 Dock 都走这里，同一套观感由 `palette` 的明暗取值保证。

use super::*;
use crate::palette;
use crate::render::paint::GlassShape;
use crate::render::pool;

// 高光尾端与图标底板投影：与玻璃同值，深浅通用，留作模块内常量。
const SHEEN_BOTTOM: u32 = 0x00FFFFFF;
const SHADOW_OUTER: u32 = 0x1C000000;
const SHADOW_NEAR: u32 = 0x40000000;

/// 沿路径做水平渐变；冷暖辉光靠左冷右暖的叠色做出参考图那种通透过渡。
fn fill_path_horizontal(
    canvas: &Canvas,
    path: *mut GpPath,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    left: u32,
    right: u32,
) {
    let rect = RectF { X: x, Y: y, Width: w, Height: h.max(1.0) };
    let mut brush: *mut GpLineGradient = std::ptr::null_mut();
    let status = unsafe {
        GdipCreateLineBrushFromRect(
            &rect,
            left,
            right,
            LinearGradientModeHorizontal,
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

/// 拟态面板：彩色底材 + 冷暖辉光 + 顶部强高光 + 亮白描边。
/// 轮廓、参数与玻璃面板一致，切换主题时外形不会漂移。
/// 收起态胶囊与 Dock 走这里；展开态胶囊走 `morphism_panel_solid`。
#[allow(clippy::too_many_arguments)]
pub fn morphism_panel(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    shape: GlassShape,
    scale: f32,
    highlight_h: f32,
) {
    morphism_panel_with_fill(
        canvas,
        x,
        y,
        w,
        h,
        shape,
        scale,
        highlight_h,
        palette::morphism_fill_top(),
        palette::morphism_fill_bottom(),
    );
}

/// 展开态拟态面板：底材沿用 morphism_fill 令牌的 RGB 但 α 提到 FF。
/// 大面积半透明会让下层窗口内容透到正文后面，展开态必须实底；
/// 辉光与高光叠在不透明底材上，观感不变。
pub fn morphism_panel_solid(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    shape: GlassShape,
    scale: f32,
    highlight_h: f32,
) {
    morphism_panel_with_fill(
        canvas,
        x,
        y,
        w,
        h,
        shape,
        scale,
        highlight_h,
        palette::morphism_fill_top_solid(),
        palette::morphism_fill_bottom_solid(),
    );
}

#[allow(clippy::too_many_arguments)]
fn morphism_panel_with_fill(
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
    canvas.mark_dirty(x - 3.0, y - 3.0, w + 6.0, h + 10.0);
    let inset = scale.max(1.0);
    let highlight_h = highlight_h.clamp(inset * 2.0, h);

    // 底材：冷蓝紫到暖粉的竖直渐变，比玻璃的灰阶更饱和。
    pool::with_path(|path| {
        paint::build_glass_path(path, x, y, w, h, shape);
        paint::fill_path_vertical(canvas, path, x, y, w, h, fill_top, fill_bottom);
    });

    // 冷暖辉光：水平叠加一层半透明蓝→粉，做出玻璃拟态的光影过渡。
    let state = paint::push_intersect_clip(canvas, x, y, w, h);
    pool::with_path(|path| {
        paint::build_glass_path(path, x, y, w, h, shape);
        fill_path_horizontal(
            canvas,
            path,
            x,
            y,
            w,
            h,
            palette::morphism_glow_cool(),
            palette::morphism_glow_warm(),
        );
    });
    paint::pop_intersect_clip(canvas, state);

    // 顶部强高光：比玻璃铺得更开，让面板有明确的玻璃厚度与反光。
    let sheen_h = (highlight_h * 1.4).min(h);
    let state = paint::push_intersect_clip(canvas, x, y, w, sheen_h);
    pool::with_path(|path| {
        paint::build_glass_path(path, x, y, w, h, shape);
        paint::fill_path_vertical(canvas, path, x, y, w, sheen_h, palette::morphism_sheen_top(), SHEEN_BOTTOM);
    });
    paint::pop_intersect_clip(canvas, state);

    // 描边往里收一格，亮白整圈 + 上沿更亮一条，整条线落在窗口内。
    let inner = paint::inset_shape(shape, inset);
    let ix = x + inset;
    let iy = y + inset;
    let iw = (w - inset * 2.0).max(1.0);
    let ih = (h - inset * 2.0).max(1.0);
    pool::with_path(|path| {
        paint::build_glass_path(path, ix, iy, iw, ih, inner);
        pool::with_pen(palette::morphism_edge(), inset, |pen| unsafe {
            let _ = GdipDrawPath(canvas.graphics, pen, path);
        });
    });
    let state = paint::push_intersect_clip(canvas, x, y, w, highlight_h);
    pool::with_path(|path| {
        paint::build_glass_path(path, ix, iy, iw, ih, inner);
        pool::with_pen(palette::morphism_top_edge(), inset * 1.2, |pen| unsafe {
            let _ = GdipDrawPath(canvas.graphics, pen, path);
        });
    });
    paint::pop_intersect_clip(canvas, state);
}

/// 拟态图标底板：半透明亮底板 + 两层柔和投影 + 顶部高光条。
/// Dock 图标与胶囊悬停芯片共用，保持「浮在彩色面板上」的观感。
#[allow(clippy::too_many_arguments)]
pub fn morphism_icon_tile(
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
    canvas.mark_dirty(x - pad * 3.0, y - pad * 3.0, w + pad * 6.0, h + pad * 8.0);

    // 外层散得开、内层贴着底板，两层叠出柔和的浮起感。
    pool::with_path(|path| {
        paint::rounded_path(path, x - pad, y - pad, w + pad * 2.0, h + pad * 2.0, radius + pad);
        pool::with_brush(SHADOW_OUTER, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });
    pool::with_path(|path| {
        paint::rounded_path(path, x - pad * 0.5, y, w + pad, h + pad, radius + pad * 0.5);
        pool::with_brush(SHADOW_NEAR, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });

    let color = if highlighted { palette::morphism_tile_hover() } else { palette::morphism_tile() };
    pool::with_path(|path| {
        paint::rounded_path(path, x, y, w, h, radius);
        pool::with_brush(color, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });

    // 顶部一条高光，强化玻璃厚度；裁剪在上半部，不铺满整块底板。
    let sheen_h = (h * 0.45).max(1.0);
    let state = paint::push_intersect_clip(canvas, x, y, w, sheen_h);
    pool::with_path(|path| {
        paint::rounded_path(path, x, y, w, h, radius);
        paint::fill_path_vertical(canvas, path, x, y, w, sheen_h, palette::morphism_sheen_top(), SHEEN_BOTTOM);
    });
    paint::pop_intersect_clip(canvas, state);
}

/// 浮层拟态卡片：保留 `float_card` 的双层下偏移投影与脏区约定，
/// 底材换成拟态的彩色渐变 + 冷暖辉光 + 亮描边，供通知横幅按主题选用。
/// 各层颜色由调用方按动画 alpha 处理，这里只负责几何与叠层。
#[allow(clippy::too_many_arguments)]
pub fn morphism_card(
    canvas: &Canvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    scale: f32,
    shadow_far: u32,
    shadow_near: u32,
    bg_top: u32,
    bg_bottom: u32,
    glow_cool: u32,
    glow_warm: u32,
    edge: u32,
    top_edge: u32,
    sheen_top: u32,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let p = scale.max(1.0);

    // 投影包络并入脏区：左右外扩、底部因下偏移多留，别覆盖前面已落的墨。
    canvas.mark_dirty(x - p * 3.0 - 2.0, y - 2.0, w + p * 6.0 + 4.0, h + p * 9.0 + 4.0);
    pool::with_path(|path| {
        paint::rounded_path(path, x - p * 3.0, y + p * 2.0, w + p * 6.0, h + p * 6.0, radius + p * 3.0);
        pool::with_brush(shadow_far, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });
    pool::with_path(|path| {
        paint::rounded_path(path, x - p * 1.5, y + p, w + p * 3.0, h + p * 3.0, radius + p * 1.5);
        pool::with_brush(shadow_near, |brush| unsafe {
            let _ = GdipFillPath(canvas.graphics, brush, path);
        });
    });

    // 底材：冷蓝紫到暖粉的竖直渐变，比经典卡片的纯色更饱和。
    canvas.mark_dirty(x - 2.0, y - 2.0, w + 4.0, h + 4.0);
    pool::with_path(|path| {
        paint::rounded_path(path, x, y, w, h, radius);
        paint::fill_path_vertical(canvas, path, x, y, w, h, bg_top, bg_bottom);
    });
    // 冷暖辉光：水平叠一层半透明蓝→粉，做出玻璃拟态的光影过渡。
    let state = paint::push_intersect_clip(canvas, x, y, w, h);
    pool::with_path(|path| {
        paint::rounded_path(path, x, y, w, h, radius);
        fill_path_horizontal(canvas, path, x, y, w, h, glow_cool, glow_warm);
    });
    paint::pop_intersect_clip(canvas, state);

    // 顶部高光：裁在上沿一小段，给卡片玻璃厚度；横幅较高，高光按比例取。
    let sheen_h = (h * 0.42).max(1.0);
    let state = paint::push_intersect_clip(canvas, x, y, w, sheen_h);
    pool::with_path(|path| {
        paint::rounded_path(path, x, y, w, h, radius);
        paint::fill_path_vertical(canvas, path, x, y, w, sheen_h, sheen_top, SHEEN_BOTTOM);
    });
    paint::pop_intersect_clip(canvas, state);

    // 亮白描边整圈；上沿再压一条更亮的线，和胶囊/Dock 的拟态观感一致。
    pool::with_path(|path| {
        paint::rounded_path(path, x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius);
        pool::with_pen(edge, p.max(1.0), |pen| unsafe {
            let _ = GdipDrawPath(canvas.graphics, pen, path);
        });
    });
    let state = paint::push_intersect_clip(canvas, x, y, w, h * 0.5);
    pool::with_path(|path| {
        paint::rounded_path(path, x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius);
        pool::with_pen(top_edge, p.max(1.5), |pen| unsafe {
            let _ = GdipDrawPath(canvas.graphics, pen, path);
        });
    });
    paint::pop_intersect_clip(canvas, state);
}

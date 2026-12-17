#![allow(unused_imports)]
//! GDI+ 自绘：32bpp DIB + UpdateLayeredWindow，全部自己画。
//! 不依赖 Slint / Skia / WebView，内存只有一个 DIB 和几个 GDI+ 对象。

use std::ffi::c_void;

use astrabar::core::tray::IconPixels;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP,
    HDC, HGDIOBJ, SRCCOPY,
};
use windows::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipAddPathBezier, GdipAddPathLine, GdipClosePathFigure,
    GdipCreateBitmapFromHICON, GdipCreateBitmapFromScan0, GdipCreateLineBrushFromRect,
    GdipCloneImage, GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreatePath, GdipCreatePen1,
    GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDisposeImage, GdipDrawCurve2I, GdipDrawImageRectI, GdipDrawLineI,
    GdipDrawLinesI, GdipDrawPath, GdipDrawString, GdipFillEllipseI, GdipFillPath,
    GdipFillPolygonI, GdipFillRectangle, GdipFlush,
    GdipGetImageGraphicsContext, GdipGraphicsClear, GdipMeasureString, GdipResetClip,
    GdipResetPath, GdipRestoreGraphics, GdipSaveGraphics, GdipSetClipRectI,
    GdipSetCompositingMode, GdipSetInterpolationMode,
    FillModeWinding, CombineModeIntersect, CompositingModeSourceCopy, CompositingModeSourceOver,
    GdipSetPenEndCap, GdipSetPenLineJoin, GdipSetPenStartCap,
    GdipSetSmoothingMode, GdipSetStringFormatAlign, GdipSetStringFormatLineAlign,
    GdipSetStringFormatTrimming, GdipSetTextRenderingHint, FlushIntentionSync, RectF,
    FontStyleBold, FontStyleRegular, GdiplusStartup, GdiplusStartupInput, GpBitmap, GpBrush,
    GpFont, GpFontFamily, GpGraphics, GpImage, GpLineGradient, GpPath, GpPen, GpSolidFill,
    GpStringFormat, InterpolationModeHighQualityBicubic, LineCapRound, LineJoinRound,
    LinearGradientModeHorizontal, LinearGradientModeVertical, Point, SmoothingModeAntiAlias,
    StringAlignmentCenter,
    StringAlignmentNear, StringTrimmingEllipsisCharacter, TextRenderingHintClearTypeGridFit,
    UnitPixel, WrapModeTile,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, HICON, ULW_ALPHA};

pub type RenderResult<T> = Result<T, String>;

// windows-rs 没有导出 GDI+ 的 PixelFormat32bpp* 常量，这里按 Gdipluspixelformats.h 计算。
const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;

fn status_ok(status: windows::Win32::Graphics::GdiPlus::Status) -> bool {
    status.0 == 0
}

// ---- split modules ----
mod anim;
mod bitmap;
mod canvas;
mod fonts;
mod gdi;
pub mod layout_cache;
pub mod morphism;
pub mod paint;
mod pool;
#[cfg(test)]
mod glass_preview;
#[cfg(test)]
mod tests;

pub use anim::*;
pub use bitmap::*;
pub use canvas::*;
pub use fonts::*;
pub use gdi::*;

/// 退出时释放 GDI+ 对象；必须在 gdiplus_shutdown 之前调用。
pub fn drain_gdi_pool() {
    pool::drain();
    // 字体缓存同样持有 GDI+ 对象，thread_local 析构晚于 shutdown。
    fonts::drain_font_cache();
}

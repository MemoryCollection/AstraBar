//! 面板自绘底座：32bpp DIB + GDI+ + UpdateLayeredWindow。
//! 只保留快速设置需要的原语，字体/画刷都是本进程独占，退出时按序释放。

use crate::layout::Rect;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipAddPathLine, GdipClosePathFigure, GdipCreateBitmapFromScan0,
    GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreatePath, GdipCreatePen1,
    GdipCreateSolidFill, GdipCreateStringFormat, GdipDeleteBrush, GdipDeleteFont, GdipResetClip,
    GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen,
    GdipDeleteStringFormat, GdipDisposeImage, GdipDrawPath, GdipDrawString, GdipFillEllipseI,
    GdipFillPath, GdipFillPolygonI, GdipFillRectangle, GdipFlush, GdipGetImageGraphicsContext,
    GdipGraphicsClear, GdipMeasureString, GdipSetClipRectI, GdipSetPenEndCap, GdipSetPenStartCap,
    GdipSetSmoothingMode, GdipSetStringFormatAlign, GdipSetStringFormatLineAlign,
    GdipSetTextRenderingHint, FillModeWinding, FlushIntentionSync, GdiplusStartup,
    GdiplusStartupInput, GpBitmap, GpBrush, GpFont, GpFontFamily, GpGraphics, GpImage, GpPath,
    GpStringFormat, LineCapRound, Point, RectF, SmoothingModeAntiAlias,
    StringAlignment, StringAlignmentCenter, StringAlignmentNear, TextRenderingHintClearTypeGridFit,
    UnitPixel,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;

type RenderResult<T> = Result<T, String>;

fn ok(status: windows::Win32::Graphics::GdiPlus::Status) -> bool {
    status.0 == 0
}

pub fn gdiplus_startup() -> RenderResult<usize> {
    let input = GdiplusStartupInput {
        GdiplusVersion: 1,
        DebugEventCallback: 0,
        SuppressBackgroundThread: Default::default(),
        SuppressExternalCodecs: Default::default(),
    };
    let mut token = 0usize;
    if !ok(unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) }) {
        return Err("GdiplusStartup 失败".into());
    }
    Ok(token)
}

pub fn gdiplus_shutdown(token: usize) {
    unsafe { windows::Win32::Graphics::GdiPlus::GdiplusShutdown(token) };
}

/// CSS 令牌名的 GDI 取值；缺名用洋红兜底，缺色一眼可见。
pub fn color(name: &str, light: bool) -> u32 {
    astrabar_tokens::argb(name, light).unwrap_or(0xFFFF00FF)
}

pub struct Canvas {
    width: i32,
    height: i32,
    mem_dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    bitmap: *mut GpBitmap,
    graphics: *mut GpGraphics,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> RenderResult<Self> {
        unsafe {
            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.0.is_null() {
                return Err("CreateCompatibleDC 失败".into());
            }
            let mut info = BITMAPINFO::default();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut raw = std::ptr::null_mut();
            let dib = CreateDIBSection(Some(mem_dc), &info, DIB_RGB_COLORS, &mut raw, None, 0)
                .map_err(|e| format!("CreateDIBSection 失败：{e}"))?;
            if raw.is_null() {
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                return Err("DIB 位为空".into());
            }
            let old = SelectObject(mem_dc, HGDIOBJ(dib.0));
            let mut bitmap = std::ptr::null_mut();
            if !ok(GdipCreateBitmapFromScan0(
                width,
                height,
                width * 4,
                PIXEL_FORMAT_32BPP_ARGB,
                Some(raw as *const u8),
                &mut bitmap,
            )) || bitmap.is_null()
            {
                SelectObject(mem_dc, old);
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                return Err("GdipCreateBitmapFromScan0 失败".into());
            }
            let mut graphics = std::ptr::null_mut();
            if !ok(GdipGetImageGraphicsContext(bitmap as *mut GpImage, &mut graphics))
                || graphics.is_null()
            {
                GdipDisposeImage(bitmap as *mut GpImage);
                SelectObject(mem_dc, old);
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                return Err("GdipGetImageGraphicsContext 失败".into());
            }
            let _ = GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            let _ = GdipSetTextRenderingHint(graphics, TextRenderingHintClearTypeGridFit);
            Ok(Self {
                width,
                height,
                mem_dc,
                dib,
                old,
                bits: raw as *mut u8,
                bitmap,
                graphics,
            })
        }
    }

    pub fn clear(&self) {
        unsafe { GdipGraphicsClear(self.graphics, 0) };
    }

    /// Wi-Fi 列表滚动区裁剪：超出视口的条目不能画到卡片页脚上。
    pub fn push_clip(&self, r: Rect) {
        unsafe {
            GdipSetClipRectI(
                self.graphics,
                r.x.round() as i32,
                r.y.round() as i32,
                r.w.round() as i32,
                r.h.round() as i32,
                windows::Win32::Graphics::GdiPlus::CombineModeReplace,
            );
        }
    }

    pub fn pop_clip(&self) {
        unsafe { GdipResetClip(self.graphics) };
    }

    /// GDI+ 写的是非预乘 ARGB；分层窗要求预乘，整块 DIB 逐像素过一遍。
    pub fn present(&self, hwnd: HWND) {
        unsafe {
            for i in 0..(self.width * self.height) as usize {
                let p = self.bits.add(i * 4);
                let a = *p.add(3) as u32;
                if a == 0 || a == 255 {
                    continue;
                }
                *p = (*p as u32 * a / 255) as u8;
                *p.add(1) = (*p.add(1) as u32 * a / 255) as u8;
                *p.add(2) = (*p.add(2) as u32 * a / 255) as u8;
            }
            let _ = GdipFlush(self.graphics, FlushIntentionSync);
            let size = SIZE { cx: self.width, cy: self.height };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: 0,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 1,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                None,
                Some(&size),
                Some(self.mem_dc),
                Some(&src),
                windows::Win32::Foundation::COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }

    fn rounded_path(&self, r: Rect, radius: f32) -> *mut GpPath {
        let mut path = std::ptr::null_mut();
        unsafe {
            if !ok(GdipCreatePath(FillModeWinding, &mut path)) || path.is_null() {
                return std::ptr::null_mut();
            }
            let d = (radius.max(0.5) * 2.0).min(r.w.max(1.0)).min(r.h.max(1.0));
            GdipAddPathArc(path, r.x, r.y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, r.x + r.w - d, r.y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, r.x + r.w - d, r.y + r.h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, r.x, r.y + r.h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
        path
    }

    pub fn fill_rounded(&self, r: Rect, radius: f32, fill: u32) {
        let path = self.rounded_path(r, radius);
        if path.is_null() {
            return;
        }
        unsafe {
            let mut brush = std::ptr::null_mut();
            if ok(GdipCreateSolidFill(fill, &mut brush)) && !brush.is_null() {
                GdipFillPath(self.graphics, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn outline_rounded(&self, r: Rect, radius: f32, stroke: u32, width: f32) {
        let path = self.rounded_path(r, radius);
        if path.is_null() {
            return;
        }
        unsafe {
            let mut pen = std::ptr::null_mut();
            if ok(GdipCreatePen1(stroke, width, UnitPixel, &mut pen)) && !pen.is_null() {
                GdipDrawPath(self.graphics, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    pub fn rect(&self, r: Rect, fill: u32) {
        unsafe {
            let mut brush = std::ptr::null_mut();
            if ok(GdipCreateSolidFill(fill, &mut brush)) && !brush.is_null() {
                GdipFillRectangle(self.graphics, brush as *mut GpBrush, r.x, r.y, r.w, r.h);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    pub fn ellipse(&self, r: Rect, fill: u32) {
        unsafe {
            let mut brush = std::ptr::null_mut();
            if ok(GdipCreateSolidFill(fill, &mut brush)) && !brush.is_null() {
                GdipFillEllipseI(
                    self.graphics,
                    brush as *mut GpBrush,
                    r.x.round() as i32,
                    r.y.round() as i32,
                    r.w.max(1.0).round() as i32,
                    r.h.max(1.0).round() as i32,
                );
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    pub fn polygon(&self, pts: &[(f32, f32)], fill: u32) {
        if pts.len() < 3 {
            return;
        }
        let points: Vec<Point> = pts
            .iter()
            .map(|(x, y)| Point { X: x.round() as i32, Y: y.round() as i32 })
            .collect();
        unsafe {
            let mut brush = std::ptr::null_mut();
            if ok(GdipCreateSolidFill(fill, &mut brush)) && !brush.is_null() {
                GdipFillPolygonI(
                    self.graphics,
                    brush as *mut GpBrush,
                    points.as_ptr(),
                    points.len() as i32,
                    windows::Win32::Graphics::GdiPlus::FillModeWinding,
                );
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, stroke: u32, width: f32) {
        unsafe {
            let mut path = std::ptr::null_mut();
            if !ok(GdipCreatePath(FillModeWinding, &mut path)) || path.is_null() {
                return;
            }
            GdipAddPathLine(
                path,
                x1.round(),
                y1.round(),
                x2.round(),
                y2.round(),
            );
            let mut pen = std::ptr::null_mut();
            if ok(GdipCreatePen1(stroke, width, UnitPixel, &mut pen)) && !pen.is_null() {
                GdipSetPenStartCap(pen, LineCapRound);
                GdipSetPenEndCap(pen, LineCapRound);
                GdipDrawPath(self.graphics, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    /// 以 (cx-r, cy-r, 2r, 2r) 为外接框画圆弧，角度与 GDI+ 一致（顺时针）。
    pub fn arc(&self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, stroke: u32, width: f32) {
        unsafe {
            let mut path = std::ptr::null_mut();
            if !ok(GdipCreatePath(FillModeWinding, &mut path)) || path.is_null() {
                return;
            }
            GdipAddPathArc(path, cx - r, cy - r, r * 2.0, r * 2.0, start, sweep);
            let mut pen = std::ptr::null_mut();
            if ok(GdipCreatePen1(stroke, width, UnitPixel, &mut pen)) && !pen.is_null() {
                GdipSetPenStartCap(pen, LineCapRound);
                GdipSetPenEndCap(pen, LineCapRound);
                GdipDrawPath(self.graphics, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    pub fn text(
        &self,
        text: &str,
        r: Rect,
        font: *mut GpFont,
        format: *mut GpStringFormat,
        fill: u32,
    ) {
        if text.is_empty() {
            return;
        }
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        unsafe {
            let mut brush = std::ptr::null_mut();
            if !ok(GdipCreateSolidFill(fill, &mut brush)) || brush.is_null() {
                return;
            }
            GdipDrawString(
                self.graphics,
                PCWSTR(wide.as_ptr()),
                (wide.len() - 1) as i32,
                font,
                &RectF { X: r.x, Y: r.y, Width: r.w, Height: r.h },
                format,
                brush as *const GpBrush,
            );
            GdipDeleteBrush(brush as *mut GpBrush);
        }
    }

    pub fn measure(&self, text: &str, font: *mut GpFont, format: *mut GpStringFormat) -> f32 {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        let layout = RectF { X: 0.0, Y: 0.0, Width: 4000.0, Height: 200.0 };
        let mut box_rect = RectF::default();
        let status = unsafe {
            GdipMeasureString(
                self.graphics,
                PCWSTR(wide.as_ptr()),
                (wide.len() - 1) as i32,
                font,
                &layout,
                format,
                &mut box_rect,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok(status) { box_rect.Width } else { 0.0 }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.graphics.is_null() {
                GdipDeleteGraphics(self.graphics);
            }
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap as *mut GpImage);
            }
            SelectObject(self.mem_dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.dib.0));
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

pub struct Fonts {
    family: *mut GpFontFamily,
    pub title: *mut GpFont,
    pub head: *mut GpFont,
    pub body: *mut GpFont,
    pub small: *mut GpFont,
    pub tiny: *mut GpFont,
    pub format: *mut GpStringFormat,
    pub center: *mut GpStringFormat,
    pub top: *mut GpStringFormat,
}

impl Fonts {
    pub fn new(scale: f32) -> RenderResult<Self> {
        unsafe {
            let mut name: Vec<u16> = "Microsoft YaHei UI".encode_utf16().collect();
            name.push(0);
            let mut family = std::ptr::null_mut();
            if !ok(GdipCreateFontFamilyFromName(PCWSTR(name.as_ptr()), std::ptr::null_mut(), &mut family))
                || family.is_null()
            {
                return Err("字体族创建失败".into());
            }
            let make = |size: f32, style: i32| -> RenderResult<*mut GpFont> {
                let mut font = std::ptr::null_mut();
                if !ok(GdipCreateFont(family, size * scale, style, UnitPixel, &mut font))
                    || font.is_null()
                {
                    return Err("字体创建失败".into());
                }
                Ok(font)
            };
            let title = make(16.0, 1)?;
            let head = make(13.0, 1)?;
            let body = make(13.0, 0)?;
            let small = make(11.0, 0)?;
            let tiny = make(10.0, 0)?;
            let make_format = |align: StringAlignment| -> RenderResult<*mut GpStringFormat> {
                let mut format = std::ptr::null_mut();
                if !ok(GdipCreateStringFormat(0, 0, &mut format)) || format.is_null() {
                    return Err("StringFormat 创建失败".into());
                }
                GdipSetStringFormatAlign(format, align);
                GdipSetStringFormatLineAlign(format, StringAlignmentCenter);
                Ok(format)
            };
            Ok(Self {
                family,
                title,
                head,
                body,
                small,
                tiny,
                format: make_format(StringAlignmentNear)?,
                center: make_format(StringAlignmentCenter)?,
                top: make_format(StringAlignmentNear)?,
            })
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for f in [self.title, self.head, self.body, self.small, self.tiny] {
                if !f.is_null() {
                    GdipDeleteFont(f);
                }
            }
            for f in [self.format, self.center, self.top] {
                if !f.is_null() {
                    GdipDeleteStringFormat(f);
                }
            }
            if !self.family.is_null() {
                GdipDeleteFontFamily(self.family);
            }
        }
    }
}

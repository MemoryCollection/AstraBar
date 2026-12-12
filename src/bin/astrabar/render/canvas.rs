use super::*;

/// 一个窗口的 32bpp 画布：DIB 内存由 GDI 分配，GDI+ 直接画进去。
pub struct Canvas {
    pub hwnd: HWND,
    pub width: i32,
    pub height: i32,
    pub mem_dc: HDC,
    pub dib: HBITMAP,
    pub old_object: HGDIOBJ,
    pub bits: *mut u8,
    pub bitmap: *mut GpBitmap,
    pub graphics: *mut GpGraphics,
    /// 本帧落墨的包围盒 (x, y, w, h)。clear() 清空，绘制原语做并集，
    /// present() 只对这块区域预乘；未落墨的空帧整个跳过逐像素循环。
    /// Canvas 按共享引用传给各绘制模块，用 Cell 做内部可变。
    dirty: std::cell::Cell<Option<(i32, i32, i32, i32)>>,
}

impl Canvas {
    pub fn new(hwnd: HWND, width: i32, height: i32) -> RenderResult<Self> {
        unsafe {
            let mem_dc = CreateCompatibleDC(None);
            if mem_dc.0.is_null() {
                return Err("CreateCompatibleDC failed".into());
            }

            let mut info = BITMAPINFO::default();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down，和 GDI+ 扫描行一致
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = match CreateDIBSection(Some(mem_dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(bitmap) => bitmap,
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    return Err(format!("CreateDIBSection failed: {e}"));
                }
            };
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                return Err("CreateDIBSection returned null bits".into());
            }
            let old_object = SelectObject(mem_dc, HGDIOBJ(dib.0));

            let mut bitmap = std::ptr::null_mut();
            let status = GdipCreateBitmapFromScan0(
                width,
                height,
                width * 4,
                PIXEL_FORMAT_32BPP_ARGB,
                Some(bits as *const u8),
                &mut bitmap,
            );
            if !status_ok(status) || bitmap.is_null() {
                SelectObject(mem_dc, old_object);
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                return Err("GdipCreateBitmapFromScan0 failed".into());
            }

            let mut graphics = std::ptr::null_mut();
            let status = GdipGetImageGraphicsContext(bitmap as *mut GpImage, &mut graphics);
            if !status_ok(status) || graphics.is_null() {
                let _ = GdipDisposeImage(bitmap as *mut GpImage);
                SelectObject(mem_dc, old_object);
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                return Err("GdipGetImageGraphicsContext failed".into());
            }

            let _ = GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            let _ = GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            let _ = GdipSetTextRenderingHint(graphics, TextRenderingHintClearTypeGridFit);

            Ok(Self {
                hwnd,
                width,
                height,
                mem_dc,
                dib,
                old_object,
                bits: bits as *mut u8,
                bitmap,
                graphics,
                dirty: std::cell::Cell::new(None),
            })
        }
    }

    /// 当前 DIB 尺寸；WM_SIZE 用它判断是否需要重建，避免重复分配整块位图。
    pub fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    pub fn clear(&self) {
        unsafe {
            let _ = GdipGraphicsClear(self.graphics, 0x00000000);
        }
        // 整块清成 alpha=0 后，本帧落墨区从零开始累计。
        self.dirty.set(None);
    }

    /// 只把一块矩形擦成透明（不清整块画布），供动画期局部重绘用。
    /// 必须切到 SourceCopy：默认 SourceOver 下 alpha=0 的笔刷等于什么都不画，
    /// 擦不掉上一帧的墨迹。clip 先由调用方 push_clip 限定。
    pub fn clear_region(&self, x: f32, y: f32, w: f32, h: f32) {
        unsafe {
            let _ = GdipSetCompositingMode(self.graphics, CompositingModeSourceCopy);
            super::pool::with_brush(0x00000000, |brush| {
                let _ = GdipFillRectangle(self.graphics, brush, x, y, w, h);
            });
            let _ = GdipSetCompositingMode(self.graphics, CompositingModeSourceOver);
        }
    }

    /// 局部重绘后用调用方算好的精确脏区**覆盖**累计脏区。
    /// 与 mark_dirty 的区别：不加抗锯齿余量、直接替换——clip 已精确限定
    /// 落墨范围，多留余量会把上一帧已预乘、本帧没重画的半透明像素再乘一次（发黑）。
    pub fn set_dirty(&self, x: f32, y: f32, w: f32, h: f32) {
        let x0 = x.floor() as i32;
        let y0 = y.floor() as i32;
        let x1 = (x + w).ceil() as i32;
        let y1 = (y + h).ceil() as i32;
        let x0 = x0.clamp(0, self.width);
        let y0 = y0.clamp(0, self.height);
        let x1 = x1.clamp(x0, self.width);
        let y1 = y1.clamp(y0, self.height);
        if x1 > x0 && y1 > y0 {
            self.dirty.set(Some((x0, y0, x1 - x0, y1 - y0)));
        }
    }

    /// 把一个绘制原语的声明范围并进脏区。抗锯齿会往外渗 1~2px，
    /// 四边各加 2px 余量保证预乘覆盖到每一粒渗出的像素。
    fn mark_dirty(&self, x: f32, y: f32, w: f32, h: f32) {
        let margin = 2;
        let x0 = (x.floor() as i32 - margin).max(0);
        let y0 = (y.floor() as i32 - margin).max(0);
        let x1 = ((x + w).ceil() as i32 + margin).min(self.width);
        let y1 = ((y + h).ceil() as i32 + margin).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.dirty.set(Some(match self.dirty.get() {
            None => (x0, y0, x1 - x0, y1 - y0),
            Some((dx, dy, dw, dh)) => {
                let nx0 = dx.min(x0);
                let ny0 = dy.min(y0);
                let nx1 = (dx + dw).max(x1);
                let ny1 = (dy + dh).max(y1);
                (nx0, ny0, nx1 - nx0, ny1 - ny0)
            }
        }));
    }

    fn union_points_dirty(&self, points: &[(f32, f32)], stroke: f32) {
        let Some((first, rest)) = points.split_first() else { return };
        let mut x0 = first.0;
        let mut y0 = first.1;
        let mut x1 = first.0;
        let mut y1 = first.1;
        for (x, y) in rest {
            x0 = x0.min(*x);
            y0 = y0.min(*y);
            x1 = x1.max(*x);
            y1 = y1.max(*y);
        }
        self.mark_dirty(x0 - stroke, y0 - stroke, x1 - x0 + stroke * 2.0, y1 - y0 + stroke * 2.0);
    }

    /// 把 GDI+ 直写的 ARGB 转成 UpdateLayeredWindow 需要的预乘 alpha。
    /// 只处理传入区域；DIB 的扫描行仍是 self.width。
    fn premultiply_region(&self, x: i32, y: i32, w: i32, h: i32) {
        astrabar::perf_scope!("render.premultiply");
        unsafe {
            for row in y..y + h {
                let row_base = self.bits.add(((row * self.width + x) * 4) as usize);
                for col in 0..w {
                    let p = row_base.add((col * 4) as usize);
                    let a = *p.add(3) as u32;
                    if a == 0 || a == 255 {
                        continue;
                    }
                    *p = ((*p as u32 * a) / 255) as u8;
                    *p.add(1) = ((*p.add(1) as u32 * a) / 255) as u8;
                    *p.add(2) = ((*p.add(2) as u32 * a) / 255) as u8;
                }
            }
        }
    }

    pub fn present(&self, width: i32, height: i32) {
        astrabar::perf_scope!("render.present");
        // 本帧没落墨（只有 clear 的空帧）：画布整体 alpha=0，
        // 逐像素预乘循环没有任何工作可做，直接跳过；ULW 照常提交。
        match self.dirty.get() {
            None => {}
            Some((x, y, w, h)) => self.premultiply_region(x, y, w, h),
        }
        unsafe {
            let _ = GdipFlush(self.graphics, FlushIntentionSync);
            let size = SIZE { cx: width, cy: height };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: 0, // AC_SRC_OVER
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: 1, // AC_SRC_ALPHA
            };
            let _ = UpdateLayeredWindow(
                self.hwnd,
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

    /// 普通窗口（设置页）用 BitBlt 把画布贴上，不走 UpdateLayeredWindow。
    /// 画布本身每次都铺满不透明底色，所以不需要预乘 alpha。
    pub fn blit(&self, width: i32, height: i32) {
        unsafe {
            let _ = GdipFlush(self.graphics, FlushIntentionSync);
            let dc = GetDC(Some(self.hwnd));
            if !dc.0.is_null() {
                let _ = BitBlt(dc, 0, 0, width, height, Some(self.mem_dc), 0, 0, SRCCOPY);
                let _ = ReleaseDC(Some(self.hwnd), dc);
            }
        }
    }

    /// 设置页滚动区裁剪：超出内容区的控件不画到侧栏/页脚上。
    pub fn push_clip(&self, x: f32, y: f32, w: f32, h: f32) {
        unsafe {
            let _ = GdipSetClipRectI(
                self.graphics,
                x.round() as i32,
                y.round() as i32,
                w.round() as i32,
                h.round() as i32,
                windows::Win32::Graphics::GdiPlus::CombineModeReplace,
            );
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            let _ = GdipResetClip(self.graphics);
        }
    }

    /// 实心矩形，Dock 里画分组分隔线用。
    pub fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        self.mark_dirty(x, y, w, h);
        super::pool::with_brush(color, |brush| unsafe {
            let _ = GdipFillRectangle(self.graphics, brush, x, y, w, h);
        });
    }

    pub fn fill_rounded_rect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        self.mark_dirty(x, y, w, h);
        super::pool::with_path(|path| unsafe {
            super::paint::rounded_path(path, x, y, w, h, radius);
            super::pool::with_brush(color, |brush| {
                let _ = GdipFillPath(self.graphics, brush, path);
            });
        });
    }

    /// 吸顶胶囊外形：顶边铺满贴住屏幕顶，两角内凹收肩，底部大圆角。
    /// 参考 Fuyu：像一块挂在屏幕顶边的黑色小岛，顶部比主体略宽。
    pub fn fill_sticky_capsule(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        shoulder_w: f32,
        shoulder_h: f32,
        bottom_r: f32,
        color: u32,
    ) {
        self.mark_dirty(x, y, w, h);
        super::pool::with_path(|path| unsafe {
            let sw = shoulder_w.min(w / 3.0).max(1.0);
            let sh = shoulder_h.min(h / 3.0).max(1.0);
            let br = bottom_r.min((h - sh) / 2.0).max(1.0);

            // 顶边：贴住屏幕顶，整条铺满。
            let _ = GdipAddPathLine(path, x, y, x + w, y);
            // 右肩：从右上角快速内收到主体宽度（凹曲线，蓝底啃进来一点）。
            let _ = GdipAddPathBezier(
                path,
                x + w,
                y,
                x + w - sw * 0.5,
                y,
                x + w - sw,
                y + sh * 0.35,
                x + w - sw,
                y + sh,
            );
            let _ = GdipAddPathLine(path, x + w - sw, y + sh, x + w - sw, y + h - br);
            // 右下圆角。
            let d = br * 2.0;
            let _ = GdipAddPathArc(path, x + w - sw - d, y + h - d, d, d, 0.0, 90.0);
            let _ = GdipAddPathLine(path, x + w - sw - br, y + h, x + sw + br, y + h);
            // 左下圆角。
            let _ = GdipAddPathArc(path, x + sw, y + h - d, d, d, 90.0, 90.0);
            let _ = GdipAddPathLine(path, x + sw, y + h - br, x + sw, y + sh);
            // 左肩：凹曲线回到左上角。
            let _ = GdipAddPathBezier(
                path,
                x + sw,
                y + sh,
                x + sw,
                y + sh * 0.35,
                x + sw * 0.5,
                y,
                x,
                y,
            );
            let _ = GdipClosePathFigure(path);

            super::pool::with_brush(color, |brush| {
                let _ = GdipFillPath(self.graphics, brush, path);
            });
        });
    }

    /// 平滑折线（基数样条），逐小时气温曲线用。点少于两个时不画。
    pub fn draw_curve(&self, points: &[(f32, f32)], color: u32, width: f32, tension: f32) {
        if points.len() < 2 {
            return;
        }
        // 基数样条会在采样点包围盒外过冲（张力把曲线甩出相邻点连线），
        // 脏区按包围盒自身尺寸再外扩 30%，保证过冲像素也在预乘范围内。
        let mut x0 = f32::MAX;
        let mut y0 = f32::MAX;
        let mut x1 = f32::MIN;
        let mut y1 = f32::MIN;
        for (x, y) in points {
            x0 = x0.min(*x);
            y0 = y0.min(*y);
            x1 = x1.max(*x);
            y1 = y1.max(*y);
        }
        let bw = x1 - x0;
        let bh = y1 - y0;
        self.mark_dirty(x0 - bw * 0.3 - width, y0 - bh * 0.3 - width, bw + bw * 0.6 + width * 2.0, bh + bh * 0.6 + width * 2.0);
        let pts: Vec<Point> = points
            .iter()
            .map(|(x, y)| Point { X: x.round() as i32, Y: y.round() as i32 })
            .collect();
        super::pool::with_pen(color, width, |pen| unsafe {
            let _ = GdipDrawCurve2I(self.graphics, pen, pts.as_ptr(), pts.len() as i32, tension);
        });
    }

    /// 细直线：曲线图表的网格与基准线。
    pub fn draw_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        let (lx, rx) = if x1 <= x2 { (x1, x2) } else { (x2, x1) };
        let (ty, by) = if y1 <= y2 { (y1, y2) } else { (y2, y1) };
        self.mark_dirty(lx - width, ty - width, rx - lx + width * 2.0, by - ty + width * 2.0);
        super::pool::with_pen(color, width, |pen| unsafe {
            let _ = GdipDrawLineI(
                self.graphics,
                pen,
                x1.round() as i32,
                y1.round() as i32,
                x2.round() as i32,
                y2.round() as i32,
            );
        });
    }

    /// 实心多边形：曲线下方的淡色面积。
    pub fn fill_polygon(&self, points: &[(f32, f32)], color: u32) {
        if points.len() < 3 {
            return;
        }
        self.union_points_dirty(points, 0.0);
        let pts: Vec<Point> = points
            .iter()
            .map(|(x, y)| Point { X: x.round() as i32, Y: y.round() as i32 })
            .collect();
        super::pool::with_brush(color, |brush| unsafe {
            let _ = GdipFillPolygonI(
                self.graphics,
                brush,
                pts.as_ptr(),
                pts.len() as i32,
                windows::Win32::Graphics::GdiPlus::FillModeWinding,
            );
        });
    }

    /// 实心圆点：曲线上的采样点。
    pub fn draw_dot(&self, cx: f32, cy: f32, radius: f32, color: u32) {
        self.mark_dirty(cx - radius, cy - radius, radius * 2.0, radius * 2.0);
        let d = (radius * 2.0).max(1.0).round() as i32;
        super::pool::with_brush(color, |brush| unsafe {
            let _ = GdipFillEllipseI(
                self.graphics,
                brush,
                (cx - radius).round() as i32,
                (cy - radius).round() as i32,
                d,
                d,
            );
        });
    }

    pub fn draw_icon(&self, icon: &IconBitmap, x: f32, y: f32, size: f32) {
        self.mark_dirty(x, y, size, size);
        unsafe {
            let _ = GdipDrawImageRectI(
                self.graphics,
                icon.bitmap as *mut GpImage,
                x.round() as i32,
                y.round() as i32,
                size.round() as i32,
                size.round() as i32,
            );
        }
    }

    /// 量出文本宽度，胶囊按实际内容排版用。
    /// 返回 (墨迹宽度, 墨迹相对排版顶部的 y 偏移, 墨迹高度)。
    /// 胶囊首行用它把不同字号的字形中心线对齐，而不是只看固定行框。
    pub fn measure_text_bounds(
        &self,
        text: &str,
        font: *mut GpFont,
        format: *mut GpStringFormat,
    ) -> (f32, f32, f32) {
        use astrabar::core::support::perf as _perf;
        let perf_start = _perf::start_instant();
        let (result, hit) = super::layout_cache::get_or_compute(text, font, format, || {
            if text.is_empty() {
                return (0.0, 0.0, 0.0);
            }
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            wide.push(0);
            let layout = RectF { X: 0.0, Y: 0.0, Width: 2000.0, Height: 200.0 };
            let mut bbox = RectF::default();
            let status = unsafe {
                GdipMeasureString(
                    self.graphics,
                    PCWSTR(wide.as_ptr()),
                    (wide.len() - 1) as i32,
                    font,
                    &layout,
                    format,
                    &mut bbox,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if status_ok(status) {
                (bbox.Width, bbox.Y, bbox.Height)
            } else {
                (0.0, 0.0, 0.0)
            }
        });
        if let Some(start) = perf_start {
            let micros = start.elapsed().as_micros();
            // 只对真实 GDI+ 调用记原 tag，便于与基准数据直接对比。
            if hit {
                _perf::bump("render.measure_cache_hit", micros);
            } else {
                _perf::bump("render.measure_text_bounds", micros);
            }
        }
        result
    }

    pub fn measure_text(&self, text: &str, font: *mut GpFont, format: *mut GpStringFormat) -> f32 {
        self.measure_text_bounds(text, font, format).0
    }

    pub fn draw_text(
        &self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        font: *mut GpFont,
        format: *mut GpStringFormat,
        color: u32,
    ) {
        if text.is_empty() {
            return;
        }
        self.mark_dirty(x, y, w, h);
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        let rect = windows::Win32::Graphics::GdiPlus::RectF { X: x, Y: y, Width: w, Height: h };
        super::pool::with_brush(color, |brush| unsafe {
            let _ = GdipDrawString(
                self.graphics,
                PCWSTR(wide.as_ptr()),
                (wide.len() - 1) as i32,
                font,
                &rect,
                format,
                brush as *const GpBrush,
            );
        });
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.graphics.is_null() {
                let _ = GdipDeleteGraphics(self.graphics);
            }
            if !self.bitmap.is_null() {
                let _ = GdipDisposeImage(self.bitmap as *mut GpImage);
            }
            SelectObject(self.mem_dc, self.old_object);
            let _ = DeleteObject(HGDIOBJ(self.dib.0));
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

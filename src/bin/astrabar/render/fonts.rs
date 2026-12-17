use super::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::Arc;

/// 字体/格式对象的共享句柄。
///
/// 每个窗口（多屏 Dock ×N、胶囊、展开面板、设置页、开始菜单、横幅、右键菜单）
/// 过去各自 `Fonts::new()` 建一整套 GDI+ 字体 + StringFormat，同一 scale 下
/// 十几个对象重复创建。现在按 scale 缓存 `Arc<Inner>`，相同倍率的窗口共享
/// 同一批 GDI+ 对象；`Deref` 让所有 `fonts.body` / `fonts.format` 访问原样不变。
///
/// 生命周期：缓存与窗口都持有 Arc；最后一份释放时 `Inner::drop` 删对象。
/// **退出时必须在 gdiplus_shutdown 之前 `drain_font_cache()`**（同对象池的教训：
/// thread_local 析构晚于 GDI+ 关闭），见 `render::drain_gdi_pool()`。
#[derive(Clone)]
pub struct Fonts {
    inner: Arc<Inner>,
}

impl Deref for Fonts {
    type Target = Inner;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

pub struct Inner {
    pub family: *mut GpFontFamily,
    pub clock: *mut GpFont,
    pub body: *mut GpFont,
    pub body_bold: *mut GpFont,
    pub small: *mut GpFont,
    pub tiny: *mut GpFont,
    /// 通知横幅专用：卡片在右下角、阅读距离远，标题/正文/页脚各自加大一档。
    pub notice_title: *mut GpFont,
    pub notice_body: *mut GpFont,
    pub notice_footer: *mut GpFont,
    pub format: *mut GpStringFormat,
    /// 水平居中版本，用于空状态提示。
    pub center_format: *mut GpStringFormat,
    /// 顶部对齐版本，胶囊首行按实测墨迹边界对齐时用。
    pub top_format: *mut GpStringFormat,
}

// 缓存建在 UI 线程；字体里的裸指针不允许跨线程共享。
thread_local! {
    static FONT_CACHE: RefCell<HashMap<u32, Arc<Inner>>> = RefCell::new(HashMap::new());
}

/// 退出前清空缓存（窗口已先 drop，此处释放最后一份强引用并删 GDI+ 对象）。
pub fn drain_font_cache() {
    FONT_CACHE.with(|c| c.borrow_mut().clear());
}

impl Fonts {
    /// 字号是 96 DPI 下的物理像素，按 scale = dpi/96 放大，125% 缩放下才和其他程序一致。
    ///
    /// 相同 scale（量化到 1e-4）复用同一批字体；新对象创建时才清文本测量缓存
    /// （字体指针变了，旧测量结果不能再用）。命中缓存时不清——同一批指针继续有效。
    pub fn new(scale: f32) -> RenderResult<Self> {
        let scale = scale.clamp(0.75, 3.0);
        let key = (scale * 10_000.0).round() as u32;
        if let Some(hit) = FONT_CACHE.with(|c| c.borrow().get(&key).cloned()) {
            return Ok(Self { inner: hit });
        }
        super::layout_cache::clear();
        let inner = Arc::new(Inner::create(scale)?);
        FONT_CACHE.with(|c| {
            c.borrow_mut().insert(key, inner.clone());
        });
        Ok(Self { inner })
    }
}

impl Inner {
    fn create(scale: f32) -> RenderResult<Self> {
        unsafe {
            let family = create_family("Microsoft YaHei UI")
                .or_else(|| create_family("Segoe UI"))
                .ok_or("no usable font family")?;
            let clock = create_font(family, 16.0 * scale, FontStyleBold.0)?;
            let body = create_font(family, 12.0 * scale, FontStyleRegular.0)?;
            let body_bold = create_font(family, 12.0 * scale, FontStyleBold.0)?;
            let small = create_font(family, 11.0 * scale, FontStyleRegular.0)?;
            // 9px 在 125% 缩放下只有 11 物理像素，细体小字发虚；10px 明显更清晰。
            let tiny = create_font(family, 10.0 * scale, FontStyleRegular.0)?;
            // 横幅放大档：标题 17bold、正文 13、页脚 11，三级落差拉开到 4/2px。
            // 正文降一档让标题更突出，页脚退到更轻的一档，避免和正文抢视觉重量。
            let notice_title = create_font(family, 17.0 * scale, FontStyleBold.0)?;
            let notice_body = create_font(family, 13.0 * scale, FontStyleRegular.0)?;
            let notice_footer = create_font(family, 11.0 * scale, FontStyleRegular.0)?;

            let mut format: *mut GpStringFormat = std::ptr::null_mut();
            if !status_ok(GdipCreateStringFormat(0, 0, &mut format)) {
                return Err("GdipCreateStringFormat failed".into());
            }
            let _ = GdipSetStringFormatAlign(format, StringAlignmentNear);
            let _ = GdipSetStringFormatLineAlign(format, StringAlignmentCenter);
            let _ = GdipSetStringFormatTrimming(format, StringTrimmingEllipsisCharacter);

            let mut center_format: *mut GpStringFormat = std::ptr::null_mut();
            if !status_ok(GdipCreateStringFormat(0, 0, &mut center_format)) {
                return Err("GdipCreateStringFormat failed".into());
            }
            let _ = GdipSetStringFormatAlign(center_format, StringAlignmentCenter);
            let _ = GdipSetStringFormatLineAlign(center_format, StringAlignmentCenter);
            let _ = GdipSetStringFormatTrimming(center_format, StringTrimmingEllipsisCharacter);

            let mut top_format: *mut GpStringFormat = std::ptr::null_mut();
            if !status_ok(GdipCreateStringFormat(0, 0, &mut top_format)) {
                return Err("GdipCreateStringFormat failed".into());
            }
            let _ = GdipSetStringFormatAlign(top_format, StringAlignmentNear);
            let _ = GdipSetStringFormatLineAlign(top_format, StringAlignmentNear);

            Ok(Self {
                family,
                clock,
                body,
                body_bold,
                small,
                tiny,
                notice_title,
                notice_body,
                notice_footer,
                format,
                center_format,
                top_format,
            })
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        unsafe {
            for font in [
                self.clock,
                self.body,
                self.body_bold,
                self.small,
                self.tiny,
                self.notice_title,
                self.notice_body,
                self.notice_footer,
            ] {
                if !font.is_null() {
                    let _ = GdipDeleteFont(font);
                }
            }
            for format in [self.format, self.center_format, self.top_format] {
                if !format.is_null() {
                    let _ = GdipDeleteStringFormat(format);
                }
            }
            if !self.family.is_null() {
                let _ = GdipDeleteFontFamily(self.family);
            }
        }
    }
}

pub unsafe fn create_family(name: &str) -> Option<*mut GpFontFamily> {
    let mut wide: Vec<u16> = name.encode_utf16().collect();
    wide.push(0);
    let mut family: *mut GpFontFamily = std::ptr::null_mut();
    let status = unsafe {
        GdipCreateFontFamilyFromName(PCWSTR(wide.as_ptr()), std::ptr::null_mut(), &mut family)
    };
    if status_ok(status) && !family.is_null() { Some(family) } else { None }
}

pub unsafe fn create_font(
    family: *mut GpFontFamily,
    size: f32,
    style: i32,
) -> RenderResult<*mut GpFont> {
    let mut font: *mut GpFont = std::ptr::null_mut();
    let status = unsafe { GdipCreateFont(family, size, style, UnitPixel, &mut font) };
    if status_ok(status) && !font.is_null() {
        Ok(font)
    } else {
        Err("GdipCreateFont failed".into())
    }
}

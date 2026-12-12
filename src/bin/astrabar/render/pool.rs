//! GDI+ 画刷 / 画笔 / Path 对象池。
//!
//! `Canvas::fill_rect` / `draw_text` / `draw_line` 等每次调用都
//! `GdipCreateSolidFill` + `GdipDeleteBrush`，动画期每帧数百次。这里按
//! 「颜色 / 颜色+线宽」分桶复用对象，Path 用 `GdipResetPath` 复用。
//! 全部是 thread_local：UI 绘制只在一条线程上，跨窗口共用也不会有竞争。
//!
//! 注意：借出的对象在闭包返回后立即归还；GDI+ 的填充/描边调用都是同步的，
//! 不会在返回后继续持有 brush/pen/path 指针。

use std::cell::RefCell;
use std::collections::HashMap;

use super::*;

type Brush = *mut GpSolidFill;
type Pen = *mut GpPen;
type Path = *mut GpPath;

struct Pool {
    brushes: HashMap<u32, Vec<Brush>>,
    pens: HashMap<(u32, u32), Vec<Pen>>,
    paths: Vec<Path>,
}

impl Pool {
    fn new() -> Self {
        Self { brushes: HashMap::new(), pens: HashMap::new(), paths: Vec::new() }
    }

    fn brush(&mut self, color: u32) -> Brush {
        if let Some(p) = self.brushes.get_mut(&color).and_then(Vec::pop) {
            return p;
        }
        astrabar::core::support::perf::bump("render.gdi_brush_created", 1);
        let mut ptr: Brush = std::ptr::null_mut();
        if status_ok(unsafe { GdipCreateSolidFill(color, &mut ptr) }) {
            ptr
        } else {
            std::ptr::null_mut()
        }
    }

    fn put_brush(&mut self, color: u32, ptr: Brush) {
        self.brushes.entry(color).or_default().push(ptr);
    }

    fn pen(&mut self, color: u32, width_bits: u32) -> Pen {
        if let Some(p) = self.pens.get_mut(&(color, width_bits)).and_then(Vec::pop) {
            return p;
        }
        astrabar::core::support::perf::bump("render.gdi_pen_created", 1);
        let mut ptr: Pen = std::ptr::null_mut();
        let width = f32::from_bits(width_bits);
        if status_ok(unsafe { GdipCreatePen1(color, width, UnitPixel, &mut ptr) }) {
            ptr
        } else {
            std::ptr::null_mut()
        }
    }

    fn put_pen(&mut self, color: u32, width_bits: u32, ptr: Pen) {
        self.pens.entry((color, width_bits)).or_default().push(ptr);
    }

    fn path(&mut self) -> Path {
        if let Some(p) = self.paths.pop() {
            let _ = unsafe { GdipResetPath(p) };
            return p;
        }
        astrabar::core::support::perf::bump("render.gdi_path_created", 1);
        let mut ptr: Path = std::ptr::null_mut();
        if status_ok(unsafe { GdipCreatePath(FillModeWinding, &mut ptr) }) {
            ptr
        } else {
            std::ptr::null_mut()
        }
    }

    fn put_path(&mut self, ptr: Path) {
        self.paths.push(ptr);
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        unsafe {
            for ptrs in self.brushes.values() {
                for &p in ptrs {
                    let _ = GdipDeleteBrush(p as *mut GpBrush);
                }
            }
            for ptrs in self.pens.values() {
                for &p in ptrs {
                    let _ = GdipDeletePen(p);
                }
            }
            for &p in &self.paths {
                let _ = GdipDeletePath(p);
            }
        }
    }
}

thread_local! {
    static POOL: RefCell<Pool> = RefCell::new(Pool::new());
}

/// 必须在 `GdiplusShutdown` **之前**调用：线程局部析构发生在 main 返回之后，
/// 那时 GDI+ 已关闭，再 GdipDelete* 属于未定义行为。
pub fn drain() {
    POOL.with(|p| {
        let empty = Pool::new();
        let old = std::mem::replace(&mut *p.borrow_mut(), empty);
        drop(old);
    });
}

/// 借一个实色画刷；对象在闭包返回后自动归还池。
pub fn with_brush(color: u32, f: impl FnOnce(*mut GpBrush)) {
    let ptr = POOL.with(|p| p.borrow_mut().brush(color));
    if ptr.is_null() {
        return;
    }
    f(ptr as *mut GpBrush);
    POOL.with(|p| p.borrow_mut().put_brush(color, ptr));
}

/// 借一支实色画笔；`width` 按位存入键，NaN/Inf 也不会让 HashMap 出问题。
pub fn with_pen(color: u32, width: f32, f: impl FnOnce(*mut GpPen)) {
    let bits = width.to_bits();
    let ptr = POOL.with(|p| p.borrow_mut().pen(color, bits));
    if ptr.is_null() {
        return;
    }
    f(ptr);
    POOL.with(|p| p.borrow_mut().put_pen(color, bits, ptr));
}

/// 借一个空的 Path（已 Reset）；闭包里可以任意 AddPath*。
pub fn with_path(f: impl FnOnce(*mut GpPath)) {
    let ptr = POOL.with(|p| p.borrow_mut().path());
    if ptr.is_null() {
        return;
    }
    f(ptr);
    POOL.with(|p| p.borrow_mut().put_path(ptr));
}

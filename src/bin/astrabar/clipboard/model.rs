use super::*;

/// 一条历史：文本内容 + Unix 秒 + 是否置顶。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub text: String,
    pub ts: i64,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClipLayout {
    /// 实际生效的起始条目（调用方传入的 scroll 会按条目数收敛）。
    pub scroll: usize,
    pub close: Rect,
    pub rows: Vec<Rect>,
    pub translate: Rect,
    pub clear: Rect,
    pub copy_result: Rect,
    pub result: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipHit {
    Close,
    Item(usize),
    Translate,
    Clear,
    CopyResult,
    None,
}

impl ClipLayout {
    pub fn hit(&self, x: f32, y: f32) -> ClipHit {
        if self.close.contains(x, y) {
            return ClipHit::Close;
        }
        if self.result.w > 0.0 && self.copy_result.contains(x, y) {
            return ClipHit::CopyResult;
        }
        for (i, rect) in self.rows.iter().enumerate() {
            if rect.contains(x, y) {
                return ClipHit::Item(i);
            }
        }
        if self.translate.contains(x, y) {
            return ClipHit::Translate;
        }
        if self.clear.contains(x, y) {
            return ClipHit::Clear;
        }
        ClipHit::None
    }
}

/// 面板几何：绘制和命中共用。有译文时列表少显示一行，给译文卡让位。
pub fn layout(
    s: f32,
    w: f32,
    h: f32,
    y0: f32,
    count: usize,
    has_result: bool,
    scroll: usize,
) -> ClipLayout {
    let pad = 14.0 * s;
    let result_h = 76.0 * s;
    let list_top = y0 + 42.0 * s;
    let button_y = y0 + h - 34.0 * s;
    let result_y = if has_result {
        (button_y - 8.0 * s - result_h).max(list_top + ROW_H * s)
    } else {
        button_y
    };
    let visible = (((result_y - list_top - 4.0 * s) / (ROW_H * s)).floor() as usize)
        .clamp(1, VISIBLE_ROWS);
    // 条目减少（清空 / 复制后移到队首）时滚动位置自动收敛，命中端直接用 layout.scroll。
    let scroll = scroll.min(count.saturating_sub(visible));
    let rows = (0..visible.min(count - scroll))
        .map(|i| Rect {
            x: pad,
            y: list_top + i as f32 * ROW_H * s,
            w: w - pad * 2.0,
            h: ROW_H * s - 3.0 * s,
        })
        .collect();
    let clear = Rect { x: pad + 92.0 * s, y: button_y, w: 56.0 * s, h: 26.0 * s };
    ClipLayout {
        scroll,
        close: Rect { x: w - pad - 16.0 * s, y: y0 + 5.0 * s, w: 16.0 * s, h: 18.0 * s },
        rows,
        translate: Rect { x: pad, y: button_y, w: 84.0 * s, h: 26.0 * s },
        clear,
        copy_result: Rect {
            x: pad + 156.0 * s,
            y: button_y,
            w: 84.0 * s,
            h: 26.0 * s,
        },
        result: Rect {
            x: pad,
            y: result_y,
            w: if has_result { w - pad * 2.0 } else { 0.0 },
            h: result_h,
        },
    }
}

/// 一次「应用内写剪贴板」的抑制标记：下一次取样时跳过，避免验证码/自己复制的内容重复进历史。
pub static SUPPRESS_NEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn suppress_next() {
    SUPPRESS_NEXT.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// 写剪贴板并抑制本次取样，供面板「点击条目复制」/「复制译文」使用。
pub fn write_text(text: &str) -> bool {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    suppress_next();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let Ok(handle) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) else {
            let _ = CloseClipboard();
            return false;
        };
        if handle.0.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        let ptr = GlobalLock(handle);
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
        }
        let _ = GlobalUnlock(handle);
        let result = SetClipboardData(13u32, Some(std::mem::transmute(handle)));
        let _ = CloseClipboard();
        result.is_ok()
    }
}

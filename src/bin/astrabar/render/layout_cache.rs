//! 跨模块共享的文本测量缓存。
//!
//! 背景：邮件 / 剪贴板 / 天气预警 / 横幅的折行都按「逐字追加候选串再 GDI+ 实测」
//! 实现，滚动、拖选、悬停时同一批候选串会被反复测量。GDI+ 的 `GdipMeasureString`
//! 是已证实的热点（24.5µs/次）。
//!
//! 设计要点：
//! - 键 = (文本哈希, 字体指针, StringFormat 指针)。字体指针随 `Fonts::new` 变化，
//!   `Fonts::new` 会调用 `clear()`，避免旧指针被复用后读到过期宽度。
//! - 桶内仍保存原始文本并逐字比较，哈希碰撞不会造成错误折行。
//! - 单线程 thread_local：UI 全部在同一线程绘制，无需锁。
//! - 容量上限 4096 条；满了整体清空，避免缓存本身无界增长。
//!
//! 注意：这里缓存的是「同一串文本 + 同一字体 + 同一格式」的墨迹边界，不改变
//! 任何折行/省略策略，折行结果不受影响。

use std::cell::RefCell;
use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};

use super::{GpFont, GpStringFormat};

const MAX_ENTRIES: usize = 4096;

type Metric = (f32, f32, f32);
type Key = (u64, usize, usize);

struct Entry {
    text: String,
    metric: Metric,
}

#[derive(Default)]
struct LayoutCache {
    buckets: HashMap<Key, Entry>,
    len: usize,
}

impl LayoutCache {
    fn hash(text: &str) -> u64 {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        h.finish()
    }

    fn get(&self, text: &str, font: *mut GpFont, format: *mut GpStringFormat) -> Option<Metric> {
        if text.is_empty() {
            return None;
        }
        let key = (Self::hash(text), font as usize, format as usize);
        self.buckets
            .get(&key)
            .filter(|e| e.text == text)
            .map(|e| e.metric)
    }

    fn put(&mut self, text: &str, font: *mut GpFont, format: *mut GpStringFormat, metric: Metric) {
        if text.is_empty() {
            return;
        }
        if self.len >= MAX_ENTRIES {
            self.buckets.clear();
            self.len = 0;
        }
        let key = (Self::hash(text), font as usize, format as usize);
        if let std::collections::hash_map::Entry::Vacant(slot) = self.buckets.entry(key) {
            slot.insert(Entry { text: text.to_string(), metric });
            self.len += 1;
        } else {
            // 同键但文本不同的极端哈希碰撞：不让缓存给出错误宽度。
            let slot = self.buckets.get_mut(&key).unwrap();
            if slot.text != text {
                slot.text = text.to_string();
                slot.metric = metric;
            }
        }
    }
}

thread_local! {
    static CACHE: RefCell<LayoutCache> = RefCell::new(LayoutCache {
        buckets: HashMap::new(),
        len: 0,
    });
}

/// 查缓存；未命中时调用 `compute`（必须真的调用一次 GDI+ 测量）。
/// 返回的 bool 为 true 表示命中，供性能插桩区分真实 GDI+ 调用与缓存命中。
pub fn get_or_compute(
    text: &str,
    font: *mut GpFont,
    format: *mut GpStringFormat,
    compute: impl FnOnce() -> Metric,
) -> (Metric, bool) {
    if let Some(metric) = CACHE.with(|c| c.borrow().get(text, font, format)) {
        return (metric, true);
    }
    let metric = compute();
    CACHE.with(|c| {
        if let Ok(mut cache) = c.try_borrow_mut() {
            cache.put(text, font, format, metric);
        }
    });
    (metric, false)
}

/// 字体重建时清空：GDI+ 可能复用刚释放的指针地址。
pub fn clear() {
    CACHE.with(|c| {
        if let Ok(mut cache) = c.try_borrow_mut() {
            cache.buckets.clear();
            cache.len = 0;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_hits_with_same_key_and_text() {
        clear();
        let f = 0x1234usize as *mut GpFont;
        let fmt = 0x5678usize as *mut GpStringFormat;
        let mut calls = 0;
        for _ in 0..3 {
            let (m, hit) = get_or_compute("天气", f, fmt, || {
                calls += 1;
                (10.0, 1.0, 12.0)
            });
            assert_eq!(m, (10.0, 1.0, 12.0));
            assert!(!hit || calls == 1, "第一次必须未命中");
        }
        assert_eq!(calls, 1, "后续调用必须命中缓存");
    }

    #[test]
    fn different_font_or_format_does_not_collide() {
        clear();
        let f = 0x1234usize as *mut GpFont;
        let fmt = 0x5678usize as *mut GpStringFormat;
        let (a, _) = get_or_compute("abc", f, fmt, || (1.0, 0.0, 1.0));
        let (b, _) = get_or_compute("abc", f, 0x9abcusize as *mut GpStringFormat, || (2.0, 0.0, 2.0));
        let (c, _) = get_or_compute("abc", 0xdef0usize as *mut GpFont, fmt, || (3.0, 0.0, 3.0));
        assert_eq!(a.0, 1.0);
        assert_eq!(b.0, 2.0);
        assert_eq!(c.0, 3.0);
    }

    #[test]
    fn clear_invalidates_entries() {
        clear();
        let f = 0x1234usize as *mut GpFont;
        let fmt = 0x5678usize as *mut GpStringFormat;
        let (_, first) = get_or_compute("x", f, fmt, || (1.0, 0.0, 1.0));
        assert!(!first);
        clear();
        let (_, second) = get_or_compute("x", f, fmt, || (2.0, 0.0, 2.0));
        assert!(!second);
    }
}

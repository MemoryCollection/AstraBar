//! @file       tray_icon.rs
//! @role      托盘图标栅格化：hIcon → RGBA，先抓 native×4 再缩放
//! @functions
//!   - IconPixels                       RGBA 像素 + 尺寸
//!   - IconEntry.exe                    图标所属程序 exe（Dock 放大时据此取高清图）
//!   - rasterize_icon(hicon, target)   抓图标并缩放到目标尺寸
//!   - IconTable                       图标表：generation + 身份匹配 + 幽灵清理
//!   - IconTable::apply / sync / snapshot / generation  逐条写入 / 批量同步（仅变化时更新）
//!   - blink_frame(n, pixels)          判断一条通知是否是托盘灭帧/亮帧（NIM_MODIFY + NIF_ICON）
//!   - IconEntry                       单个图标项（身份 + PID + 像素 + 提示 + 灭帧状态）
//!   - same_entry(a, b)                (private) 同步时判断两条记录是否完全一致
//! @depends    windows-rs (GDI)
//! @state      图标栅格化与共享表（PID + 变化检测同步）

// snapshot/generation 供 Dock 绘制检测图标变化后重建。
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDIBits, GetObjectW,
    SelectObject, BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, DrawIconEx, DI_NORMAL, HICON, ICONINFO};

use super::tray_msg::{TrayIdentity, TrayNotify};
use super::tray_msg::{NIF_ICON, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION};

/// 解码后的 RGBA 像素（premultiplied 无关，直出 BGRA→RGBA）。
#[derive(Clone, Debug, Default)]
pub struct IconPixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl IconPixels {
    pub fn is_empty(&self) -> bool {
        self.rgba.is_empty() || self.width == 0 || self.height == 0
    }
}

/// 图标是否全透明：少数程序闪烁时给的是「空白 HICON」而不是 0，同样算灭帧。
pub fn pixels_blank(px: &IconPixels) -> bool {
    !px.is_empty() && px.rgba.chunks_exact(4).all(|p| p[3] <= 8)
}

/// 一条通知是否改变了「图标显隐」。只更新 tip 的 MODIFY 带 hIcon=0，
/// 不能当成闪烁；只有 NIM_MODIFY + NIF_ICON 才是 Explorer 真正换了图标。
/// 返回 None 表示这条通知与图标显隐无关，调用方应保留原状态。
pub fn blink_frame(n: &TrayNotify, pixels: Option<&IconPixels>) -> Option<bool> {
    if n.message != NIM_MODIFY || n.flags & NIF_ICON == 0 {
        return None;
    }
    Some(n.icon == 0 || pixels.map_or(false, pixels_blank))
}

/// 把 HICON 抓成 RGBA。
///
/// 关键坑：`DrawIconEx` 目标尺寸正好等于图标原生
/// 尺寸时会走「直接贴掩码」分支，取回纯黑。所以先抓到 native×4 的 DIB，
/// 再自己缩到 target。
pub unsafe fn rasterize_icon(hicon: isize, target: u32) -> Result<IconPixels, String> {
    if hicon == 0 {
        return Err("hIcon 为空（灭帧）".into());
    }
    let hi = HICON(hicon as *mut core::ffi::c_void);
    let mut info = ICONINFO::default();
    if GetIconInfo(hi, &mut info).is_err() {
        return Err("GetIconInfo 失败".into());
    }
    // 两个 bitmap 都要在退出时释放（GetIconInfo 会新建，调用方负责销毁）
    let _guard = BitmapGuard {
        mask: info.hbmMask,
        color: info.hbmColor,
    };

    // 用 color 位图取原生尺寸；没有 color（纯掩码图标）时用 mask 高度的一半
    let probe = if info.hbmColor.0.is_null() { info.hbmMask } else { info.hbmColor };
    let mut bm = BITMAP::default();
    if GetObjectW(
        HGDIOBJ(probe.0 as *mut core::ffi::c_void),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut BITMAP as *mut core::ffi::c_void),
    ) <= 0 {
        return Err("GetObjectW 失败".into());
    }
    let native_w = bm.bmWidth.max(1);
    let mut native_h = bm.bmHeight.max(1);
    if info.hbmColor.0.is_null() {
        native_h /= 2; // mask 上下两半：上半 XOR、下半 AND
    }

    // 先抓到 native×4，绕开「目标=原生尺寸取回纯黑」的坑
    let big_w = (native_w * 4).max(target as i32 * 4).min(1024);
    let big_h = (native_h * 4).max(target as i32 * 4).min(1024);
    let hdc = CreateCompatibleDC(Some(HDC::default()));
    if hdc.0.is_null() {
        return Err("CreateCompatibleDC 失败".into());
    }
    let _dc_guard = DcGuard(hdc);

    let mut bi = BITMAPINFO::default();
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: big_w,
        biHeight: -big_h, // 负高度 = top-down，行序与 RGBA 一致
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    let hbmp = match CreateDIBSection(
        Some(hdc), &bi, DIB_RGB_COLORS, &mut bits, None, 0,
    ) {
        Ok(b) => b,
        Err(e) => return Err(format!("CreateDIBSection 失败: {e}")),
    };
    let _bmp_guard = BitmapGuard { mask: HBITMAP::default(), color: hbmp };

    let old = SelectObject(hdc, HGDIOBJ(hbmp.0 as *mut core::ffi::c_void));
    if DrawIconEx(hdc, 0, 0, hi, big_w, big_h, 0, None, DI_NORMAL).is_err() {
        SelectObject(hdc, old);
        return Err("DrawIconEx 失败".into());
    }
    let row_bytes = (big_w as usize) * 4;
    let mut big = vec![0u8; row_bytes * big_h as usize];
    let got = GetDIBits(
        hdc, hbmp, 0, big_h as u32,
        Some(big.as_mut_ptr() as *mut core::ffi::c_void),
        &mut bi, DIB_RGB_COLORS,
    );
    SelectObject(hdc, old);
    if got == 0 {
        return Err("GetDIBits 失败".into());
    }

    // 线性缩放到 target（面积平均），BGRA → RGBA
    Ok(downsample_bgra(&big, big_w as u32, big_h as u32, target))
}

/// HICON 的原生边长（color 位图的宽；纯掩码图标取 mask 高度的一半）。
/// 供「按原生尺寸栅格化、不缩放」的调用方探测目标尺寸。
pub unsafe fn icon_native_size(hicon: isize) -> Option<u32> {
    if hicon == 0 {
        return None;
    }
    let hi = HICON(hicon as *mut core::ffi::c_void);
    let mut info = ICONINFO::default();
    if GetIconInfo(hi, &mut info).is_err() {
        return None;
    }
    let _guard = BitmapGuard {
        mask: info.hbmMask,
        color: info.hbmColor,
    };
    let probe = if info.hbmColor.0.is_null() { info.hbmMask } else { info.hbmColor };
    let mut bm = BITMAP::default();
    if GetObjectW(
        HGDIOBJ(probe.0 as *mut core::ffi::c_void),
        std::mem::size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut BITMAP as *mut core::ffi::c_void),
    ) <= 0
    {
        return None;
    }
    let w = bm.bmWidth.max(1);
    let mut h = bm.bmHeight.max(1);
    if info.hbmColor.0.is_null() {
        h /= 2; // mask 上下两半：上半 XOR、下半 AND
    }
    Some(w.max(h) as u32)
}

fn downsample_bgra(src: &[u8], sw: u32, sh: u32, target: u32) -> IconPixels {
    let dw = target.max(1);
    let dh = target.max(1);
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    for y in 0..dh {
        for x in 0..dw {
            // 源框（面积平均，避免最近邻锯齿）
            let x0 = (x * sw) / dw;
            let x1 = ((x + 1) * sw / dw).max(x0 + 1).min(sw);
            let y0 = (y * sh) / dh;
            let y1 = ((y + 1) * sh / dh).max(y0 + 1).min(sh);
            let mut r = 0u32; let mut g = 0u32; let mut b = 0u32; let mut a = 0u32;
            let mut n = 0u32;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let idx = ((sy * sw + sx) * 4) as usize;
                    if idx + 3 >= src.len() { continue; }
                    b += src[idx] as u32;
                    g += src[idx + 1] as u32;
                    r += src[idx + 2] as u32;
                    a += src[idx + 3] as u32;
                    n += 1;
                }
            }
            let o = ((y * dw + x) * 4) as usize;
            if n > 0 {
                out[o] = (r / n) as u8;
                out[o + 1] = (g / n) as u8;
                out[o + 2] = (b / n) as u8;
                out[o + 3] = (a / n) as u8;
            }
        }
    }
    IconPixels { width: dw, height: dh, rgba: out }
}

struct BitmapGuard {
    mask: HBITMAP,
    color: HBITMAP,
}
impl Drop for BitmapGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.mask.0.is_null() { let _ = DeleteObject(HGDIOBJ(self.mask.0 as *mut core::ffi::c_void)); }
            if !self.color.0.is_null() { let _ = DeleteObject(HGDIOBJ(self.color.0 as *mut core::ffi::c_void)); }
        }
    }
}
struct DcGuard(HDC);
impl Drop for DcGuard {
    fn drop(&mut self) { unsafe { let _ = DeleteDC(self.0); } }
}

/// 单个托盘图标项。
#[derive(Clone, Debug)]
pub struct IconEntry {
    pub identity: TrayIdentity,
    /// 注册图标窗口的 PID（Dock 按 PID 与任务栏图标去重）。
    pub pid: u32,
    /// 图标所属程序的 exe 路径。托盘小图标原生只有 16×16，
    /// Dock 放大到超过界限时要靠它去 exe 里取高清图标；取不到为空串。
    pub exe: String,
    /// 像素用 Arc 共享。snapshot()/交互路径整表克隆时只复制指针，
    /// 不再逐图标拷贝整块 RGBA（48px 图标 ~9KB，托盘几十个就是几百 KB/次）。
    pub pixels: Arc<IconPixels>,
    pub tip: String,
    pub callback_msg: u32,
    pub version: u32,
    pub generation: u64,
    /// 微信等程序收到消息时托盘会发「灭帧」；true 表示当前这一帧图标应隐藏。
    pub blink_off: bool,
}

/// 图标共享表。只在 generation 变化时让绘制线程重建。
pub struct IconTable {
    inner: Mutex<Vec<IconEntry>>,
    generation: Mutex<u64>,
}

impl Default for IconTable {
    fn default() -> Self { Self::new() }
}

impl IconTable {
    pub fn new() -> Self {
        Self { inner: Mutex::new(Vec::new()), generation: Mutex::new(0) }
    }

    /// 处理一条通知。DELETE 移除；其余 upsert。返回是否发生变化。
    pub fn apply(&self, n: &TrayNotify, pixels: Option<IconPixels>) -> bool {
        let id = TrayIdentity::from(n);
        let mut list = match self.inner.lock() { Ok(g) => g, Err(e) => e.into_inner() };
        // 幽灵清理：窗口已死（IsWindow=false）的条目一律移除
        list.retain(|e| unsafe { super::tray::is_window_alive(e.identity.hwnd) });
        let idx = list.iter().position(|e| e.identity.matches(&id));
        if n.message == NIM_DELETE {
            if let Some(i) = idx {
                list.remove(i);
                self.bump();
                return true;
            }
            return false;
        }
        let gen = self.next_gen();
        // 灭帧 hIcon=0 时沿用上次成功抓到的像素，否则图标消失后不再出现；
        // 但要把灭帧状态传下去，Dock 才能跟着托盘一起「显示→消失→显示」。
        let px = pixels.map(Arc::new).unwrap_or_default();
        let blink = blink_frame(n, if px.is_empty() { None } else { Some(&px) });
        if let Some(i) = idx {
            let e = &mut list[i];
            if !px.is_empty() { e.pixels = px; }
            if let Some(off) = blink { e.blink_off = off; }
            if !n.tip.is_empty() { e.tip = n.tip.clone(); }
            if n.callback_msg != 0 { e.callback_msg = n.callback_msg; }
            // uVersion 只在 NIM_SETVERSION 帧里有效；普通 NIM_MODIFY 帧该字段通常是 0，
            // 直接覆盖会把已注册的 v4 打回 v0，导致点击按旧协议编码而失效。
            if n.message == NIM_SETVERSION || n.version != 0 { e.version = n.version; }
            e.generation = gen;
        } else {
            let pid = super::appicon::pid_from_hwnd(n.hwnd);
            list.push(IconEntry {
                identity: id,
                pid,
                // WM_COPYDATA 不带 exe，按 PID 反查（托管模式下 Dock 靠它取高清图标）。
                exe: super::appicon::exe_from_pid(pid),
                pixels: px,
                tip: n.tip.clone(),
                callback_msg: n.callback_msg,
                version: n.version,
                generation: gen,
                blink_off: blink.unwrap_or(false),
            });
            self.bump();
        }
        true
    }

    /// 批量同步只读枚举到的托盘图标。仅当内容真正变化时才 bump generation，
    /// 避免定时轮询让 Dock 每轮都无谓重建。
    pub fn sync(&self, mut incoming: Vec<IconEntry>) -> bool {
        let mut list = match self.inner.lock() {
            Ok(g) => g,
            Err(e) => e.into_inner(),
        };
        // 幽灵清理：窗口已死的条目不要进 Dock。
        incoming.retain(|e| unsafe { super::tray::is_window_alive(e.identity.hwnd) });
        if list.len() == incoming.len()
            && list.iter().zip(incoming.iter()).all(|(a, b)| same_entry(a, b))
        {
            return false;
        }
        let gen = self.next_gen();
        for e in &mut incoming {
            e.generation = gen;
        }
        *list = incoming;
        true
    }

    pub fn snapshot(&self) -> Vec<IconEntry> {
        match self.inner.lock() {
            Ok(g) => g.clone(),
            Err(e) => e.into_inner().clone(),
        }
    }

    pub fn generation(&self) -> u64 {
        *self.generation.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn bump(&self) {
        let mut g = self.generation.lock().unwrap_or_else(|e| e.into_inner());
        *g += 1;
    }

    fn next_gen(&self) -> u64 {
        let mut g = self.generation.lock().unwrap_or_else(|e| e.into_inner());
        *g += 1;
        *g
    }
}

/// 比较两条图标记录是否完全一致（定时同步去重）。
fn same_entry(a: &IconEntry, b: &IconEntry) -> bool {
    a.identity == b.identity
        && a.pid == b.pid
        && a.exe == b.exe
        && a.tip == b.tip
        && a.callback_msg == b.callback_msg
        && a.version == b.version
        && a.pixels.width == b.pixels.width
        && a.pixels.height == b.pixels.height
        && a.pixels.rgba == b.pixels.rgba
        && a.blink_off == b.blink_off
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tray::tray_msg::NIM_ADD;

    fn notify(message: u32, flags: u32, icon: usize) -> TrayNotify {
        TrayNotify {
            message,
            hwnd: 1,
            uid: 2,
            flags,
            callback_msg: 0,
            icon,
            version: 0,
            tip: String::new(),
            guid: None,
            ..Default::default()
        }
    }

    #[test]
    fn only_icon_modify_is_a_blink_frame() {
        let solid = IconPixels { width: 1, height: 1, rgba: vec![10, 20, 30, 255] };
        let blank_px = IconPixels { width: 1, height: 1, rgba: vec![0, 0, 0, 0] };
        // 只更新 tip 的 MODIFY 常带 hIcon=0，不能当成闪烁。
        assert_eq!(blink_frame(&notify(NIM_MODIFY, 0x4, 0), Some(&solid)), None);
        assert_eq!(blink_frame(&notify(NIM_ADD, NIF_ICON, 0), Some(&solid)), None);
        // 真正的灭帧/亮帧。
        assert_eq!(blink_frame(&notify(NIM_MODIFY, NIF_ICON, 0), Some(&solid)), Some(true));
        assert_eq!(blink_frame(&notify(NIM_MODIFY, NIF_ICON, 9), Some(&blank_px)), Some(true));
        assert_eq!(blink_frame(&notify(NIM_MODIFY, NIF_ICON, 9), Some(&solid)), Some(false));
        // 抓图失败不算灭帧，避免误把图标藏掉。
        assert_eq!(blink_frame(&notify(NIM_MODIFY, NIF_ICON, 9), None), Some(false));
    }
}

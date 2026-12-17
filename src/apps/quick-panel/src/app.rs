//! 面板实例与窗口过程：UI 线程持有全部状态，工作线程只通过 mpsc 回传更新。

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender};

use astrabar::core::system::power::PowerMode;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, SetCursor, SetTimer, IDC_ARROW,
    IDC_HAND, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_TIMER,
};

use crate::actions::{self, WM_UPDATE};
use crate::input::{hit_test, scroll_from_fraction, slider_percent};
use crate::layout::Layout;
use crate::paint::{Canvas, Fonts};
use crate::state::{Drag, Hit, PanelState, Update};
use crate::{BLUR_DELAY_MS, TIMER_BLUR, TIMER_OUTSIDE, TIMER_REFRESH};

thread_local! {
    pub(crate) static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

pub(crate) struct Panel {
    pub(crate) hwnd: HWND,
    pub(crate) canvas: Canvas,
    pub(crate) fonts: Fonts,
    pub(crate) layout: Layout,
    pub(crate) state: PanelState,
    pub(crate) tx: Sender<Update>,
    pub(crate) rx: Receiver<Update>,
    pub(crate) hover: Hit,
    pub(crate) drag: Option<Drag>,
    pub(crate) worker_busy: bool,
    pub(crate) light: bool,
    /// 窗外点击检测：首 tick 只记基线，避免把打开面板那次按下算成窗外点击。
    pub(crate) outside_ready: bool,
    pub(crate) prev_mouse_down: bool,
}

impl Panel {
    pub(crate) fn redraw(&self) {
        crate::view::draw(
            &self.canvas,
            &self.fonts,
            &self.layout,
            &self.state,
            self.hover,
            self.drag,
            self.light,
        );
        self.canvas.present(self.hwnd);
    }

    fn apply(&mut self, update: Update) {
        match update {
            Update::Snapshot { volume, brightness, power, wifi } => {
                // 刚拖过滑块就别回读，否则滑块会被系统旧值往回拽。
                if !self.state.edit_guard_active() {
                    self.state.volume = volume;
                    self.state.brightness = brightness;
                }
                self.state.power = power;
                self.state.wifi = wifi;
                self.worker_busy = false;
            }
            Update::Wifi(wifi) => self.state.wifi = wifi,
            Update::ScanFinished(wifi) => {
                self.state.wifi = wifi;
                self.state.scanning = false;
            }
            Update::Power(power) => self.state.power = power,
            Update::Notice(text) => self.state.set_notice(text),
        }
        let viewport = self.layout.active_list(self.state.password_for.is_some());
        let max = self.state.max_scroll(self.layout.row_h, viewport.h);
        self.state.scroll = self.state.scroll.min(max);
    }
}

/// 鼠标坐标来自 LPARAM 的低/高 16 位有符号值。
fn point_of(lparam: LPARAM) -> (f32, f32) {
    let raw = lparam.0 as u64;
    (((raw & 0xFFFF) as i16) as f32, (((raw >> 16) & 0xFFFF) as i16) as f32)
}

/// 前台是否仍是本面板（或本进程的其它窗口）。
fn is_own_foreground(hwnd: HWND) -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg == hwnd {
        return true;
    }
    let mut fg_pid = 0u32;
    unsafe { GetWindowThreadProcessId(fg, Some(&mut fg_pid)) };
    fg_pid == std::process::id()
}

pub(crate) unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return LRESULT(0);
    }
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }

    // SetCapture/ReleaseCapture 会同步投递 WM_CAPTURECHANGED；必须在释放 PANEL 借用之后再调。
    let mut capture = false;
    let mut release_capture = false;
    let handled = PANEL.with(|cell| {
        // 窗口过程是可重入的，借用失败时交回 DefWindowProc，避免 extern 回调里 panic 直接 abort。
        let Ok(mut borrow) = cell.try_borrow_mut() else { return None };
        let Some(p) = borrow.as_mut() else { return None };
        match msg {
            WM_ACTIVATE => {
                if wparam.0 as u32 & 0xFFFF == WA_INACTIVE {
                    let _ = unsafe { SetTimer(Some(p.hwnd), TIMER_BLUR, BLUR_DELAY_MS, None) };
                } else {
                    let _ = unsafe { KillTimer(Some(p.hwnd), TIMER_BLUR) };
                }
                None
            }
            WM_TIMER => match wparam.0 {
                TIMER_REFRESH => {
                    if !p.worker_busy {
                        p.worker_busy = true;
                        actions::refresh(p.tx.clone(), p.hwnd);
                    }
                    None
                }
                TIMER_BLUR => {
                    let _ = unsafe { KillTimer(Some(p.hwnd), TIMER_BLUR) };
                    if !is_own_foreground(p.hwnd) {
                        let _ = unsafe {
                            PostMessageW(Some(p.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                        };
                    }
                    None
                }
                TIMER_OUTSIDE => {
                    // 不依赖 WM_ACTIVATE：有些前台锁场景下面板没拿到激活，点窗外照样要收起。
                    let mut pt = POINT::default();
                    let _ = unsafe { GetCursorPos(&mut pt) };
                    let mut rc = RECT::default();
                    let outside = unsafe { GetWindowRect(p.hwnd, &mut rc) }.is_ok()
                        && (pt.x < rc.left
                            || pt.x >= rc.right
                            || pt.y < rc.top
                            || pt.y >= rc.bottom);
                    let down = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 };
                    if !p.outside_ready {
                        // 首 tick 只记基线，别把打开面板那次按下当成窗外点击。
                        p.outside_ready = true;
                        p.prev_mouse_down = down;
                    } else {
                        let just_pressed = down && !p.prev_mouse_down;
                        p.prev_mouse_down = down;
                        if outside && just_pressed {
                            let _ = unsafe {
                                PostMessageW(Some(p.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                            };
                        }
                    }
                    None
                }
                _ => None,
            },
            WM_UPDATE => {
                let mut updates = Vec::new();
                while let Ok(update) = p.rx.try_recv() {
                    updates.push(update);
                }
                for update in updates {
                    p.apply(update);
                }
                p.redraw();
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                // 鼠标交互期间不关窗；松手后再重新计时。
                let _ = unsafe { KillTimer(Some(p.hwnd), TIMER_BLUR) };
                let (x, y) = point_of(lparam);
                let hit = hit_test(&p.layout, &p.state, x, y);
                match hit {
                    Hit::Close => {
                        let _ = unsafe {
                            PostMessageW(Some(p.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                        };
                    }
                    Hit::Mute => {
                        let muted = !p.state.volume.muted;
                        p.state.volume.muted = muted;
                        actions::toggle_mute(p.tx.clone(), p.hwnd, muted);
                    }
                    Hit::PowerMode(i) => {
                        let mode = [
                            PowerMode::BestEfficiency,
                            PowerMode::Balanced,
                            PowerMode::BestPerformance,
                        ][i];
                        p.state.power.mode = mode;
                        actions::set_power_mode(p.tx.clone(), p.hwnd, mode);
                    }
                    Hit::WifiRefresh => {
                        p.state.scanning = true;
                        p.state.set_notice("正在扫描 Wi-Fi…");
                        actions::scan(p.tx.clone(), p.hwnd);
                    }
                    Hit::BrightnessSlider | Hit::VolumeSlider => {
                        let track = if hit == Hit::BrightnessSlider {
                            p.layout.bright_track
                        } else {
                            p.layout.vol_track
                        };
                        let percent = slider_percent(track, p.layout.scale, x);
                        p.state.mark_edit();
                        if hit == Hit::BrightnessSlider {
                            p.state.brightness.percent = percent;
                            p.drag = Some(Drag::Brightness);
                            actions::set_brightness(p.tx.clone(), p.hwnd, percent);
                        } else {
                            let level = percent as f32 / 100.0;
                            p.state.volume.level = level;
                            p.drag = Some(Drag::Volume);
                            actions::set_volume(p.tx.clone(), p.hwnd, level);
                        }
                        capture = true;
                    }
                    Hit::Network(i) => {
                        let networks = p.state.ordered_networks();
                        if let Some(net) = networks.get(i) {
                            if net.connected {
                                actions::disconnect_wifi(p.tx.clone(), p.hwnd);
                            } else if net.has_profile {
                                actions::connect_wifi(p.tx.clone(), p.hwnd, net.ssid.clone(), None);
                            } else {
                                p.state.password_for = Some(net.ssid.clone());
                                p.state.password.clear();
                                p.state.scroll = 0.0;
                            }
                        }
                    }
                    Hit::Connect => {
                        let name = p.state.password_for.take().unwrap_or_default();
                        let password = std::mem::take(&mut p.state.password);
                        p.state.scroll = 0.0;
                        if !name.is_empty() {
                            actions::connect_wifi(p.tx.clone(), p.hwnd, name, Some(password));
                        }
                    }
                    Hit::CancelPassword => {
                        p.state.password_for = None;
                        p.state.password.clear();
                    }
                    Hit::PasswordInput => {}
                    Hit::Scrollbar(fraction) => {
                        let scroll = scroll_from_fraction(&p.layout, &p.state, fraction);
                        p.state.scroll = scroll;
                        p.drag = Some(Drag::Scrollbar { grab_y: y, start_scroll: scroll });
                        capture = true;
                    }
                    Hit::None => {}
                }
                p.hover = hit;
                p.redraw();
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let (x, y) = point_of(lparam);
                if let Some(drag) = p.drag {
                    match drag {
                        Drag::Brightness => {
                            let percent = slider_percent(p.layout.bright_track, p.layout.scale, x);
                            if p.state.brightness.percent != percent {
                                p.state.brightness.percent = percent;
                                p.state.mark_edit();
                                actions::set_brightness(p.tx.clone(), p.hwnd, percent);
                            }
                        }
                        Drag::Volume => {
                            let percent = slider_percent(p.layout.vol_track, p.layout.scale, x);
                            if (p.state.volume.level * 100.0).round() as u8 != percent {
                                let level = percent as f32 / 100.0;
                                p.state.volume.level = level;
                                p.state.mark_edit();
                                actions::set_volume(p.tx.clone(), p.hwnd, level);
                            }
                        }
                        Drag::Scrollbar { grab_y, start_scroll } => {
                            let viewport = p.layout.active_list(p.state.password_for.is_some());
                            let max = p.state.max_scroll(p.layout.row_h, viewport.h);
                            let bar = p.layout.active_scrollbar(p.state.password_for.is_some());
                            let thumb_h =
                                (bar.h * viewport.h / (viewport.h + max)).max(24.0 * p.layout.scale);
                            let travel = (bar.h - thumb_h).max(1.0);
                            p.state.scroll =
                                (start_scroll + (y - grab_y) / travel * max).clamp(0.0, max);
                        }
                    }
                    p.redraw();
                } else {
                    let hit = hit_test(&p.layout, &p.state, x, y);
                    if hit != p.hover {
                        p.hover = hit;
                        p.redraw();
                    }
                    let hand = !matches!(hit, Hit::None | Hit::PasswordInput);
                    unsafe {
                        let cursor =
                            LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW })
                                .unwrap_or_default();
                        SetCursor(Some(cursor));
                    }
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                if p.drag.take().is_some() {
                    release_capture = true;
                }
                // 不在松手时重新计时：真正的窗外点击会另发 WM_ACTIVATE 失焦。
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                let viewport = p.layout.active_list(p.state.password_for.is_some());
                let max = p.state.max_scroll(p.layout.row_h, viewport.h);
                let step = p.layout.row_h + p.layout.row_gap;
                p.state.scroll =
                    (p.state.scroll - delta as f32 / 120.0 * step * 3.0).clamp(0.0, max);
                if max > 0.0 {
                    p.redraw();
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                if p.state.password_for.is_none() {
                    return None;
                }
                let ch = wparam.0 as u32;
                match ch {
                    13 => {
                        let name = p.state.password_for.take().unwrap_or_default();
                        let password = std::mem::take(&mut p.state.password);
                        p.state.scroll = 0.0;
                        if !name.is_empty() {
                            actions::connect_wifi(p.tx.clone(), p.hwnd, name, Some(password));
                        }
                    }
                    27 => {
                        p.state.password_for = None;
                        p.state.password.clear();
                    }
                    8 => {
                        p.state.password.pop();
                    }
                    _ => {
                        if let Some(c) = char::from_u32(ch) {
                            if !c.is_control() && p.state.password.chars().count() < 128 {
                                p.state.password.push(c);
                            }
                        }
                    }
                }
                p.redraw();
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                if wparam.0 == 0x1B {
                    if p.state.password_for.is_some() {
                        p.state.password_for = None;
                        p.state.password.clear();
                        p.redraw();
                    } else {
                        let _ = unsafe {
                            PostMessageW(Some(p.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                        };
                    }
                    return Some(LRESULT(0));
                }
                None
            }
            _ => None,
        }
    });
    if capture {
        let _ = unsafe { SetCapture(hwnd) };
    }
    if release_capture {
        let _ = unsafe { ReleaseCapture() };
    }
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) })
}

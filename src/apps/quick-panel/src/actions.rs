//! 系统查询/写入：全部丢到一次性工作线程，UI 线程只收纯数据更新。
//! 每个任务结束时 PostMessage 唤醒 UI 线程取 mpsc 里的结果。

use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use astrabar::core::system::power::PowerMode;
use astrabar::core::system::{audio, brightness, power, wifi};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::state::Update;

/// 工作线程用这条消息通知 UI 线程「mpsc 里有新数据」。
pub const WM_UPDATE: u32 = WM_APP + 1;

fn on_worker<F>(hwnd: HWND, task: F)
where
    F: FnOnce() + Send + 'static,
{
    let raw = hwnd.0 as isize;
    thread::spawn(move || {
        task();
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut c_void)),
                WM_UPDATE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn send(tx: &Sender<Update>, update: Update) {
    let _ = tx.send(update);
}

/// 拉全量系统状态。Wi-Fi 列表与外部音量改动都靠这条定时刷新。
pub fn refresh(tx: Sender<Update>, hwnd: HWND) {
    on_worker(hwnd, move || {
        let volume = audio::get_volume().unwrap_or_default();
        let state = brightness::get_brightness();
        let power = power::get_state();
        let wifi = wifi::list();
        send(
            &tx,
            Update::Snapshot { volume, brightness: state, power, wifi },
        );
    });
}

/// 主动扫描：WlanScan 后立即读缓存还是旧的，等 1.2 秒再拉一次结果。
pub fn scan(tx: Sender<Update>, hwnd: HWND) {
    on_worker(hwnd, move || {
        let notice = match wifi::scan() {
            Ok(()) => "正在扫描 Wi-Fi…".to_string(),
            Err(e) => format!("扫描失败：{e}"),
        };
        send(&tx, Update::Notice(notice));
        thread::sleep(Duration::from_millis(1200));
        send(&tx, Update::ScanFinished(wifi::list()));
    });
}

pub fn set_volume(tx: Sender<Update>, hwnd: HWND, level: f32) {
    on_worker(hwnd, move || {
        if let Err(e) = audio::set_volume(level.clamp(0.0, 1.0)) {
            send(&tx, Update::Notice(format!("设置音量失败：{e}")));
        }
    });
}

pub fn toggle_mute(tx: Sender<Update>, hwnd: HWND, muted: bool) {
    on_worker(hwnd, move || {
        if let Err(e) = audio::set_muted(muted) {
            send(&tx, Update::Notice(format!("切换静音失败：{e}")));
        }
    });
}

pub fn set_brightness(tx: Sender<Update>, hwnd: HWND, percent: u8) {
    on_worker(hwnd, move || {
        if !brightness::set_brightness(percent) {
            send(&tx, Update::Notice("亮度调节失败：显示器或系统策略不接受本次写入".into()));
        }
    });
}

pub fn set_power_mode(tx: Sender<Update>, hwnd: HWND, mode: PowerMode) {
    on_worker(hwnd, move || {
        if let Err(e) = power::set_mode(mode) {
            send(&tx, Update::Notice(format!("切换电源模式失败：{e}")));
            // 失败时把分段按钮拉回系统当前档位。
            send(&tx, Update::Power(power::get_state()));
        }
    });
}

pub fn connect_wifi(tx: Sender<Update>, hwnd: HWND, ssid: String, password: Option<String>) {
    on_worker(hwnd, move || {
        let name = ssid.clone();
        let result = wifi::connect(&ssid, password.as_deref());
        let notice = match result {
            Ok(()) => format!("正在连接 {name}…"),
            Err(e) => format!("连接失败：{e}"),
        };
        send(&tx, Update::Notice(notice));
        thread::sleep(Duration::from_millis(400));
        send(&tx, Update::Wifi(wifi::list()));
    });
}

pub fn disconnect_wifi(tx: Sender<Update>, hwnd: HWND) {
    on_worker(hwnd, move || {
        let notice = match wifi::disconnect() {
            Ok(()) => "已断开 Wi-Fi".to_string(),
            Err(e) => format!("断开失败：{e}"),
        };
        send(&tx, Update::Notice(notice));
        thread::sleep(Duration::from_millis(400));
        send(&tx, Update::Wifi(wifi::list()));
    });
}

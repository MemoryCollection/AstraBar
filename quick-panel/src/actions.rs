//! 面板业务动作：系统查询/设置放 tokio 阻塞线程池，Signal 只在 UI 任务里写。

use dioxus::prelude::*;

use astrabar::core::system::{audio, brightness, power, wifi};
use astrabar::core::system::power::PowerMode;

use crate::state::PanelState;

/// 拉取全部系统状态；查询较慢（Wi-Fi 扫描），放阻塞线程。
pub fn refresh(mut st: Signal<PanelState>) {
    st.write().refreshing = true;
    spawn(async move {
        let result = tokio::task::spawn_blocking(|| {
            let volume = audio::get_volume().unwrap_or_default();
            let brightness = brightness::get_brightness();
            let power = power::get_state();
            let wifi = wifi::list();
            (volume, brightness, power, wifi)
        })
        .await;
        let mut s = st.write();
        s.refreshing = false;
        match result {
            Ok((volume, brightness, power, wifi)) => {
                // 刚拖过滑块就别回读，否则会让滑块往回跳。
                if !s.edit_guard_active() {
                    s.volume = volume;
                    s.brightness = brightness;
                }
                s.power = power;
                s.wifi = wifi;
            }
            Err(e) => s.set_notice(format!("刷新失败：{e}")),
        }
    });
}

/// 只刷新 Wi-Fi 列表（连接/断开后用），不触发主动扫描。
pub fn refresh_wifi(mut st: Signal<PanelState>) {
    spawn(async move {
        let result = tokio::task::spawn_blocking(wifi::list).await;
        if let Ok(state) = result {
            let mut s = st.write();
            s.wifi = state;
        }
    });
}

/// 点「刷新」：主动触发扫描，稍后由定时轮询读到新结果。
pub fn scan_wifi(mut st: Signal<PanelState>) {
    st.write().scanning = true;
    spawn(async move {
        let result = tokio::task::spawn_blocking(wifi::scan).await;
        st.write().set_notice(match result {
            Ok(Ok(())) => "正在扫描 Wi-Fi…".to_string(),
            Ok(Err(e)) => e,
            Err(e) => format!("扫描失败：{e}"),
        });
        // 扫描是异步的，延迟拉一次结果。
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        refresh_wifi(st);
        st.write().scanning = false;
    });
}

pub fn set_volume(mut st: Signal<PanelState>, level: f32) {
    let level = level.clamp(0.0, 1.0);
    {
        let mut s = st.write();
        s.volume.level = level;
        s.mark_edit();
    }
    spawn(async move {
        match tokio::task::spawn_blocking(move || audio::set_volume(level)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => st.write().set_notice(format!("设置音量失败：{e}")),
            Err(e) => st.write().set_notice(format!("设置音量失败：{e}")),
        }
    });
}

pub fn toggle_mute(mut st: Signal<PanelState>) {
    let muted = !st.read().volume.muted;
    st.write().volume.muted = muted;
    spawn(async move {
        match tokio::task::spawn_blocking(move || audio::set_muted(muted)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => st.write().set_notice(format!("切换静音失败：{e}")),
            Err(e) => st.write().set_notice(format!("切换静音失败：{e}")),
        }
    });
}

pub fn set_brightness(mut st: Signal<PanelState>, percent: u8) {
    {
        let mut s = st.write();
        s.brightness.percent = percent;
        s.mark_edit();
    }
    spawn(async move {
        match tokio::task::spawn_blocking(move || brightness::set_brightness(percent)).await {
            Ok(true) => {}
            Ok(false) => st.write().set_notice("亮度调节失败：显示器或系统策略不接受本次写入"),
            Err(e) => st.write().set_notice(format!("设置亮度失败：{e}")),
        }
    });
}

pub fn set_power_mode(mut st: Signal<PanelState>, mode: PowerMode) {
    st.write().power.mode = mode;
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || power::set_mode(mode)).await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let mut s = st.write();
                s.set_notice(e);
                s.power.mode = power::get_state().mode;
            }
            Err(e) => st.write().set_notice(format!("切换电源模式失败：{e}")),
        }
    });
}

pub fn connect_wifi(mut st: Signal<PanelState>, ssid: String, password: Option<String>) {
    let ssid_for_notice = ssid.clone();
    spawn(async move {
        let result = tokio::task::spawn_blocking(move || wifi::connect(&ssid, password.as_deref())).await;
        let mut s = st.write();
        s.password_for = None;
        s.password.clear();
        match result {
            Ok(Ok(())) => s.set_notice(format!("正在连接 {ssid_for_notice}…")),
            Ok(Err(e)) => s.set_notice(format!("连接失败：{e}")),
            Err(e) => s.set_notice(format!("连接失败：{e}")),
        }
        drop(s);
        refresh_wifi(st);
    });
}

pub fn disconnect_wifi(mut st: Signal<PanelState>) {
    spawn(async move {
        let result = tokio::task::spawn_blocking(wifi::disconnect).await;
        let mut s = st.write();
        match result {
            Ok(Ok(())) => s.set_notice("已断开 Wi-Fi"),
            Ok(Err(e)) => s.set_notice(format!("断开失败：{e}")),
            Err(e) => s.set_notice(format!("断开失败：{e}")),
        }
        drop(s);
        refresh_wifi(st);
    });
}

//! 系统级能力：任务栏控制、单实例互斥、守护进程、开机自启、热键、WorkerW，
//! 以及快速设置面板使用的音量/亮度/电源/Wi-Fi 控制（无 UI 依赖）。

pub mod audio;
pub mod autostart;
pub mod brightness;
pub mod child_job;
pub mod com;
pub mod elevation;
pub mod hotkey;
pub mod power;
pub mod taskbar;
pub mod watchdog;
pub mod wifi;
pub mod workerw;

pub use taskbar::{find_explorer_taskbar, TaskbarHider};
pub use watchdog::{spawn_guard, MainMutex};

#[cfg(test)]
mod tests {
    /// 只读冒烟测试：确认 COM/WMI/Wi-Fi 在真机上可用。默认忽略（依赖运行环境）。
    #[test]
    #[ignore = "需要真实 Windows 桌面环境，手动 cargo test --lib -- --ignored"]
    fn read_only_system_state() {
        let volume = super::audio::get_volume();
        let brightness = super::brightness::get_brightness();
        let power = super::power::get_state();
        let wifi = super::wifi::list();
        println!("volume={volume:?}");
        println!("brightness={brightness:?}");
        println!("power={power:?}");
        println!("wifi networks={} error={}", wifi.networks.len(), wifi.error);
        assert!(volume.is_ok(), "Core Audio COM 不可用：{volume:?}");
        assert!(wifi.error.is_empty(), "Native WiFi 不可用：{}", wifi.error);
    }
}

//! 快速设置面板内存状态。系统数据通过 actions 在阻塞线程查询后写回 Signal。

use astrabar::core::system::audio::VolumeState;
use astrabar::core::system::brightness::BrightnessState;
use astrabar::core::system::power::PowerState;
use astrabar::core::system::wifi::WifiState;

#[derive(Clone, Debug, Default)]
pub struct PanelState {
    pub volume: VolumeState,
    pub brightness: BrightnessState,
    pub power: PowerState,
    pub wifi: WifiState,
    /// 待连接（需要输入密码）的网络名。
    pub password_for: Option<String>,
    pub password: String,
    pub notice: String,
    pub refreshing: bool,
    /// 正在主动扫描 Wi-Fi（进入二级面板或点刷新时置位），用于列表占位文案。
    pub scanning: bool,
    /// 用户刚手动改过音量/亮度的时间点：刷新时短暂忽略系统回读，避免滑块被旧值拽回。
    pub recent_edit: Option<std::time::Instant>,
}

impl PanelState {
    pub fn set_notice(&mut self, text: impl Into<String>) {
        self.notice = text.into();
    }

    /// 记录一次本地改动，1.5 秒内不接受轮询回读的值。
    pub fn mark_edit(&mut self) {
        self.recent_edit = Some(std::time::Instant::now());
    }

    pub fn edit_guard_active(&self) -> bool {
        self.recent_edit
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(1500))
    }
}

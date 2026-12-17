//! 快速设置面板的内存状态与消息模型。
//! 系统查询/写入都在工作线程完成，UI 线程只处理这里定义的状态与更新消息。

use std::time::{Duration, Instant};

use astrabar::core::system::audio::VolumeState;
use astrabar::core::system::brightness::BrightnessState;
use astrabar::core::system::power::PowerState;
use astrabar::core::system::wifi::WifiState;

/// 工作线程回传给 UI 线程的更新。全部是纯数据，可跨线程移动。
pub enum Update {
    Snapshot {
        volume: VolumeState,
        brightness: BrightnessState,
        power: PowerState,
        wifi: WifiState,
    },
    Wifi(WifiState),
    /// 主动扫描结束：附带最新列表，同时清掉 scanning 占位态。
    ScanFinished(WifiState),
    Power(PowerState),
    Notice(String),
}

#[derive(Clone, Debug, Default)]
pub struct PanelState {
    pub volume: VolumeState,
    pub brightness: BrightnessState,
    pub power: PowerState,
    pub wifi: WifiState,
    /// 待输入密码的网络名。
    pub password_for: Option<String>,
    pub password: String,
    pub notice: String,
    pub scanning: bool,
    /// Wi-Fi 列表滚动偏移（设计像素）。
    pub scroll: f32,
    /// 用户刚手动改过音量/亮度的时间点：轮询时短暂忽略系统回读，避免滑块回跳。
    pub recent_edit: Option<Instant>,
}

impl PanelState {
    pub fn set_notice(&mut self, text: impl Into<String>) {
        self.notice = text.into();
    }

    pub fn mark_edit(&mut self) {
        self.recent_edit = Some(Instant::now());
    }

    /// 1.5 秒内不接受轮询回读，给系统音量/亮度写入留出生效时间。
    pub fn edit_guard_active(&self) -> bool {
        self.recent_edit
            .is_some_and(|t| t.elapsed() < Duration::from_millis(1500))
    }

    /// 已知 profile 的网络排前面，方便先看到能直接连的。
    pub fn ordered_networks(&self) -> Vec<astrabar::core::system::wifi::WifiNetwork> {
        let mut networks = self.wifi.networks.clone();
        networks.sort_by_key(|n| !n.has_profile);
        networks
    }

    pub fn max_scroll(&self, row_h: f32, viewport_h: f32) -> f32 {
        let total = self.ordered_networks().len() as f32 * (row_h + 4.0);
        (total - viewport_h).max(0.0)
    }
}

/// 鼠标命中的控件。hit_test 只依赖几何，不碰系统状态。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    None,
    Close,
    BrightnessSlider,
    VolumeSlider,
    Mute,
    PowerMode(usize),
    WifiRefresh,
    Network(usize),
    PasswordInput,
    Connect,
    CancelPassword,
    Scrollbar(f32),
}

/// 正在拖动的控件。拖动期间 SetCapture，鼠标移出窗口也继续跟手。
#[derive(Clone, Copy, Debug)]
pub enum Drag {
    Brightness,
    Volume,
    Scrollbar { grab_y: f32, start_scroll: f32 },
}

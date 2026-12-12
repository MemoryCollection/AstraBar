//! 系统托盘全套能力：假宿主接管、图标表、点击/悬停转发、弹窗守位。

pub mod appicon;
pub mod flyout;
pub mod tray;
pub mod tray_enum;
pub mod tray_icon;
pub mod tray_input;
pub mod tray_layout;
pub mod tray_msg;
pub mod tray_registry;

pub use flyout::{
    answer_icon_rect, cancel_watch_pid, invalidate_flyout_watches, watch_flyout, FlyoutSide,
    FlyoutWatch, Placement, PlacementTable,
};
pub use tray::{move_host_to, TrayHost};
pub use tray_icon::{IconEntry, IconPixels, IconTable};
pub use tray_input::{hover_mode, send_click, send_hover, set_hover_mode, Button, HoverMode};
pub use tray_msg::{TrayIdentity, TrayNotify};

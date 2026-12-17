#![windows_subsystem = "windows"]
#![allow(unused_imports)]

//! AstraBar 自绘 UI：纯 Win32 分层窗口 + GDI+。
//! 底部 Dock 每屏一个窄窗（左半是运行中的程序，右半是托盘图标），顶部胶囊一个独立小窗，
//! 不建全屏覆盖层。

mod app_icons;
mod apps;
mod auto_brightness;
mod banner;
mod calendar_launch;
mod clipboard;
mod diag;
mod dock_config;
mod mouse_wheel_hook;
mod popup_menu;
mod quick_panel_spawn;
mod render;
mod scheduler;
mod settings;
mod settings_spawn;
mod start_menu;
mod weather;
mod wechat_icons;
mod win32_overlay;
mod win_event_hook;
mod win_key_hook;

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use astrabar::core::config::{set_tray_icon_size, tray_icon_size, MailAccount};
use astrabar::core::mail::{
    mark_read_locally, mark_unread_locally, spawn_accounts, MailMessage, MailNotify, MailReadQueue,
    MailSnapshot, MailUnreadQueue,
};
use astrabar::core::system::hotkey::{
    handle_hotkey, register_quit_hotkey, unregister_hotkeys, HK_QUIT,
};
use astrabar::core::system::{MainMutex, TaskbarHider};
use astrabar::core::translate::TranslateConfig;
use astrabar::core::tray::appicon::{
    exe_from_pid, icon_from_exe_hd, icon_from_hwnd, is_shell_host_exe, pid_from_hwnd,
};
use astrabar::core::tray::tray_enum::enumerate;
use astrabar::core::tray::tray_icon::pixels_blank;
use astrabar::core::tray::tray_registry;
use astrabar::core::tray::{
    cancel_watch_pid, hover_mode, invalidate_flyout_watches, move_host_to, send_click, send_hover,
    set_hover_mode, watch_flyout, Button, FlyoutSide, FlyoutWatch, IconEntry, IconPixels, IconTable,
    Placement, PlacementTable, TrayHost, TrayIdentity,
};
use chrono::Datelike;
use render::{gdiplus_shutdown, gdiplus_startup, Canvas, Fonts, IconBitmap};
use weather::WeatherSnapshot;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::GdiPlus::GpFont;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::Graphics::Gdi::{ScreenToClient, ValidateRect};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DispatchMessageW, FindWindowW, GetCursorPos,
    GetForegroundWindow, GetMessageW, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage,
    SetCursor, SetTimer, TranslateMessage,
    HTCLIENT, HTTRANSPARENT, IDC_ARROW, IDC_HAND, IDC_IBEAM, MA_NOACTIVATE, MSG, SW_SHOWNORMAL,
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_HOTKEY, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCHITTEST, WM_PAINT,
    WM_RBUTTONDOWN, WM_SETCURSOR, WM_TIMER,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
/// Win 键钩子用 PostMessage 投递到开始菜单窗口，切回 UI 线程再碰窗口状态。
const WM_START_TOGGLE: u32 = 0x8000 + 1;
use win_event_hook::WM_APP_REFRESH;
/// 低级鼠标钩子把光标位于胶囊上的滚轮转发到这里。
use mouse_wheel_hook::WM_CAPSULE_WHEEL;

use win32_overlay::{
    create_overlay_window, enable_per_monitor_dpi_awareness, enumerate_monitors,
    inside_rounded_rect, inside_sticky_capsule, monitor_for_window, place_overlay, Monitor,
};
// 视觉令牌真源：动效时长与圆角档位，子模块统一通过 crate::motion / crate::radius 引用。
use astrabar_tokens::{motion, radius};

// 以下是 96 DPI 下的设计尺寸（物理像素），实际使用前乘 Metrics::scale。
const DESIGN_DOCK_WIDTH: f32 = 720.0;
const DESIGN_DOCK_HEIGHT: f32 = 64.0;
const DESIGN_DOCK_RADIUS: f32 = radius::R_PANEL;
const DESIGN_DOCK_MIN_WIDTH: f32 = 120.0;
const DESIGN_DOCK_PAD: f32 = 20.0;
/// 收起态先按这个值创建，随后按首行内容实测宽度自适应。
const DESIGN_CAPSULE_WIDTH: f32 = 340.0;
/// 收起态最小宽度，避免只有时钟/日期时胶囊过窄。
const DESIGN_CAPSULE_MIN_WIDTH: f32 = 240.0;
/// 收起态最大宽度，长文案也不拉成横条；展开尺寸由各模块自己决定。
const DESIGN_CAPSULE_MAX_WIDTH: f32 = 420.0;
const DESIGN_CAPSULE_HEIGHT: f32 = 44.0;
const DESIGN_CAPSULE_RADIUS: f32 = radius::R_PANEL;
/// 吸顶样式：从顶边全宽内凹到主体宽度的肩部尺寸。
const DESIGN_CAPSULE_SHOULDER_W: f32 = 14.0;
const DESIGN_CAPSULE_SHOULDER_H: f32 = 12.0;
const DESIGN_SLOT_BASE: f32 = 46.0;
const DESIGN_SLOT_GAP: f32 = 6.0;
const DESIGN_ICON_BASE: f32 = 30.0;
const DESIGN_ICON_GROW: f32 = 4.0;
const DESIGN_CAPSULE_GAP: f32 = 14.0;
/// 普通胶囊模式距显示器顶边的空隙；吸顶模式为 0。
const DESIGN_CAPSULE_TOP_GAP: f32 = 6.0;
/// 吸顶模式顶边上溢（物理像素）：玻璃主题的填充顶边是半透明、描边还内收了 `scale`，
/// 只推 1px 会把那条半透明边留在屏幕内成一道灰缝。按缩放把描边内收距离整体推出屏幕，
/// 屏幕顶第一行才落在实色区域；上溢量始终小于肩高，不会裁掉首行内容。
fn capsule_sticky_overscan(scale: f32) -> i32 {
    (scale.ceil() as i32).max(1) + 1
}
/// 芯片图标与时钟字号一致（18 会显得比时钟大一圈，整行不齐）。
const DESIGN_CHIP_ICON: f32 = 16.0;
/// 托盘图标按 96 DPI 下 40px 请求，缩放屏上要跟着放大源图，避免位图被拉伸糊掉。
const DESIGN_ICON_REQUEST: f32 = 40.0;

/// 托盘侧最多摆几格；程序侧的上限在 apps::WINDOW_MAX。
const TRAY_MAX: usize = 12;
/// 两端各留一个固定格：左侧开始菜单、右侧显示桌面。
const SLOT_MAX: usize = apps::WINDOW_MAX + TRAY_MAX + 2;
const ANIM_MS: u32 = 16;
/// 胶囊展开/切换动画固定时长：与跨度无关，避免大跨度缩小拖沓。
/// 取自 motion 令牌的面板进入档（180ms）。
const ANIM_DURATION: f32 = motion::ENTER_MS as f32 / 1000.0;

const TIMER_DATA: usize = 1;
const TIMER_ANIM: usize = 2;
/// 开始菜单/自绘右键菜单的「点窗外收起」轮询，菜单可见时才挂。
const TIMER_POPUP: usize = 4;

// ---- split modules ----
mod app;
mod capsule;
mod dock;
mod model;
mod palette;
mod support;

pub use app::*;
pub use capsule::*;
pub use dock::*;
pub use model::*;
pub use support::*;

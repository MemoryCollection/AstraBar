#![allow(unused_imports)]
//! @file       appicon.rs
//! @role      从 HWND / exe 读取程序真实图标（Dock 唯一图标来源）
//! @functions
//!   - RunningApp                          一个运行中的任务栏程序（句柄/PID/标题/exe/图标像素）
//!   - taskbar_windows() -> Vec<(hwnd,pid,title)>   轻量枚举（不取图标），Dock 每秒判脏
//!   - collect_running(size) -> Vec<RunningApp>  枚举当前有任务栏按钮的程序并取真实图标
//!   - icon_from_hwnd(hwnd, size) -> Result<IconPixels, String>  从窗口 WM_GETICON / 类图标取像素
//!   - icon_from_exe(path, size) -> Result<IconPixels, String>   从 exe 路径取 Shell 大图标像素
//!   - icon_from_exe_hd(path, size) -> Result<IconPixels, String> 按原生尺寸从 exe 资源提取高清图标（先查原生尺寸再取「不小于目标的最小者」，缩放交给渲染层）
//!   - icon_native_sizes(path) -> Vec<u32>  枚举 exe 图标组的原生边长（PrivateExtractIconsW 对缺失尺寸会「拉」图，先问清楚有哪些）
//!   - pid_from_hwnd(hwnd) -> u32           取窗口所属进程 PID（去重）
//!   - exe_from_hwnd(hwnd) -> String        取窗口所属进程的可执行文件路径
//!   - exe_from_pid(pid) -> String          按 PID 取 exe 路径（托盘托管模式只有 PID）
//!   - activate_or_minimize(hwnd)           点击前前台（含 WM_MOUSEACTIVATE 记录）则最小化，否则激活（应在 with_state 借用外调用）
//!   - close_windows(hwnd, pid)             向该 PID 的可见顶层窗口投递 WM_CLOSE（不强杀）
//!   - launch(path) -> bool                 ShellExecute 启动程序（开始菜单/Dock 点击）
//!   - reveal_in_explorer(path) -> bool     固定项右键在资源管理器中选中 exe
//!   - wide(text) -> Vec<u16>               (private) UTF-16 零结尾缓冲
//!   - is_taskbar_app(hwnd) -> bool         (private) 任务栏程序过滤（可见/非幽灵化/无 owner/非工具窗）
//!   - is_cloaked(hwnd) -> bool             (private) DWM 幽灵化判定（挂起 UWP / 其它虚拟桌面）
//! @depends    windows-rs (Win32/GDI/Dwm/Shell), tray_icon::rasterize_icon
//! @state      `is_taskbar_app` 过滤 DWM cloaked 窗口（挂起的 UWP / 其它虚拟桌面）；
//!             `icon_from_exe_hd` 只取原生尺寸，系统不再拉图，`icon_native_sizes` 枚举 RT_GROUP_ICON；
//!             Dock 三类图标来源都走真实程序图标，按 PID 去重并排除自身进程；
//!             `taskbar_windows` 提供不取图标的轻量枚举供 Dock 判脏；
//!             菜单由 Dock 自绘，激活/最小化的前台判据含 100ms 采样，关闭走 WM_CLOSE

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE, HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::LibraryLoader::{
    EnumResourceNamesW, FindResourceW, LoadLibraryExW, LoadResource, LockResource, SizeofResource,
    LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{ShellExecuteW, SHGetFileInfoW, SHGFI_ICON, SHGFI_LARGEICON, SHFILEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, GetClassNameW, GetClassLongPtrW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HICON,
    IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW, PrivateExtractIconsW, SendMessageTimeoutW,
    SetForegroundWindow, ShowWindow, GCLP_HICON, GCLP_HICONSM, GW_OWNER, GWL_EXSTYLE, ICON_BIG, ICON_SMALL,
    SMTO_ABORTIFHUNG, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, WM_CLOSE, WM_GETICON,
    WS_EX_TOOLWINDOW,
};

use super::tray_icon::{rasterize_icon, IconPixels};

// ---- split modules ----
mod actions;
mod icon;
mod process;
mod window_ctl;

pub use actions::*;
pub use icon::*;
pub use process::*;
pub use window_ctl::*;

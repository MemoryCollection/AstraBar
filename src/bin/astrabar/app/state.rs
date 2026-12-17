use super::*;

pub struct AppState {
    pub docks: Vec<DockWindow>,
    pub capsule: CapsuleWindow,
    /// 通用通知横幅窗口；hwnd 单独持有，便于在 overlay_proc 里按窗口分发。
    pub banner: banner::BannerStack,
    pub banner_hwnd: HWND,
    pub shared: Shared,
    pub icon_table: Arc<IconTable>,
    pub placements: Arc<PlacementTable>,
    pub tx: mpsc::Sender<UiEvent>,
    pub rx: mpsc::Receiver<UiEvent>,
    /// 独立邮箱架构的 IPC 桥接句柄；退出时停监听线程。
    pub mail_bridge: Option<MailBridge>,
    /// 翻译凭据：只在构造时从 data/translate.json 读一次，不进代码/仓库。
    pub translate_cfg: Option<TranslateConfig>,
    /// Dock 布局偏好（托盘顺序/隐藏、固定程序），设置页写盘后热加载。
    pub dock_cfg: dock_config::DockConfig,
    /// 托盘与运行程序格去重开关（settings.json 热加载）。
    pub dock_dedupe: bool,
    /// 主程序 Dock/胶囊是否跟随系统 DPI 变化（settings.json 热加载，默认关闭）。
    pub main_follow_system_dpi: bool,
    /// 关闭跟随时主界面锁定的缩放倍率（设置页切换关闭时写入）。
    pub main_fixed_scale: f32,
    /// 通知横幅是否跟随系统 DPI 变化（settings.json 热加载，默认关闭）。
    pub banner_follow_system_dpi: bool,
    /// 关闭跟随时横幅锁定的缩放倍率（设置页切换关闭时写入）。
    pub banner_fixed_scale: f32,
    /// 顶部胶囊 / Dock 各自的整体缩放倍率（settings.json 热加载）。
    pub capsule_zoom: f32,
    pub dock_zoom: f32,
    /// 主屏矩形：Dock 高度变化后给横幅重新定位。
    pub primary_monitor: Monitor,
    /// 设置页用的托盘全量列表（含隐藏项），每次托盘刷新时更新。
    pub tray_list: dock_config::TrayList,
    /// 开始菜单窗口与固定应用配置。
    pub start_menu: start_menu::StartMenuWindow,
    pub start_cfg: start_menu::StartConfig,
    /// 自绘右键菜单（运行中程序格 / 多窗口选择菜单）与当前目标快照。
    pub menu: popup_menu::PopupMenu,
    pub menu_app: Option<AppMenuInfo>,
    /// 左键窗口选择菜单对应的窗口句柄（与菜单项下标一一对应）。
    pub menu_pick: Option<Vec<HWND>>,
    /// Win 键钩子；持有到进程退出，Drop 时补齐按下/抬起账本。
    pub win_hook: Option<win_key_hook::WinKeyHook>,
    /// 窗口事件钩子：运行程序列表/前台变化事件驱动，替代 200ms 全量轮询。
    pub event_hooks: Vec<windows::Win32::UI::Accessibility::HWINEVENTHOOK>,
    /// 上次全量窗口扫描时间；None 表示还没扫过（启动首帧必须扫一次）。
    pub last_windows_scan: Option<Instant>,
    /// 展开面板的滚轮转发钩子；未展开时禁用，避免吞掉其他窗口的滚轮。
    pub _wheel_hook: Option<mouse_wheel_hook::MouseWheelHook>,
    pub wheel_enabled: Arc<AtomicBool>,
    pub takeover_win: Arc<AtomicBool>,
    /// 配置文件修改时间：变了就热加载，不要求重启程序。
    pub module_stamp: Option<SystemTime>,
    pub account_stamp: Option<SystemTime>,
    pub settings_stamp: Option<SystemTime>,
    pub dock_stamp: Option<SystemTime>,
    /// 天气配置戳：Slint 设置进程写 qweather.conf 后触发取数线程重读。
    pub weather_stamp: Option<SystemTime>,
    pub last_config_check: Instant,
    /// 日历到期提醒的检查节流（每 30 秒一次）。
    pub last_calendar_check: Instant,
    pub last_generation: u64,
    pub last_clock_secs: i64,
}

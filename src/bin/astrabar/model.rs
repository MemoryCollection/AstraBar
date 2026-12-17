use super::*;

/// 所有 DESIGN_* 常量的基准 DPI。关闭 DPI 跟随时按「锁定倍率 × 该值」换算，
/// 这样既不跟系统缩放漂移，也能保留用户锁定时看到的尺寸。
pub const DESIGN_DPI: u32 = 96;

/// 把锁定倍率换算成 Metrics 可接受的 DPI 值。
pub fn fixed_dpi(scale: f32) -> u32 {
    let scale = if scale.is_finite() { scale.clamp(0.5, 3.0) } else { 1.0 };
    (DESIGN_DPI as f32 * scale).round().max(48.0) as u32
}

/// 一块屏的布局尺寸：设计值 × (dpi/96) × 模块自己的缩放倍率。
/// 全部换算成物理像素后再交给 GDI+ 和 SetWindowPos，业务代码只认 Metrics，不再碰常量。
/// 胶囊和 Dock 各自传入 zoom，互不影响；字体、槽位、圆角、间距都只读这里的 scale，
/// 因此整体缩放天然等比，不会只放大字体或只放大窗口。
#[derive(Clone, Copy)]
pub struct Metrics {
    pub scale: f32,
    pub dock_width_max: i32,
    pub dock_height: i32,
    pub dock_radius: f32,
    pub dock_min_width: i32,
    pub dock_pad: i32,
    pub capsule_width: i32,
    pub capsule_min_width: i32,
    pub capsule_max_width: i32,
    pub capsule_expanded_width: i32,
    pub capsule_height: i32,
    pub capsule_expanded_height: i32,
    pub capsule_radius: f32,
    pub capsule_shoulder_w: f32,
    pub capsule_shoulder_h: f32,
    pub slot_base: f32,
    pub slot_gap: f32,
    pub icon_base: f32,
    pub icon_grow: f32,
    pub capsule_gap: f32,
}

impl Metrics {
    pub fn new(dpi: u32, zoom: f32) -> Self {
        let dpi_scale = (dpi.max(48) as f32 / 96.0).clamp(0.75, 3.0);
        // 设置页把 zoom 限在 0.7~2.0；这里再兜一次底，避免手改配置写出离谱尺寸。
        let zoom = if zoom.is_finite() { zoom.clamp(0.7, 2.0) } else { 1.0 };
        let scale = (dpi_scale * zoom).clamp(0.6, 4.0);
        let px = |v: f32| (v * scale).round() as i32;
        Self {
            scale,
            dock_width_max: px(DESIGN_DOCK_WIDTH),
            dock_height: px(DESIGN_DOCK_HEIGHT),
            dock_radius: DESIGN_DOCK_RADIUS * scale,
            dock_min_width: px(DESIGN_DOCK_MIN_WIDTH),
            dock_pad: px(DESIGN_DOCK_PAD),
            capsule_width: px(DESIGN_CAPSULE_WIDTH),
            capsule_min_width: px(DESIGN_CAPSULE_MIN_WIDTH),
            capsule_max_width: px(DESIGN_CAPSULE_MAX_WIDTH),
            capsule_expanded_width: px(weather::EXPANDED_WIDTH.max(clipboard::EXPANDED_WIDTH)),
            capsule_height: px(DESIGN_CAPSULE_HEIGHT),
            // 展开态 = 首行 + 天气详情区（同一窗口内长高，不另开浮窗）。
            capsule_expanded_height: px(DESIGN_CAPSULE_HEIGHT + weather::EXPANDED_HEIGHT),
            capsule_radius: DESIGN_CAPSULE_RADIUS * scale,
            capsule_shoulder_w: DESIGN_CAPSULE_SHOULDER_W * scale,
            capsule_shoulder_h: DESIGN_CAPSULE_SHOULDER_H * scale,
            slot_base: DESIGN_SLOT_BASE * scale,
            slot_gap: DESIGN_SLOT_GAP * scale,
            icon_base: DESIGN_ICON_BASE * scale,
            icon_grow: DESIGN_ICON_GROW * scale,
            capsule_gap: DESIGN_CAPSULE_GAP * scale,
        }
    }

    /// 一次性小间距（外边距、行距）直接按比例算，不必单列字段。
    pub fn px(&self, design: f32) -> i32 {
        (design * self.scale).round() as i32
    }

    /// 模块开关变化时重置画布最大尺寸；实际展开尺寸按当前模块另算。
    pub fn set_capsule_modules(&mut self, modules: &[CapsuleModule]) {
        let (w, h) = canvas_expanded_design(modules);
        self.capsule_expanded_width = (w * self.scale).round() as i32;
        self.capsule_expanded_height = (h * self.scale).round() as i32;
    }

    /// 当前模块自己的展开尺寸（设计值 × scale）。
    pub fn module_expanded_size(&self, module: CapsuleModule) -> (i32, i32) {
        let (w, h) = module_expanded_design(module);
        ((w * self.scale).round() as i32, (h * self.scale).round() as i32)
    }
}

/// 托盘侧的一格。key 用于跨刷新保持槽位稳定，icon 缓存已建好的 GDI+ 位图。
pub struct DockApp {
    /// 进程内去重键（PID / HWND+UID），刷新时认同一格。
    pub key: String,
    /// 托盘图标所属进程，0 表示未知；与运行程序格去重时优先按它精确匹配。
    pub pid: u32,
    /// 跨重启稳定键（GUID / exe / 标题），用于顺序与隐藏配置。
    pub stable_key: String,
    pub hwnd: usize,
    pub uid: u32,
    pub tip: String,
    /// 图标所属程序 exe：托盘图标原生多为 16/20px，放大到 Dock 会糊；
    /// 有 exe 时就从它的图标资源里取一张原生大图（任务管理器同款）。
    pub exe: String,
    /// 与 IconEntry 共享同一份 Arc 像素，刷新/合并不拷贝位图。
    pub pixels: std::sync::Arc<IconPixels>,
    pub icon: Option<IconBitmap>,
    /// 当前图标对应的头像签名：微信快照头像换了就重建图标。
    pub icon_sig: String,
    /// 托盘灭帧：只让图标本身闪，槽位背景与位置保持不变。
    pub blink: bool,
}

impl DockApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        key: String,
        pid: u32,
        stable_key: String,
        hwnd: usize,
        uid: u32,
        tip: String,
        exe: String,
        pixels: std::sync::Arc<IconPixels>,
        blink: bool,
    ) -> Self {
        Self { key, pid, stable_key, hwnd, uid, tip, exe, pixels, icon: None, icon_sig: String::new(), blink }
    }

    /// 没有位图（或头像变了）时才建，避免每次刷新都问 exe 要图标。
    ///
    /// 微信进程优先用快照头像当图标（多开各用各的账号头像），
    /// 头像缺失/解码失败才退回 exe 原生图标，再退回托盘推送来的小图标。
    pub fn refresh_icon(&mut self, request_size: u32) {
        let avatar = crate::wechat_icons::icon(self.pid, &self.exe);
        let sig = avatar.as_ref().map(|(_, s)| s.clone()).unwrap_or_default();
        if self.icon.is_some() && self.icon_sig == sig {
            return;
        }
        self.icon_sig = sig;
        if let Some((pixels, _)) = avatar {
            if let Some(icon) = IconBitmap::new(&pixels) {
                self.icon = Some(icon);
                return;
            }
        }

        let mut source = None;
        if !self.exe.is_empty() && !is_shell_host_exe(&self.exe) {
            source = icon_from_exe_hd(&self.exe, request_size).ok();
        }
        let pixels = source.filter(|p| !p.is_empty()).map(std::sync::Arc::new)
            .unwrap_or_else(|| self.pixels.clone());
        self.icon = IconBitmap::new(&pixels);
    }

    /// 用新一帧覆盖旧信息。灭帧（空白图标）或像素没变时复用旧位图，
    /// 避免微信「显示→消失→显示」把槽位和图标一起刷掉。
    pub fn absorb(&mut self, old: DockApp) {
        let blank = self.pixels.is_empty() || pixels_blank(&self.pixels);
        let same = !blank
            && self.pixels.width == old.pixels.width
            && self.pixels.height == old.pixels.height
            && self.pixels.rgba == old.pixels.rgba;
        if blank {
            self.pixels = old.pixels;
        }
        if (blank || same) && old.icon.is_some() {
            self.icon = old.icon;
            self.icon_sig = old.icon_sig;
        }
    }
}

/// 合并新旧托盘列表：已在 Dock 上的保持原槽位顺序，新的追加到末尾。
/// 这样微信闪烁、程序增删都不会让整排图标跳位。
pub fn merge_apps(previous: Vec<DockApp>, mut fresh: Vec<DockApp>) -> Vec<DockApp> {
    let mut out = Vec::with_capacity(fresh.len());
    for old in previous {
        if let Some(pos) = fresh.iter().position(|a| a.key == old.key) {
            let mut app = fresh.remove(pos);
            app.absorb(old);
            out.push(app);
        }
    }
    out.extend(fresh);
    out
}

/// 顶部胶囊上的可热加载模块。开关来自 data/modules.json，后期设置页直接改这个文件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapsuleModule {
    Weather,
    Mail,
    /// 剪贴板历史入口：和天气/邮箱一样在首行占一枚芯片。
    Clipboard,
}

/// 每个模块独立决定自己的展开卡片尺寸（96 DPI 设计值）。
pub fn module_expanded_design(module: CapsuleModule) -> (f32, f32) {
    match module {
        CapsuleModule::Weather => (
            weather::EXPANDED_WIDTH,
            DESIGN_CAPSULE_HEIGHT + weather::EXPANDED_HEIGHT,
        ),
        // 邮箱已经拆成独立进程：芯片点击直接拉起 mail-app，胶囊不再展开邮箱面板。
        CapsuleModule::Mail => (0.0, 0.0),
        CapsuleModule::Clipboard => (
            clipboard::EXPANDED_WIDTH,
            DESIGN_CAPSULE_HEIGHT + clipboard::EXPANDED_HEIGHT,
        ),
    }
}

/// 画布按已启用模块里最大的展开尺寸分配一次，开合/切换不重建 DIB。
pub fn canvas_expanded_design(modules: &[CapsuleModule]) -> (f32, f32) {
    modules.iter().fold(
        module_expanded_design(CapsuleModule::Weather),
        |(w, h), module| {
            let (mw, mh) = module_expanded_design(*module);
            (w.max(mw), h.max(mh))
        },
    )
}

/// 展开区画布尺寸：首行高度固定，只有详情区随字号倍率放大。
pub fn capsule_canvas_size(m: Metrics, factor: f32) -> (i32, i32) {
    let header = m.capsule_height as f32;
    let section = m.capsule_expanded_height as f32 - header;
    (
        (m.capsule_expanded_width as f32 * factor).round() as i32,
        (header + section * factor).round() as i32,
    )
}

pub enum UiEvent {
    Weather(WeatherSnapshot),
    /// 独立监听进程汇总的未读数（按账号，主程序只累加显示）。
    MailUnread(usize),
    /// 通用通知：任何模块都能投递，右下角横幅统一堆叠展示。
    Notice(banner::Notice),
    /// Dock 配置已变更（托盘顺序/隐藏、固定程序），立即重新应用。
    DockConfig,
    /// 统一调度器到点：由 UI 线程执行 settings.json 等配置的热加载。
    ConfigTick,
    /// WiFi→定位绑定命中，让调度器提前跑一次天气取数。
    WeatherWake,
    /// 百度翻译后台结果：key 用来认领是当前邮件还是当前剪贴板条目。
    Translate(String, Result<String, String>),
}

pub struct Shared {
    /// 左半：正在运行的程序（任务栏按钮）。
    pub windows: Vec<apps::WinApp>,
    /// 右半：托盘图标。
    pub tray: Vec<DockApp>,
    pub clock: String,
    pub date: String,
    pub weather: String,
    /// 完整天气快照，供点击胶囊后弹出的详情面板绘制。
    pub weather_snapshot: WeatherSnapshot,
    /// 胶囊邮箱芯片上的未读数；正文与账号都在独立邮箱进程里，主程序只留这个数字。
    pub mail_unread: usize,
    /// 天气详情滚动的物理像素（2 倍字号时面板可能高于屏幕）。
    pub weather_scroll: f32,
    /// 天气面板顶部预警条是否展开全文。
    pub weather_warn_expanded: bool,
    /// 剪贴板条目的译文，key 变了就失效，避免串内容。
    pub clipboard_translation: Option<(String, String)>,
    pub clipboard_translating: bool,
    /// 剪贴板历史与面板选中项（200ms 轮询系统剪贴板）。
    pub clipboard: Arc<Mutex<clipboard::History>>,
    pub clipboard_selected: Option<usize>,
    /// 剪贴板列表滚动的起始条目下标（列表只显示 6 行）。
    pub clipboard_scroll: usize,
    pub clipboard_notice: String,
    pub clipboard_notice_until: Instant,
    /// 当前启用的胶囊模块，首行文案与展开区都按它过滤。
    pub modules: Vec<CapsuleModule>,
    /// 展开区字号倍率，设置页改 settings.json 后 2 秒内热加载。
    pub capsule_font_scale: f32,
    /// 顶部胶囊与 Dock 共用的外观主题，设置页写盘后 2 秒内热加载。
    pub ui_theme: settings::UiTheme,
}

/// Dock 上的一格是程序还是托盘图标。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    /// 左端固定格：开始菜单。
    Start,
    Window(usize),
    Tray(usize),
    /// 固定格：快速设置面板（Dioxus 子进程）。
    QuickPanel,
    /// 右端固定格：显示桌面（等价 Win+D）。
    ShowDesktop,
}

pub struct DockWindow {
    pub hwnd: HWND,
    /// 本屏原始 DPI 与设置页的 Dock 缩放；重建 Metrics 时两者都要带进去。
    pub dpi: u32,
    pub zoom: f32,
    pub metrics: Metrics,
    /// 字体跟着本屏 DPI 建，多屏缩放不一致时每个窗口各用各的。
    pub fonts: Fonts,
    pub canvas: Canvas,
    /// 当前面板宽度，跟着格数变化。
    pub width: i32,
    pub x: i32,
    pub y: i32,
    pub monitor_left: i32,
    pub monitor_top: i32,
    pub monitor_width: i32,
    pub monitor_bottom: i32,
    pub hover: Option<usize>,
    /// 上一次命中的格是哪一类：托盘格要在离开时补一条悬停离开消息。
    pub hover_kind: Option<SlotKind>,
    /// 当前悬停图标的浮窗一次性守位；离开/切换/DPI 变化时 Drop 即停止。
    pub flyout_watch: Option<FlyoutWatch>,
    pub progress: [f32; SLOT_MAX],
    pub target: [f32; SLOT_MAX],
    pub last_tick: Instant,
    pub tracking: bool,
    /// 左键按下时记录的格；移动超过阈值才算拖动，否则抬起时当普通点击。
    pub press: Option<(SlotKind, i32, usize)>,
    pub dragging: bool,
    /// 拖动时显示的插入目标（plan 下标）。
    pub drop_at: Option<usize>,
    /// 拖动源格在 plan 中的下标。
    pub drag_from: Option<usize>,
    /// 托盘格双击判定：上次左键点击的图标身份 (hwnd, uid) 与时刻。
    /// 窗口类未注册 CS_DBLCLKS，系统不会发 DBLCLK，只能自己按时间阈值判定。
    pub last_click: Option<(usize, u32, Instant)>,
}

pub fn slot_counts(shared: &Shared) -> (usize, usize) {
    (
        shared.windows.len().min(apps::WINDOW_MAX),
        shared.tray.len().min(TRAY_MAX),
    )
}

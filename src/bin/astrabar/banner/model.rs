use super::*;

/// 通用图标种类。横幅只负责画图形，不认识业务含义。
/// Mail/Info 为后续模块（邮箱验证码、系统提示）预留。
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeIcon {
    Warning,
    Mail,
    Info,
}

/// 点击卡片主体后的跳转目标。投递方声明，横幅只负责把动作交回主程序，不认识模块细节。
/// 邮箱改为带账号/UID，用于唤起独立 mail-app.exe 并定位邮件。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum NoticeAction {
    #[default]
    None,
    /// 展开顶部胶囊的天气详情。
    Weather,
    /// 唤起独立邮箱 exe 并定位到指定邮件。
    Mail { account_id: String, uid: u32 },
    /// 唤起独立日历窗口。
    Calendar,
}

/// 一条通用通知。任何模块构造它、通过 channel 投递即可，横幅层不绑定具体业务。
#[derive(Clone, Debug)]
pub struct Notice {
    /// 去重键，投递方生成（如天气预警用 title+pubTime）。相同 id 不会重复弹。
    pub id: String,
    pub icon: NoticeIcon,
    /// 图标圆角方块的 ARGB 背景色，由投递方按语义给定。
    pub accent: u32,
    pub title: String,
    /// 正文行，逐行绘制；过长自动折行，最多展示 MAX_BODY_ROWS 行。
    pub lines: Vec<String>,
    /// 底部灰色提示（兼容旧调用；新布局改用 source 显示「来自：xxx」）。
    pub footer: String,
    /// 页脚来源说明（如「邮件应用」），绘制时加「来自：」前缀。
    pub source: String,
    /// 点卡片主体或右侧「查看详情」按钮时触发的跳转（右上 × 始终是关闭）。
    pub action: NoticeAction,
}

impl Notice {
    pub fn new(id: impl Into<String>, icon: NoticeIcon, accent: u32, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            icon,
            accent,
            title: title.into(),
            lines: Vec::new(),
            footer: String::new(),
            source: String::new(),
            action: NoticeAction::None,
        }
    }

    /// 链式加一行正文；正文按传入顺序从上到下排。
    pub fn line(mut self, text: impl Into<String>) -> Self {
        self.lines.push(text.into());
        self
    }

    pub fn footer(mut self, text: impl Into<String>) -> Self {
        self.footer = text.into();
        self
    }

    /// 页脚来源说明，绘制时加「来自：」前缀（如「邮件应用」→「来自：邮件应用」）。
    pub fn source(mut self, text: impl Into<String>) -> Self {
        self.source = text.into();
        self
    }

    /// 声明点击卡片后跳转到哪个模块。
    pub fn action(mut self, action: NoticeAction) -> Self {
        self.action = action;
        self
    }
}

pub struct NoticeItem {
    pub notice: Notice,
    pub born: Instant,
    /// 用户点了关闭：进入淡出，播完再移除。
    pub closing_at: Option<Instant>,
    /// 按正文宽度截断后的单行标题（超出补省略号，不参与折行）。
    pub title_text: String,
    /// 正文按卡片宽度折行后的结果（已考虑 MAX_BODY_ROWS 上限）。
    pub body_rows: Vec<String>,
    /// 本卡片实际高度（物理像素）= 最小高度 + 多出正文行的行高。
    pub card_h: f32,
}

impl NoticeItem {
    pub fn progress(&self, now: Instant) -> Option<f32> {
        // 三段进度统一走 phase_progress，时长/钳位规则只有一处定义。
        if let Some(at) = self.closing_at {
            let out = phase_progress(now, at, DISMISS_OUT);
            if out >= 1.0 {
                return None;
            }
            return Some(1.0 - out);
        }
        let age = now.saturating_duration_since(self.born);
        if age >= SLIDE_IN + HOLD + SLIDE_OUT {
            return None;
        }
        if age < SLIDE_IN {
            return Some(phase_progress(now, self.born, SLIDE_IN));
        }
        if age < SLIDE_IN + HOLD {
            return Some(1.0);
        }
        Some(1.0 - phase_progress(now, self.born + SLIDE_IN + HOLD, SLIDE_OUT))
    }

    /// 当前是否处于需要逐帧重绘的阶段（滑入 / 关闭淡出 / 自然淡出）。
    /// 停留期 progress 恒为 1.0，画面完全静止，跳帧不清屏也不丢视觉状态。
    pub fn frame_animating(&self, now: Instant) -> bool {
        if let Some(at) = self.closing_at {
            return now.saturating_duration_since(at) < DISMISS_OUT;
        }
        let age = now.saturating_duration_since(self.born);
        age < SLIDE_IN || age >= SLIDE_IN + HOLD
    }

    /// 下一个需要恢复逐帧的时刻。停留期用它在定时器上一次性长睡，
    /// 睡醒正好落在淡出起点，省掉 6 秒停留期里 ~375 次空帧唤醒。
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        if let Some(at) = self.closing_at {
            let end = at + DISMISS_OUT;
            return (now < end).then_some(end);
        }
        let fade_start = self.born + SLIDE_IN + HOLD;
        let end = fade_start + SLIDE_OUT;
        if now < fade_start {
            Some(fade_start)
        } else if now < end {
            Some(now) // 淡出中本应逐帧；兜底立即醒
        } else {
            None
        }
    }
}

/// 横幅动画定时器 ID；main 的消息循环也用这个值区分。
pub const BANNER_TIMER_ID: usize = 4;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    Settings,
    Shutdown,
    Restart,
    Lock,
}

impl PowerAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Settings => "设置",
            Self::Shutdown => "关机",
            Self::Restart => "重启",
            Self::Lock => "锁定",
        }
    }
}

#[derive(Clone, Debug)]
pub enum StartClick {
    Pin(usize),
    App(usize),
    Power(PowerAction),
    ToggleAll,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Pin(usize),
    App(usize),
    Power(PowerAction),
    ToggleAll,
}

#[derive(Clone, Copy)]
pub struct HBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HBox {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

pub struct StartMenuWindow {
    pub hwnd: HWND,
    pub canvas: Canvas,
    pub fonts: Fonts,
    pub scale: f32,
    pub width: i32,
    pub height: i32,
    pub x: i32,
    pub y: i32,
    pub pins: Vec<StartPin>,
    pub apps: Vec<StartApp>,
    pub expanded: bool,
    pub scroll: usize,
    pub icons: HashMap<String, IconBitmap>,
    pub hits: Vec<(HBox, Hit)>,
    pub hover: Option<Hit>,
    pub click: Option<StartClick>,
    pub visible: bool,
    /// show 时的鼠标按键状态；窗外收起只认新的按下沿，避免把唤出时的按键误判。
    pub prev_down: bool,
    /// 锚点与所在屏幕；「所有应用」展开后高度变化，据此重新垂直居中。
    pub placement: Option<((i32, i32), Monitor)>,
}

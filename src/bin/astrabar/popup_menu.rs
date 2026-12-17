#![allow(non_snake_case)]
//! 自绘右键菜单：与 Dock / 胶囊同一套配色和圆角，替掉系统菜单的白色方块。
//!
//! 一个 TOPMOST + LAYERED + NOACTIVATE 分层窗 + 一张 DIB，关闭时 ShowWindow(false)，
//! 不额外起消息循环；点窗外由 UI 线程的 60ms 定时器回收。

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, LoadCursorW, SetCursor, SetWindowPos, ShowWindow, WNDPROC, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN,
};

use crate::render::{Canvas, Fonts};
use crate::win32_overlay::{create_overlay_window, Monitor};

const MENU_MAX_W: i32 = 360;
const MENU_MAX_H: i32 = 520;
const ITEM_H: f32 = 34.0;
const PAD: f32 = 8.0;
const SEP_H: f32 = 9.0;

fn PANEL() -> u32 { crate::palette::popup_panel() }
fn BORDER() -> u32 { crate::palette::popup_border() }
fn HOVER() -> u32 { crate::palette::popup_hover() }
fn TEXT() -> u32 { crate::palette::text() }
fn FAINT() -> u32 { crate::palette::text_faint() }

#[derive(Clone, Debug)]
pub enum MenuLine {
    Item(String),
    Separator,
}

pub struct PopupMenu {
    pub hwnd: HWND,
    canvas: Canvas,
    fonts: Fonts,
    scale: f32,
    lines: Vec<MenuLine>,
    /// 菜单在屏幕上的矩形（物理像素）。
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    hover: Option<usize>,
    click: Option<usize>,
    visible: bool,
    /// show() 时的鼠标按键状态。窗外点击检测只看「新的按下沿」，
    /// 否则唤出菜单的那次右键（show 时仍处于按下）会在 60ms 后被误判成窗外点击。
    prev_down: bool,
}

impl PopupMenu {
    pub fn new(dpi: u32, proc: WNDPROC) -> Result<Self, Box<dyn std::error::Error>> {
        let hwnd = create_overlay_window(0, 0, 1, 1, proc)?;
        let scale = (dpi.max(48) as f32 / 96.0).clamp(0.75, 3.0);
        // 画布按缩放后的最大尺寸分配：菜单宽高都是物理像素，画布必须装得下，
        // 否则文字/条目会画到 DIB 外面被裁掉。
        let canvas = Canvas::new(
            hwnd,
            (MENU_MAX_W as f32 * scale).round() as i32,
            (MENU_MAX_H as f32 * scale).round() as i32,
        )?;
        let fonts = Fonts::new(scale)?;
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        Ok(Self {
            hwnd,
            canvas,
            fonts,
            scale,
            lines: Vec::new(),
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            hover: None,
            click: None,
            visible: false,
            prev_down: false,
        })
    }

    /// 锚点是屏幕坐标（一般取光标）。菜单优先落在右下，空间不够就翻到左上。
    pub fn show(&mut self, anchor: (i32, i32), monitor: &Monitor, lines: Vec<MenuLine>) {
        self.lines = lines;
        let s = self.scale;
        let mut max_text = 120.0 * s;
        for line in &self.lines {
            if let MenuLine::Item(label) = line {
                max_text = max_text.max(self.canvas.measure_text(label, self.fonts.body, self.fonts.format));
            }
        }
        // 宽高都是物理像素：measure_text 出来的宽度已经含缩放，纵向行高/内边距
        // 是设计值，必须乘 scale。任一维超出画布/屏幕都要夹住，否则菜单窗口比
        // 面板底材大（文字画到窗口外）或 DIB 装不下被裁。
        let max_text_w = max_text + 40.0 * s;
        let design_h = self
            .lines
            .iter()
            .map(|l| match l {
                MenuLine::Item(_) => ITEM_H,
                MenuLine::Separator => SEP_H,
            })
            .sum::<f32>()
            + PAD * 2.0;
        let raw_h = design_h * s;
        let avail_w = ((monitor.right - monitor.left) as f32 - 16.0).max(120.0 * s);
        let avail_h = ((monitor.bottom - monitor.top) as f32 - 16.0).max(80.0 * s);
        self.width = max_text_w
            .min(avail_w)
            .min(self.canvas.width as f32)
            .max(120.0 * s)
            .round() as i32;
        self.height = raw_h
            .min(avail_h)
            .min(self.canvas.height as f32)
            .round() as i32;
        crate::diag::log(
            "menu",
            format!(
                "show lines={} size={}x{} max_text={:.1} scale={:.2} anchor=({},{}) monitor=[{},{},{},{}]",
                self.lines.len(), self.width, self.height, max_text, s,
                anchor.0, anchor.1, monitor.left, monitor.top, monitor.right, monitor.bottom
            ),
        );

        let (ax, ay) = anchor;
        // 菜单优先落在光标右下；右侧空间不够才翻到光标左边。
        // 弹出时的按键已被 prev_down 记为「旧按下」，光标在菜单外也不会误关。
        let mut x = ax + 4;
        if x + self.width > monitor.right - 8 {
            x = ax - self.width - 4;
        }
        let mut y = ay + 4;
        if y + self.height > monitor.bottom - 8 {
            y = ay - self.height - 4;
        }
        // clamp 在 min>max 时会 panic（菜单比屏幕还大）；窗口太小就贴左上角。
        let min_x = monitor.left + 4;
        let max_x = (monitor.right - self.width - 4).max(min_x);
        let min_y = monitor.top + 4;
        let max_y = (monitor.bottom - self.height - 4).max(min_y);
        self.x = x.clamp(min_x, max_x);
        self.y = y.clamp(min_y, max_y);
        self.hover = None;
        self.click = None;
        self.visible = true;
        // 唤出菜单的那次按键可能仍按着（右键弹出尤其如此），把它记为「旧按下」，
        // 否则第一次 tick 会把这次按下当成窗外新点击，菜单一闪就没。
        self.prev_down = mouse_down();
        // 必须用 clamp 后的 self.x/self.y：命中/窗外点击检测用的就是这两个值，
        // 传原始 x/y 会让显示位置和判定位置错位。
        // 与 Dock 同为 TOPMOST：必须显式提到最前，否则重显时可能被 Dock 压住。
        let _ = unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                self.x,
                self.y,
                self.width,
                self.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
        crate::diag::log(
            "menu",
            format!("placed at ({},{}) {}x{}", self.x, self.y, self.width, self.height),
        );
        self.draw();
    }

    pub fn hide(&mut self) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.hover = None;
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    /// 主程序判断「是否还需要窗外点击检测定时器」用。
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn take_click(&mut self) -> Option<usize> {
        self.click.take()
    }

    /// 点窗外 / Esc 时收起。由主窗口定时器驱动，避免设置全局鼠标钩子。
    pub fn tick(&mut self) {
        if !self.visible {
            return;
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let outside = pt.x < self.x || pt.x > self.x + self.width
            || pt.y < self.y || pt.y > self.y + self.height;
        let down = mouse_down();
        // 只认「新的按下沿」：菜单弹出时右键还按着，那一按不能算窗外点击。
        let just_pressed = down && !self.prev_down;
        self.prev_down = down;
        if outside && just_pressed {
            crate::diag::log("menu", format!("outside press at ({},{}) -> hide", pt.x, pt.y));
            self.hide();
        }
    }

    pub fn handle(
        &mut self,
        hwnd: HWND,
        msg: u32,
        _wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        if hwnd != self.hwnd || !self.visible {
            return None;
        }
        match msg {
            WM_MOUSEMOVE => {
                let (x, y) = ((lparam.0 as u32 & 0xffff) as i16 as i32, ((lparam.0 as u32 >> 16) & 0xffff) as i16 as i32);
                let index = self.hit(x as f32, y as f32);
                if index != self.hover {
                    self.hover = index;
                    self.draw();
                }
                let cursor = unsafe {
                    if index.is_some() {
                        LoadCursorW(None, IDC_HAND).ok()
                    } else {
                        LoadCursorW(None, IDC_ARROW).ok()
                    }
                };
                unsafe { SetCursor(cursor) };
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => Some(LRESULT(0)),
            WM_LBUTTONUP => {
                let (x, y) = ((lparam.0 as u32 & 0xffff) as i16 as i32, ((lparam.0 as u32 >> 16) & 0xffff) as i16 as i32);
                if let Some(index) = self.hit(x as f32, y as f32) {
                    if matches!(self.lines[index], MenuLine::Item(_)) {
                        self.click = Some(index);
                    }
                }
                self.hide();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let x = x / self.scale;
        let y = y / self.scale;
        let mut cy = PAD;
        for (index, line) in self.lines.iter().enumerate() {
            let h = match line {
                MenuLine::Item(_) => ITEM_H,
                MenuLine::Separator => SEP_H,
            };
            if y >= cy && y <= cy + h && x >= 0.0 && x <= self.width as f32 / self.scale {
                return Some(index);
            }
            cy += h;
        }
        None
    }

    fn draw(&self) {
        let s = self.scale;
        self.canvas.clear();
        self.canvas.fill_rounded_rect(
            0.0,
            0.0,
            self.width as f32,
            self.height as f32,
            11.0 * s,
            PANEL(),
        );
        // 一圈极淡描边：深色背景在浅色桌面上不至于糊成一块。
        self.canvas.draw_line(1.0, 1.0, self.width as f32 - 1.0, 1.0, BORDER(), 1.0);
        self.canvas.draw_line(1.0, self.height as f32 - 1.0, self.width as f32 - 1.0, self.height as f32 - 1.0, BORDER(), 1.0);

        let mut cy = PAD;
        for (index, line) in self.lines.iter().enumerate() {
            match line {
                MenuLine::Item(label) => {
                    if self.hover == Some(index) {
                        self.canvas.fill_rounded_rect(
                            6.0 * s,
                            (cy + 1.0) * s,
                            self.width as f32 - 12.0 * s,
                            (ITEM_H - 2.0) * s,
                            7.0 * s,
                            HOVER(),
                        );
                    }
                    self.canvas.draw_text(
                        label,
                        16.0 * s,
                        cy * s,
                        self.width as f32 - 26.0 * s,
                        ITEM_H * s,
                        self.fonts.body,
                        self.fonts.format,
                        if self.hover == Some(index) { TEXT() } else { TEXT() },
                    );
                    cy += ITEM_H;
                }
                MenuLine::Separator => {
                    self.canvas.fill_rect(
                        16.0 * s,
                        (cy + SEP_H / 2.0) * s,
                        self.width as f32 - 32.0 * s,
                        1.0,
                        BORDER(),
                    );
                    cy += SEP_H;
                }
            }
        }
        let _ = FAINT();
        self.canvas.present(self.width, self.height);
    }
}

fn mouse_down() -> bool {
    unsafe {
        GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0
    }
}

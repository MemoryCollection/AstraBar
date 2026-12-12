use super::*;

impl StartMenuWindow {
    pub fn new(dpi: u32, proc: WNDPROC) -> Result<Self, Box<dyn std::error::Error>> {
        let hwnd = create_overlay_window(0, 0, 1, 1, proc)?;
        let scale = (dpi.max(48) as f32 / 96.0).clamp(0.75, 3.0);
        let width = (MENU_W * scale).round() as i32;
        // 画布按需长大：收起态只有几百像素高，展开「所有应用」才临时分配整块，
        // 收起后 ensure_canvas 会退回小尺寸（一张 420×700 的 DIB 也有 1MB+）。
        let canvas = Canvas::new(hwnd, width, 1)?;
        let fonts = Fonts::new(scale)?;
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
        Ok(Self {
            hwnd,
            canvas,
            fonts,
            scale,
            width,
            height: 1,
            x: 0,
            y: 0,
            pins: Vec::new(),
            apps: Vec::new(),
            expanded: false,
            scroll: 0,
            icons: HashMap::new(),
            hits: Vec::new(),
            hover: None,
            click: None,
            visible: false,
            prev_down: false,
            placement: None,
        })
    }

    pub fn hide(&mut self) {
        if !self.visible {
            return;
        }
        self.visible = false;
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    /// anchor 是开始按钮中心的屏幕坐标（仅用于日志）；菜单固定在整个屏幕上下左右居中。
    pub fn toggle(&mut self, anchor: (i32, i32), monitor: &Monitor, pins: Vec<StartPin>) {
        if self.visible {
            self.hide();
            return;
        }
        self.pins = pins;
        self.expanded = false; // 「所有应用」默认收起
        self.scroll = 0;
        self.apps.clear();
        self.hover = None;
        self.click = None;
        self.placement = Some((anchor, *monitor));
        self.rebuild_hits();
        crate::diag::log(
            "start",
            format!(
                "toggle ON pins={} size={}x{} anchor=({},{}) monitor=[{},{},{},{}]",
                self.pins.len(), self.width, self.height,
                anchor.0, anchor.1, monitor.left, monitor.top, monitor.right, monitor.bottom
            ),
        );
        self.visible = true;
        self.prev_down = mouse_down();
        self.place();
        self.draw();
    }

    /// 按当前尺寸把菜单摆到整块屏幕的正中央，并同步显示/命中位置。
    pub fn place(&mut self) {
        let Some((_anchor, monitor)) = self.placement else { return };
        let x = monitor.left + (monitor.width() - self.width) / 2;
        let y = monitor.top + (monitor.bottom - monitor.top - self.height) / 2;
        // clamp 在 min>max 时会 panic；窗口比屏幕大就贴左上角。
        let min_x = monitor.left + 8;
        let max_x = (monitor.right - self.width - 8).max(min_x);
        let min_y = monitor.top + 8;
        let max_y = (monitor.bottom - self.height - 8).max(min_y);
        self.x = x.clamp(min_x, max_x);
        self.y = y.clamp(min_y, max_y);
        // 必须用 clamp 后的 self.x/self.y，和命中/窗外检测保持一致。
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
            "start",
            format!("placed at ({},{}) {}x{}", self.x, self.y, self.width, self.height),
        );
    }

    pub fn take_click(&mut self) -> Option<StartClick> {
        self.click.take()
    }

    /// 「所有应用」展开/收起。默认收起，第一次展开时才用后台预热好的缓存。
    pub fn toggle_all(&mut self) {
        self.expanded = !self.expanded;
        self.scroll = 0;
        if self.expanded {
            self.refresh_apps_from_cache();
        }
        self.rebuild_hits();
        self.place(); // 高度变了，重新垂直居中
        self.draw();
    }

    /// 从后台缓存取应用列表；缓存未就绪时保持空列表，tick 里轮询到就绪再刷新。
    fn refresh_apps_from_cache(&mut self) -> bool {
        match cached_apps() {
            AppsCache::Ready(apps) if apps != self.apps => {
                self.apps = apps;
                true
            }
            _ => false,
        }
    }

    pub fn app_path(&self, index: usize) -> Option<String> {
        self.apps.get(index).map(|a| a.path.clone())
    }

    pub fn tick(&mut self) {
        if !self.visible {
            return;
        }
        // 展开态且缓存刚就绪 → 补一次布局/重绘（无新消息也能刷新）。
        if self.expanded && self.refresh_apps_from_cache() {
            self.rebuild_hits();
            self.place();
            self.draw();
        }
        let mut pt = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let outside = pt.x < self.x || pt.x > self.x + self.width
            || pt.y < self.y || pt.y > self.y + self.height;
        let down = mouse_down();
        let just_pressed = down && !self.prev_down;
        self.prev_down = down;
        if outside && just_pressed {
            crate::diag::log("start", format!("outside press at ({},{}) -> hide", pt.x, pt.y));
            self.hide();
        }
    }

    pub fn handle(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<LRESULT> {
        if hwnd != self.hwnd || !self.visible {
            return None;
        }
        match msg {
            WM_MOUSEMOVE => {
                let (x, y) = point(lparam);
                let hit = self.hit(x, y);
                if hit != self.hover {
                    self.hover = hit;
                    self.draw();
                }
                let cursor = unsafe {
                    if hit.is_some() {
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
                let (x, y) = point(lparam);
                if let Some(hit) = self.hit(x, y) {
                    self.click = Some(match hit {
                        Hit::Pin(i) => StartClick::Pin(i),
                        Hit::App(i) => StartClick::App(i),
                        Hit::Power(a) => StartClick::Power(a),
                        Hit::ToggleAll => StartClick::ToggleAll,
                    });
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                if !self.expanded {
                    return Some(LRESULT(0));
                }
                let delta = (wparam.0 >> 16) as i16;
                let max = self.apps.len().saturating_sub(self.layout().app_rows());
                if delta > 0 {
                    self.scroll = self.scroll.saturating_sub(3);
                } else if delta < 0 {
                    self.scroll = (self.scroll + 3).min(max);
                }
                self.rebuild_hits();
                self.draw();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// 命中区就是版面本身：cells / expander / app rows / footer 一一对应，
    /// 版面坐标只从 MenuLayout 取，不在别处另算一套。
    pub fn rebuild_hits(&mut self) {
        let l = self.layout();
        self.height = (l.height * self.scale).round() as i32;
        self.hits.clear();
        for (box_, index) in &l.cells {
            self.hits.push((*box_, Hit::Pin(*index)));
        }
        self.hits.push((l.expander, Hit::ToggleAll));
        if l.list.is_some() {
            // 列表来自后台缓存；rebuild_hits 绝不在 UI 线程触发目录枚举。
            for i in 0..l.app_rows().min(self.apps.len().saturating_sub(self.scroll)) {
                if let Some(row) = l.app_row(i) {
                    self.hits.push((row, Hit::App(self.scroll + i)));
                }
            }
        }
        for (box_, action) in &l.footer {
            self.hits.push((*box_, Hit::Power(*action)));
        }
    }

    /// 画布跟着窗口尺寸走；展开/收起高度变了才重建一次。
    pub fn ensure_canvas(&mut self) {
        let need = (self.width, self.height.max(1));
        if self.canvas.size() == need {
            return;
        }
        match Canvas::new(self.hwnd, need.0, need.1) {
            Ok(canvas) => self.canvas = canvas,
            Err(e) => crate::diag::log("start", format!("canvas rebuild failed: {e}")),
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        let s = self.scale;
        let px = x / s;
        let py = y / s;
        self.hits.iter().find(|(box_, _)| box_.contains(px, py)).map(|(_, h)| *h)
    }
}

use super::*;

impl CapsuleWindow {
    pub fn new(
        hwnd: HWND,
        mut metrics: Metrics,
        monitor: &Monitor,
        modules: Vec<CapsuleModule>,
        style: settings::CapsuleStyle,
        zoom: f32,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        metrics.set_capsule_modules(&modules);
        let fonts = Fonts::new(metrics.scale)?;
        let font_scale = settings::load_capsule_font_scale();
        let expanded_scale = (metrics.scale * font_scale).clamp(0.75, 3.0);
        let expanded_fonts = Fonts::new(expanded_scale)?;
        // 画布按展开态最大宽高分配；收起时只 present 前面一小块，避免每次开合重建 DIB。
        let (cw, ch) = capsule_canvas_size(metrics, expanded_scale / metrics.scale);
        let canvas = Canvas::new(hwnd, cw, ch)?;
        Ok(Self {
            hwnd,
            dpi: monitor.dpi,
            zoom,
            metrics,
            fonts,
            expanded_fonts,
            font_scale,
            style,
            canvas,
            // 邮箱芯片只做未读数 + 唤起独立 exe，不作为可展开模块。
            active: modules
                .iter()
                .find(|m| **m != CapsuleModule::Mail)
                .copied()
                .unwrap_or(CapsuleModule::Weather),
            modules,
            expanded: false,
            focus_hwnd: None,
            hover_module: None,
            hover_index: None,
            tracking: false,
            collapsed_width: metrics.capsule_width as f32,
            current_width: metrics.capsule_width as f32,
            target_width: metrics.capsule_width as f32,
            current_height: metrics.capsule_height as f32,
            target_height: metrics.capsule_height as f32,
            from_width: metrics.capsule_width as f32,
            from_height: metrics.capsule_height as f32,
            anim: AnimState::new(std::time::Duration::from_secs_f32(ANIM_DURATION)),
            monitor_left: monitor.left,
            monitor_width: monitor.width(),
            center_x: monitor.left + monitor.width() / 2,
            monitor_top: monitor.top,
            monitor_height: monitor.height(),
        })
    }

    /// 窗口顶边：吸顶模式按缩放上溢，把玻璃描边的半透明顶边推到屏幕外消掉灰缝；
    /// 普通模式留 6 设计像素。
    pub fn capsule_top(&self) -> i32 {
        match self.style {
            settings::CapsuleStyle::Sticky => {
                self.monitor_top - capsule_sticky_overscan(self.metrics.scale)
            }
            settings::CapsuleStyle::Capsule => {
                self.monitor_top + self.metrics.px(DESIGN_CAPSULE_TOP_GAP)
            }
        }
    }

    pub fn place(&self) {
        let w = self.current_width.round() as i32;
        // center_x 在构造时算好，展开动画每帧不再重复读显示器矩形。
        let x = self.center_x - w / 2;
        place_overlay(self.hwnd, x, self.capsule_top(), w, self.current_height.round() as i32);
    }

    /// 设置页切换外形后立刻按新模式重新落位，下一帧 draw 用新外形。
    pub fn set_style(&mut self, style: settings::CapsuleStyle) {
        if self.style == style {
            return;
        }
        self.style = style;
        self.place();
    }

    /// 展开区绘制缩放：DPI × 字号倍率。字体、间距、命中布局统一用它。
    pub fn expanded_scale(&self) -> f32 {
        (self.metrics.scale * self.font_scale).clamp(0.75, 3.0)
    }

    /// 当前模块自己的展开尺寸；首行高度固定，详情区随字号倍率放大。
    pub fn expanded_size(&self) -> (i32, i32) {
        let (dw, dh) = self.metrics.module_expanded_size(self.active);
        let header = self.metrics.capsule_height as f32;
        let factor = self.expanded_scale() / self.metrics.scale;
        // 2 倍字号的天气详情比屏幕还高，窗口封顶到屏内，多出来的内容用滚轮看。
        let top = self.capsule_top();
        let max_h = (self.monitor_top + self.monitor_height - top - self.metrics.px(8.0)) as f32;
        let min_h = header + 120.0 * self.metrics.scale;
        let max_w = (self.monitor_width - 16).max(240) as f32;
        (
            ((dw as f32 * factor).round() as i32).min(max_w as i32),
            ((header + (dh as f32 - header) * factor).round() as i32)
                .min(max_h.max(min_h) as i32),
        )
    }

    /// 天气详情还能往下滚多少：完整内容高度减去当前屏幕内可见高度。
    pub fn weather_scroll_max(&self, warnings: &[astrabar::core::weather::Warning], warn_expanded: bool) -> f32 {
        let visible = self.expanded_size().1 as f32 - self.metrics.capsule_height as f32;
        let content = weather::expanded_height(self.expanded_scale()) as f32
            + weather::warning_band_extra(warnings, warn_expanded) * self.expanded_scale();
        (content - visible.max(0.0)).max(0.0)
    }

    /// 首行模块切换：展开态直接改变目标尺寸并启动动画；收起态只记住选择。
    pub fn select_module(&mut self, module: CapsuleModule) {
        if module == self.active {
            return;
        }
        self.active = module;
        if self.expanded {
            let (w, h) = self.expanded_size();
            self.target_width = w as f32;
            self.target_height = h as f32;
            self.begin_anim();
        }
    }

    /// 显示器 DPI 或设置页整体缩放变了：重建字体和画布，回到顶部居中并保持展开/收起状态。
    /// 首行和展开区都只读 metrics.scale，因此两者跟随同一个缩放倍率等比变化。
    pub fn apply_metrics(&mut self, shared: &Shared) -> Result<(), String> {
        let mut metrics = Metrics::new(self.dpi, self.zoom);
        metrics.set_capsule_modules(&self.modules);
        if (metrics.scale - self.metrics.scale).abs() < 0.001 {
            return Ok(());
        }
        let fonts = Fonts::new(metrics.scale)?;
        self.font_scale = shared.capsule_font_scale;
        let expanded_scale = (metrics.scale * self.font_scale).clamp(0.75, 3.0);
        let expanded_fonts = Fonts::new(expanded_scale)?;
        let (cw, ch) = capsule_canvas_size(metrics, expanded_scale / metrics.scale);
        let canvas = Canvas::new(self.hwnd, cw, ch)?;
        self.metrics = metrics;
        self.fonts = fonts;
        self.expanded_fonts = expanded_fonts;
        self.canvas = canvas;
        let collapsed = self.measure_collapsed_width(shared);
        self.collapsed_width = collapsed;
        let (w, h) = if self.expanded {
            let (w, h) = self.expanded_size();
            (w as f32, h as f32)
        } else {
            (collapsed, metrics.capsule_height as f32)
        };
        self.current_width = w;
        self.target_width = w;
        self.current_height = h;
        self.target_height = h;
        self.from_width = w;
        self.from_height = h;
        self.anim.restart();
        self.place();
        Ok(())
    }

    /// 显示器 DPI 变化（WM_DPICHANGED）。
    pub fn rescale(&mut self, dpi: u32, shared: &Shared) -> Result<(), String> {
        if dpi == self.dpi {
            return Ok(());
        }
        self.dpi = dpi;
        self.apply_metrics(shared)
    }

    /// 设置页修改胶囊整体缩放后的热加载入口。
    pub fn set_zoom(&mut self, zoom: f32, shared: &Shared) -> Result<(), String> {
        if (zoom - self.zoom).abs() < 0.001 {
            return Ok(());
        }
        self.zoom = zoom;
        self.apply_metrics(shared)
    }

    /// 设置页改了展开区字号后热替换字体与间距；首行字体不受影响。
    pub fn set_font_scale(&mut self, scale: f32) -> Result<(), String> {
        self.font_scale = scale;
        let expanded_scale = self.expanded_scale();
        self.expanded_fonts = Fonts::new(expanded_scale).map_err(|e| e.to_string())?;
        // 字号变了展开面板也要变大，画布不够就得重建一次。
        let (cw, ch) = capsule_canvas_size(self.metrics, expanded_scale / self.metrics.scale);
        if self.canvas.size() != (cw, ch) {
            self.canvas = Canvas::new(self.hwnd, cw, ch).map_err(|e| e.to_string())?;
        }
        if self.expanded {
            let (w, h) = self.expanded_size();
            self.current_width = w as f32;
            self.target_width = w as f32;
            self.from_width = w as f32;
            self.current_height = h as f32;
            self.target_height = h as f32;
            self.from_height = h as f32;
            self.place();
        }
        Ok(())
    }

    /// 模块开关热加载：重建展开画布并按新尺寸重新落位；正在展开时直接切到新尺寸。
    pub fn apply_modules(&mut self, modules: Vec<CapsuleModule>, shared: &Shared) -> Result<(), String> {
        if modules == self.modules {
            return Ok(());
        }
        if !modules.contains(&self.active) {
            self.active = modules
                .iter()
                .find(|m| **m != CapsuleModule::Mail)
                .copied()
                .unwrap_or(CapsuleModule::Weather);
        }
        self.modules = modules;
        // 用原始 DPI × 当前缩放重算，不能从已缩放的 metrics.scale 反推 DPI。
        let mut metrics = Metrics::new(self.dpi, self.zoom);
        metrics.set_capsule_modules(&self.modules);
        let expanded_scale = (metrics.scale * self.font_scale).clamp(0.75, 3.0);
        let (cw, ch) = capsule_canvas_size(metrics, expanded_scale / metrics.scale);
        let canvas = Canvas::new(self.hwnd, cw, ch).map_err(|e| e.to_string())?;
        self.metrics = metrics;
        self.canvas = canvas;
        let collapsed = self.measure_collapsed_width(shared);
        self.collapsed_width = collapsed;
        if !self.expanded {
            self.current_width = collapsed;
            self.target_width = collapsed;
            self.from_width = collapsed;
            self.place();
        }
        if self.expanded {
            let (w, h) = self.expanded_size();
            self.current_width = w as f32;
            self.current_height = h as f32;
            self.target_width = w as f32;
            self.target_height = h as f32;
            self.from_width = w as f32;
            self.from_height = h as f32;
            self.anim.restart();
            self.place();
        }
        Ok(())
    }
}

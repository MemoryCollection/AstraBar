# 变更说明

## 2026-12-17 · Dock 运行区与菜单修复

### 修复

- **Dock 运行中程序图标黑底**：程序图标改为走与托盘一致的 DrawIconEx 栅格化路径（`rasterize_icon`），按图标原生尺寸落地（16~256 限制），不再用会丢失 alpha 通道的 `GdipCreateBitmapFromHICON`。Firefox、MiScreenShare 等 32bpp 透明图标不再出现黑底/杂色方框。
- **右键菜单浅色模式背景全透明**：设计令牌 `popup_panel` 的浅色值少写了 alpha 字节（`0xF7F8FA` → `0xFFF7F8FA`），浅色模式下菜单底板完全透明。已修正。
- **左键窗口选择菜单文字错位、显示到窗口外**：自绘弹出菜单的宽高单位混用（物理像素与设计像素），125% DPI 下行高和内边距画到窗口之外；画布也固定 360×320 物理像素。现在画布按 `scale` 分配、高度按设计尺寸乘缩放、宽高都夹到画布与屏幕可用范围，标题超长省略截断。
- **运行中程序图标错位、程序与图标对不上**：
  - `IconBitmap::try_clone()` 改为深拷贝像素后重新建位图，不再用只共享原像素指针的 `GdipCloneImage`（原图释放后克隆图标会读到被复用的内存，显示成别的程序图标）。
  - 图标复用去掉按 PID 兜底，只按槽位归并键 / exe 路径认回旧格，避免 PID 回收后图标张冠李戴。
  - 槽位数变化时清空悬停态，防止旧下标残留让别的格子放大错位。
  - 多窗口标记不再偏移叠画第二张图标，改为图标居中不动、右上角叠窗数圆徽标（超过 9 显示 `9+`）。
- **清理过期引用**：上次快速设置重写（删除 `style.rs`）后遗留的 `tokens/tests/source_checks.rs` 与 `ui-common/examples/light_preview.rs` 引用，`cargo test -p astrabar-tokens` 恢复通过。

### 改进

- **同一应用多窗口合并到一个槽位**：运行区按应用归并（普通程序按 exe 全路径合并，微信多开仍按主实例分槽保留各自头像），避免多开窗口各占一格导致图标错位；状态点显示该应用是否有窗口在前台。
- **左键单击弹出窗口选择菜单**：单窗口应用保持原行为（前台则最小化，否则切到前台）；多窗口应用左键单击弹出菜单，按标题列出该应用的全部窗口，点哪条就切到哪个窗口。固定的未运行程序仍为点击启动。
- **右键菜单**：多窗口时关闭项文案为「关闭所有窗口」，关闭该应用全部窗口；「固定到 Dock」按 exe 去重，不会出现重复固定项。
- **新增工具与测试**：
  - 手工探针 `examples/icon_probe.rs`：对比 DrawIconEx 与 `GdipCreateBitmapFromHICON` 对图标 alpha 的处理，可随时用 `cargo run --release --example icon_probe -- <exe路径>` 复验。
  - 回归测试：`icon_clone_keeps_pixels_after_original_dropped`（克隆图标在释放原图后像素仍正确）、`gdi_colors_have_nonzero_alpha`（所有设计令牌明暗两套 alpha 字节非 0）。

### 涉及文件

- `src/bin/astrabar/apps.rs`：运行区按应用归并、多窗口标题列表、窗口激活
- `src/bin/astrabar/dock/paint.rs`：多窗口窗数徽标
- `src/bin/astrabar/dock/window.rs`：槽位数变化清悬停态
- `src/bin/astrabar/support/dock_actions.rs`：多窗口返回窗口选择请求
- `src/bin/astrabar/support/menu.rs`：窗口选择菜单与右键菜单调整
- `src/bin/astrabar/app/handle.rs`、`app/input.rs`、`app/state.rs`：窗口选择菜单状态与点击处理
- `src/bin/astrabar/popup_menu.rs`：弹出菜单尺寸/画布缩放修正
- `src/bin/astrabar/render/bitmap.rs`：图标栅格化路径与深拷贝克隆
- `src/core/tray/tray_icon.rs`：新增图标原生尺寸查询
- `src/apps/tokens/src/lib.rs`：`popup_panel` 浅色值补 alpha、alpha 防回归测试
- `src/bin/astrabar/support/tests.rs`：图标克隆回归测试
- `examples/icon_probe.rs`：图标 alpha 手工探针（新增）
- `src/apps/tokens/tests/source_checks.rs`、`src/apps/ui-common/examples/light_preview.rs`：清理过期引用

### 验证

- `cargo build --release --workspace --examples` 通过
- `cargo test --release --workspace` 全部通过（含新增 2 个回归测试）

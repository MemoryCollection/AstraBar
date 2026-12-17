use super::*;


pub fn point_from_lparam(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 as u32 & 0xffff) as i16 as i32;
    let y = ((lparam.0 as u32 >> 16) & 0xffff) as i16 as i32;
    (x, y)
}

pub fn track_leave(hwnd: HWND) {
    let mut event = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = unsafe { TrackMouseEvent(&mut event) };
}

/// 真实光标的屏幕坐标。v4 托盘协议里 wParam 是**屏幕坐标**，
/// 传 Dock 内的相对坐标会让程序把 tooltip / 菜单弹到屏幕左上角。
pub fn cursor_screen() -> (i32, i32) {
    let mut pt = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pt) };
    (pt.x, pt.y)
}

/// Dock 格点击：两端固定格交回主程序处理，程序格激活/启动，托盘格转发给对应程序。
pub enum DockClick {
    Handled,
    ToggleStart { anchor: (i32, i32), monitor: win32_overlay::Monitor },
    ShowDesktop,
    /// 快速设置面板：anchor_x = 该格屏幕中心的 x，bottom_y = 面板下沿应贴的 y（Dock 上沿留一点缝）。
    QuickPanel { anchor_x: i32, bottom_y: i32 },
    /// 多窗口应用格：左键单击弹出窗口选择菜单，index 是 shared.windows 下标。
    WindowPicker { index: usize },
}

pub fn dock_click(
    dock: &mut DockWindow,
    shared: &Shared,
    table: &Arc<IconTable>,
    kind: SlotKind,
    x: i32,
    y: i32,
    button: Button,
) -> DockClick {
    match kind {
        SlotKind::Start => {
            let anchor = dock.slot_screen_center(shared, SlotKind::Start).unwrap_or_else(cursor_screen);
            let monitor = win32_overlay::Monitor {
                left: dock.monitor_left,
                top: dock.monitor_top,
                right: dock.monitor_left + dock.monitor_width,
                bottom: dock.monitor_bottom,
                dpi: (dock.metrics.scale * 96.0).round() as u32,
            };
            return DockClick::ToggleStart { anchor, monitor };
        }
        SlotKind::QuickPanel => {
            // 面板贴在 Dock 上沿弹出，水平对准这一格的中心（和系统快速设置贴着托盘一致）。
            let anchor_x = dock
                .slot_screen_center(shared, SlotKind::QuickPanel)
                .unwrap_or_else(|| cursor_screen())
                .0;
            return DockClick::QuickPanel {
                anchor_x,
                bottom_y: dock.y - dock.metrics.px(10.0) as i32,
            };
        }
        SlotKind::ShowDesktop => return DockClick::ShowDesktop,
        SlotKind::Window(index) => {
            if let Some(app) = shared.windows.get(index) {
                if app.has_multiple_windows() {
                    // 同应用多个窗口并在一格：左键弹出窗口选择菜单。
                    return DockClick::WindowPicker { index };
                }
                apps::toggle(app);
            }
        }
        SlotKind::Tray(index) => {
            if let Some(app) = shared.tray.get(index) {
                // 点击前吊销守位（TTL）：应用弹出的真面板也是无边框 tool 窗，
                // 守位线程若把它当卡片挪走，小米电脑管家等应用会闪退。
                dock.flyout_watch = None;
                cancel_watch_pid(pid_from_hwnd(app.hwnd));
                let (mut sx, mut sy) = cursor_screen();
                if sx == 0 && sy == 0 {
                    (sx, sy) = (dock.x + x, dock.y + y);
                }
                let sent = send_click(table, app.hwnd, app.uid, button, sx, sy);
                if !sent {
                    eprintln!("tray click not forwarded: tip={:?}", app.tip);
                }
                // 双击：窗口类未注册 CS_DBLCLKS，系统只发两次普通单击，
                // 所以自己按「同一图标 + 500ms 内第二次」补一条 WM_LBUTTONDBLCLK。
                // 单击照常先发，与 Explorer 的「单击 + 双击」序列一致；只认双击
                // 的程序（如小米互联服务）此前完全无反应，这条补发才让它生效。
                if button == Button::Left {
                    let now = Instant::now();
                    let is_double = dock.last_click.is_some_and(|(h, u, t)| {
                        h == app.hwnd && u == app.uid && now.duration_since(t).as_millis() < 500
                    });
                    dock.last_click = if is_double { None } else { Some((app.hwnd, app.uid, now)) };
                    if is_double {
                        let dbl_sent = send_click(table, app.hwnd, app.uid, Button::LeftDouble, sx, sy);
                        astrabar::core::support::debug(&format!(
                            "tray double click tip={:?} hwnd={} uid={} dbl_sent={}",
                            app.tip, app.hwnd, app.uid, dbl_sent
                        ));
                    }
                }
            }
        }
    }
    DockClick::Handled
}

/// 把一格从 plan 位置 from 移到插入点 at（只交换同类型格）。
/// plan 下标 = 程序格序号 + 托盘格序号，必须换算成各自数组里的下标。
pub fn reorder_slot(shared: &mut Shared, kind: SlotKind, from: usize, at: usize) {
    if from == at {
        return;
    }
    match kind {
        SlotKind::Window(_) => reorder_vec(&mut shared.windows, from, at),
        SlotKind::Tray(_) => reorder_vec(&mut shared.tray, from, at),
        // 两端固定格不参与排序。
        SlotKind::Start | SlotKind::QuickPanel | SlotKind::ShowDesktop => {}
    }
}

pub fn reorder_vec<T>(vec: &mut Vec<T>, from: usize, at: usize) {
    if from >= vec.len() || at >= vec.len() {
        return;
    }
    if from < at {
        vec[from..=at].rotate_left(1);
    } else {
        vec[at..=from].rotate_right(1);
    }
}

/// 拖动结束后把当前托盘顺序写回 dock.json，并回投事件让 UI 立即刷新。
pub fn save_dock_order(
    shared: &Shared,
    cfg: &mut dock_config::DockConfig,
    tx: &mpsc::Sender<UiEvent>,
    tray_list: &dock_config::TrayList,
) {
    let mut order: Vec<String> = shared.tray.iter().map(|a| a.stable_key.clone()).collect();
    // 已隐藏的项仍要留在顺序里，取消隐藏时回到原位。
    let list = tray_list.lock().unwrap_or_else(|e| e.into_inner());
    let mut hidden_order: Vec<String> = list.iter().filter(|i| i.hidden).map(|i| i.key.clone()).collect();
    drop(list);
    for key in &order {
        if let Some(pos) = hidden_order.iter().position(|k| k == key) {
            hidden_order.remove(pos);
        }
    }
    order.extend(hidden_order);
    cfg.order = order;
    if let Err(e) = cfg.save() {
        eprintln!("save dock order failed: {e}");
        return;
    }
    let _ = tx.send(UiEvent::DockConfig);
}

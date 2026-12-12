//! 交互态补采（opt-in：`ASTRABAR_BENCH=1`）。
//!
//! 静止态 perf 采集覆盖不到托盘悬停/点击热路径 —— 走 core 的
//! `send_hover`/`send_click`（含 .lookup 跨进程权威值）。
//! 真机人工点击不可复现，这里用真实函数程序化驱动同样路径，
//! 产出可与静止态同口径聚合的 perf.jsonl 样本。
//!
//! 只在显式开启时运行，正常启动完全不进这里。跑完直接返回，走和正常退出相同的
//! dump_counters 路径（由 run() 自行调用），不创建 Dock/胶囊/托盘托管，不碰任务栏。

use super::*;
use astrabar::core::tray::tray_icon::IconEntry;

/// 基准目标窗口：用桌面窗口当消息宿主，hwnd 永远有效，SendNotifyMessageW 安全。
fn desktop_hwnd() -> usize {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow().0 as usize }
}

fn make_icon_table(icon_table: &Arc<IconTable>, hwnd: usize) {
    // 构造若干条真实 IconEntry（字段全 pub），sync 灌入表，让 send_click/hover 能命中。
    let entries: Vec<IconEntry> = (0..24u32)
        .map(|i| IconEntry {
            identity: TrayIdentity { hwnd, uid: 100 + i, guid: None },
            pid: 4, // System 进程，纯占位
            exe: String::new(),
            pixels: Arc::new(IconPixels::default()),
            tip: format!("bench-{i}"),
            callback_msg: 0x8001, // 合法回调消息，过 valid_callback_msg
            version: 4,           // v4 编码分支
            generation: 1,
            blink_off: false,
        })
        .collect();
    let _ = icon_table.sync(entries);
}

/// 跑交互态基准。返回 GDI+ token，由调用方在 shutdown 前 drain 池并关闭 GDI+。
pub fn run() -> Result<usize, Box<dyn std::error::Error>> {
    // 基准模式要求 perf 开启，否则 Scope 是 no-op、采不到样本。
    if !astrabar::core::support::perf::enabled() {
        eprintln!("bench: 需要 ASTRABAR_PERF=1 才有样本");
    }
    let token = gdiplus_startup()?;

    // 托盘交互：真实 send_hover / send_click（内部已插桩 .lookup）
    let hwnd = desktop_hwnd();
    let icon_table = Arc::new(IconTable::new());
    make_icon_table(&icon_table, hwnd);
    for i in 0..120u32 {
        let uid = 100 + (i % 24);
        let _ = send_hover(&icon_table, hwnd, uid, i % 2 == 0, 100, 200);
        let _ = send_click(&icon_table, hwnd, uid, Button::Left, 100, 200);
    }

    // 高频聚合（measure_text_bounds 等）落盘，与静止态同口径。
    astrabar::core::support::perf::dump_counters();
    Ok(token)
}

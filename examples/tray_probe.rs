//! 托盘 / 微信头像手工排查工具（不参与测试，`cargo test` 不会碰到它）。
//!
//! 三项探针：
//! - `tray`：当前托盘表每一项的 pid、归属主实例、hwnd、uid、exe、tooltip
//! - `wechat`：微信主进程与子进程的归属关系（验证 `canonical_pid` 归到主实例）
//! - `avatars`：用真实快照头像验证 GDI+ 解码（解不出就退回 exe 图标，Dock 上是白底蓝窗）
//!
//! ```text
//! cargo run --example tray_probe              # 三项全跑
//! cargo run --example tray_probe -- tray      # 只跑托盘表
//! cargo run --example tray_probe -- wechat    # 只跑微信进程归属
//! cargo run --example tray_probe -- avatars   # 只验证头像解码
//! ```

use std::path::PathBuf;

use astrabar::core::tray::{appicon, tray_enum, tray_registry};
use astrabar::core::wechat::{avatar, launch};

fn main() {
    match std::env::args().nth(1).as_deref() {
        None | Some("all") => {
            dump_tray_entries();
            println!();
            dump_wechat_pids();
            println!();
            decode_real_avatars();
        }
        Some("tray") => dump_tray_entries(),
        Some("wechat") => dump_wechat_pids(),
        Some("avatars") => decode_real_avatars(),
        Some(other) => {
            eprintln!("未知子命令：{other}");
            eprintln!("用法：cargo run --example tray_probe -- [tray|wechat|avatars|all]");
            std::process::exit(2);
        }
    }
}

fn dump_tray_entries() {
    let apps = tray_enum::enumerate(32);
    println!("tray_enum 托盘项 {} 个", apps.len());
    for app in &apps {
        let canon = launch::canonical_pid(app.pid);
        println!(
            "pid={:<6} canon={:<6} wechat={:<5} hwnd={:#x} uid={:<4} exe={} tip={:?}",
            app.pid,
            canon,
            launch::is_wechat_pid(app.pid),
            app.identity.hwnd,
            app.identity.uid,
            if app.exe.is_empty() { "<空>" } else { app.exe.as_str() },
            app.tip,
        );
    }

    println!("---- Explorer 工具栏（tray_registry::read_all）----");
    for a in tray_registry::read_all() {
        let pid = appicon::pid_from_hwnd(a.hwnd);
        let canon = launch::canonical_pid(pid);
        let owner = launch::process_exe(pid).unwrap_or_else(|| "<取不到>".into());
        println!(
            "hwnd={:#x} uid={:<4} pid={:<6} canon={:<6} wechat={:<5} reg_exe={} owner={} tip={:?}",
            a.hwnd, a.uid, pid, canon,
            launch::is_wechat_pid(pid),
            if a.exe.is_empty() { "<空>" } else { a.exe.as_str() },
            owner,
            a.tip,
        );
    }
    println!("微信主实例：{:?}", launch::live_wechat_pids());
}

/// 微信主实例 + 子进程的归属关系：验证 canonical_pid 把子进程归到主实例。
fn dump_wechat_pids() {
    println!("主实例：{:?}", launch::live_wechat_pids());
    let out = std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq Weixin.exe", "/FO", "CSV", "/NH"])
        .output()
        .expect("tasklist");
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 2 {
            continue;
        }
        let pid: u32 = cols[1].trim_matches('"').parse().unwrap_or(0);
        if pid == 0 {
            continue;
        }
        let canon = launch::canonical_pid(pid);
        println!(
            "pid={pid:<6} canon={canon:<6} wechat={:<5} {}",
            launch::is_wechat_pid(pid),
            if canon == pid { "主实例" } else { "子进程" }
        );
    }
}

/// 真实快照头像能不能解出 RGBA：解不出就会退回 exe 图标，Dock 上看到的是白底蓝窗。
fn decode_real_avatars() {
    let root = PathBuf::from(
        std::env::var("ASTRABAR_WECHAT_FILES")
            .unwrap_or_else(|_| "target/release/data/wechat_accounts".to_string()),
    );
    let Ok(entries) = std::fs::read_dir(&root) else {
        println!("读不到 {}，用 ASTRABAR_WECHAT_FILES 指定快照目录", root.display());
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let dir = entry.path();
        let avatar_path = dir.join("avatar.jpg");
        if !avatar_path.is_file() {
            continue;
        }
        match avatar::load_pixels(&avatar_path, 128) {
            Some(p) => println!(
                "{} -> {}x{} 字节 {} 首像素 {:?}",
                dir.file_name().unwrap_or_default().to_string_lossy(),
                p.width,
                p.height,
                p.rgba.len(),
                &p.rgba[..4.min(p.rgba.len())],
            ),
            None => println!("{} -> 解码失败", dir.display()),
        }
    }
}

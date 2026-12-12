//! Dock 上的微信图标：PID 对应到快照头像，用头像替掉微信自己的图标。
//!
//! 微信多开时每个实例是独立进程，槽位按 PID 区分。只有同时满足
//! 「pid 还活着且 exe 就是 Weixin/WeChat」与「快照里记录了这个 pid（或唯一实例
//! 对得上当前账号）」才用头像，避免 PID 复用后把别人的头像挂到微信上。
//!
//! 头像解码有缓存，签名取「路径 + 修改时间」：重新备份或切换账号后头像变了，
//! 签名随之变化，图标自然会重建。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use astrabar::core::tray::IconPixels;
use astrabar::core::wechat::{avatar, launch, list_profiles, WeChatSettings};

use crate::settings;

/// 头像解码尺寸：Dock 图标最大约 40~50px，128 足够高 DPI 且内存很小。
const AVATAR_SIDE: u32 = 128;

struct CachedIcon {
    sig: String,
    pixels: Arc<IconPixels>,
}

static CACHE: Mutex<Vec<CachedIcon>> = Mutex::new(Vec::new());

/// 签名缓存：(pid|exe, 签名, 解析时刻)。头像换新最多晚 1 秒反映到 Dock。
static SIG_CACHE: Mutex<Vec<(String, String, Instant)>> = Mutex::new(Vec::new());
const SIG_TTL: Duration = Duration::from_secs(1);

/// 按 exe 名快速排除非微信程序：避免每个 Dock 格都去做一次 OpenProcess 查询。
pub fn is_wechat_exe(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name == "weixin.exe" || name == "wechat.exe"
}

/// 当前 pid 该用的头像签名；空串表示不适用（不是微信 / 没有对应快照）。
///
/// Dock 每 200ms 问一次，但头像文件不会 200ms 变一回：解析结果缓存 1 秒，
/// 免得每次都去做进程快照 + 读快照目录。
pub fn signature(pid: u32, exe: &str) -> String {
    let key = format!("{pid}|{exe}");
    if let Ok(list) = SIG_CACHE.lock() {
        if let Some((_, sig, at)) = list.iter().find(|(k, _, _)| *k == key) {
            if at.elapsed() < SIG_TTL {
                return sig.clone();
            }
        }
    }
    let sig = avatar_file_for(pid, exe).map(|(_, sig)| sig).unwrap_or_default();
    if let Ok(mut list) = SIG_CACHE.lock() {
        list.retain(|(k, _, _)| *k != key);
        list.push((key, sig.clone(), Instant::now()));
        while list.len() > 16 {
            list.remove(0);
        }
    }
    sig
}

/// 微信 4.x 会用同一个 exe 派生渲染/工具进程：托盘图标与窗口可能挂在子进程上。
/// 归到这个实例的主进程，Dock 才能按 PID 去重、按 PID 认账号。
pub fn canonical_pid(pid: u32) -> u32 {
    if pid == 0 {
        0
    } else {
        launch::canonical_pid(pid)
    }
}

/// 排查用一行：pid 归到哪个主实例、解出的是哪个头像。
pub fn debug_line(pid: u32, exe: &str) -> String {
    let canon = launch::canonical_pid(pid);
    let avatar = avatar_file_for(pid, exe)
        .map(|(path, _)| path.display().to_string())
        .unwrap_or_else(|| "<无>".into());
    format!("pid={pid} canon={canon} wechat={} exe={exe:?} avatar={avatar}", launch::is_wechat_pid(canon))
}

/// 头像位图 + 签名；解不出来返回 None，调用方退回 exe 图标。
pub fn icon(pid: u32, exe: &str) -> Option<(Arc<IconPixels>, String)> {
    let (path, sig) = avatar_file_for(pid, exe)?;
    if let Ok(list) = CACHE.lock() {
        if let Some(hit) = list.iter().find(|c| c.sig == sig) {
            return Some((hit.pixels.clone(), sig));
        }
    }

    let decoded = avatar::load_pixels(&path, AVATAR_SIDE)?;
    let pixels = Arc::new(IconPixels {
        width: decoded.width,
        height: decoded.height,
        rgba: decoded.rgba,
    });
    if let Ok(mut list) = CACHE.lock() {
        list.retain(|c| c.sig != sig);
        list.push(CachedIcon { sig: sig.clone(), pixels: pixels.clone() });
        // 最多留 6 份：双开 + 换过几次头像也够用。
        while list.len() > 6 {
            list.remove(0);
        }
    }
    Some((pixels, sig))
}

/// pid 与 exe 一起看：托盘的 pid 可能是微信派生的子进程，也可能干脆取不到。
fn avatar_file_for(pid: u32, exe: &str) -> Option<(PathBuf, String)> {
    let settings = settings::load_wechat_settings();
    if settings.profiles_dir.as_os_str().is_empty() {
        return None;
    }
    // 微信 4.x 会派生一堆同 exe 的子进程，托盘图标的 hwnd 可能挂在子进程上：
    // 先归到这个实例的主进程，profile 里记的 last_pid 才是主进程 PID。
    let pid = launch::canonical_pid(pid);
    let from_exe = !exe.is_empty() && is_wechat_exe(Path::new(exe));
    if !from_exe && (pid == 0 || !launch::is_wechat_pid(pid)) {
        return None;
    }
    let profiles = list_profiles(&settings.profiles_dir);
    if profiles.is_empty() {
        return None;
    }

    // 1) 这份快照就是本程序用这个 pid 拉起来的（多开/切换都精确）。
    if pid != 0 {
        if let Some(profile) = profiles.iter().find(|p| p.last_pid == pid) {
            if let Some(path) = profile.avatar_path().filter(|p| p.is_file()) {
                return Some((path.clone(), signature_of(&path)));
            }
        }
    }

    // 2) 认不到 pid（托盘项 pid=0）或认不到快照时，只有在场的微信实例唯一
    //    才对得上号：此时 head_imgs\0 里的账号就是它的账号。
    let live = launch::live_wechat_pids();
    if live.len() != 1 {
        return None;
    }
    let only = live[0];
    if pid != 0 && pid != only {
        return None;
    }
    let account = current_account_id(&settings);
    let profile = profiles.iter().find(|p| Some(&p.id) == account.as_ref())?;
    let path = profile.avatar_path().filter(|p| p.is_file())?;
    Some((path.clone(), signature_of(&path)))
}

fn current_account_id(settings: &WeChatSettings) -> Option<String> {
    let entries = std::fs::read_dir(settings.head_dir()).ok()?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter(|p| {
            p.file_name()
                .map(|n| !n.to_string_lossy().starts_with('.'))
                .unwrap_or(false)
        })
        .collect();
    files.sort_by(|a, b| {
        a.file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .cmp(&b.file_name().map(|n| n.to_string_lossy().to_lowercase()))
    });
    let first = files.into_iter().next()?;
    Some(first.file_name()?.to_string_lossy().to_string())
}

/// 签名：路径 + 修改时间（纳秒），头像被替换就一定会变。
fn signature_of(path: &Path) -> String {
    let stamp = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}|{stamp}", path.display())
}

#[cfg(test)]
mod probe {
    //! 手工排查：打印真实托盘表里的 pid / 归属主实例 / 解析到的头像签名。
    //! `cargo test --bin astrabar -- --ignored probe_tray_wechat --nocapture`
    #[test]
    #[ignore]
    fn probe_tray_wechat() {
        let _token = crate::gdiplus_startup().ok();
        for entry in crate::support::enum_tray_entries() {
            println!(
                "pid={:<6} hwnd={:#x} uid={:<4} exe={} tip={:?}\n    {}",
                entry.pid,
                entry.identity.hwnd,
                entry.identity.uid,
                if entry.exe.is_empty() { "<空>" } else { entry.exe.as_str() },
                entry.tip,
                super::debug_line(entry.pid, &entry.exe),
            );
        }
        println!("微信主实例：{:?}", astrabar::core::wechat::launch::live_wechat_pids());
        let settings = crate::settings::load_wechat_settings();
        println!(
            "data_dir={:?} profiles_dir={:?} 快照={}",
            settings.data_dir,
            settings.profiles_dir,
            astrabar::core::wechat::list_profiles(&settings.profiles_dir).len()
        );
    }

    /// 真实微信进程（含同 exe 子进程）能不能都归到一个头像上。
    /// `cargo test --bin astrabar -- --ignored probe_wechat_avatar --nocapture`
    #[test]
    #[ignore]
    fn probe_wechat_avatar() {
        let _token = crate::gdiplus_startup().ok();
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
            let exe = astrabar::core::wechat::launch::process_exe(pid).unwrap_or_default();
            let icon = super::icon(pid, &exe);
            println!(
                "pid={pid:<6} {} => icon={}",
                super::debug_line(pid, &exe),
                match icon {
                    Some((pixels, _)) => format!("{}x{} rgba={}", pixels.width, pixels.height, pixels.rgba.len()),
                    None => "<退回 exe 图标>".into(),
                }
            );
        }
    }
}

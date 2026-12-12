//! 备份 / 切换 / 删除 / 清理。
//!
//! 切换不结束任何微信进程（多开是正常用法）：目标文件先删，删不掉才改名为
//! `*.orbit-old-<时间戳>`。运行中实例的句柄跟着旧文件走，新启动的实例读原路径上的
//! 快照文件。头像同理：`head_imgs\0` 里原来的文件名是旧账号 ID，必须清掉再按快照
//! 账号 ID 写回，否则微信会认错当前账号。

use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, WAIT_EVENT};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

use super::journal::{old_marker, RestoreJournal};
use super::launch;
use super::profile::{is_safe_id, list_profiles, write_profile, WeChatProfile};
use super::settings::{inspect, WeChatSettings};
use super::{AVATAR_FILE, CREDENTIAL_FILES};

const LOCKED_MARKER: &str = ".locked-";
const RESTORE_MUTEX: &str = r"Local\AstraBar_WeChatRestore";

/// 一次操作的结果；`details` 是给用户看的步骤明细。
#[derive(Clone, Debug)]
pub struct WeChatResult {
    pub ok: bool,
    pub message: String,
    pub details: Vec<String>,
}

impl WeChatResult {
    pub fn ok(message: impl Into<String>, details: Vec<String>) -> Self {
        Self { ok: true, message: message.into(), details }
    }

    pub fn fail(message: impl Into<String>, details: Vec<String>) -> Self {
        Self { ok: false, message: message.into(), details }
    }

    pub fn text(&self) -> String {
        if self.details.is_empty() {
            self.message.clone()
        } else {
            format!("{}\n{}", self.message, self.details.join("\n"))
        }
    }
}

// ================================================================ 备份

/// 备份当前登录态。同一个账号重复备份会更新同一份快照。
pub fn backup(nickname: &str, settings: &WeChatSettings) -> WeChatResult {
    let nickname = nickname.trim();
    if nickname.is_empty() {
        return WeChatResult::fail("请先填一个昵称。", vec![]);
    }
    if nickname.chars().count() > 40 {
        return WeChatResult::fail("昵称太长（最多 40 个字符）。", vec![]);
    }

    let status = inspect(settings);
    if status.missing.iter().any(|n| n == "global_config") {
        return WeChatResult::fail(
            "找不到 global_config，当前目录没有可备份的登录态。",
            vec![status.message],
        );
    }

    let Some((id, avatar)) = current_account(settings) else {
        return WeChatResult::fail(
            "检测不到当前登录账号（head_imgs\\0 为空，微信可能还没登录）。",
            vec![],
        );
    };
    if !is_safe_id(&id) {
        return WeChatResult::fail(format!("账号 ID「{id}」不能作为快照目录名。"), vec![]);
    }

    let root = &settings.profiles_dir;
    let staging = root.join(format!(".staging-{}", stamp_guid()));
    let final_dir = root.join(&id);
    let mut details = Vec::new();

    let result = (|details: &mut Vec<String>| -> Result<WeChatResult, String> {
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;

        let mut copied = 0;
        for name in CREDENTIAL_FILES {
            let source = settings.config_dir().join(name);
            if !source.is_file() {
                continue; // 旧版客户端可能没有后两个文件
            }
            std::fs::copy(&source, staging.join(name)).map_err(|e| e.to_string())?;
            copied += 1;
        }
        if !staging.join("global_config").is_file() {
            return Err("global_config 复制失败，凭证不完整。".into());
        }
        details.push(format!("已保存 {copied} 个凭据文件。"));

        let mut profile = WeChatProfile {
            id: id.clone(),
            nickname: nickname.to_string(),
            backup_time: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            avatar_file: None,
            last_pid: 0,
            dir: staging.clone(),
            file_count: 0,
        };

        match std::fs::copy(&avatar, staging.join(AVATAR_FILE)) {
            Ok(_) => {
                profile.avatar_file = Some(AVATAR_FILE.to_string());
                details.push(format!("已保存头像（账号 {id}）。"));
            }
            Err(e) => details.push(format!("头像保存失败（不影响凭据）：{e}")),
        }
        profile.file_count = copied + usize::from(profile.avatar_file.is_some());
        write_profile(&profile)?;

        // 同账号重复备份：旧的那份先挪走再就位，失败就搬回来。
        let mut previous = None;
        if final_dir.exists() {
            let old = root.join(format!(".staging-old-{}", stamp_guid()));
            std::fs::rename(&final_dir, &old).map_err(|e| e.to_string())?;
            previous = Some(old);
        }
        if let Err(e) = std::fs::rename(&staging, &final_dir) {
            if let Some(old) = &previous {
                if !final_dir.exists() {
                    let _ = std::fs::rename(old, &final_dir);
                }
            }
            return Err(e.to_string());
        }
        if let Some(old) = previous {
            let _ = std::fs::remove_dir_all(old);
        }

        details.push(format!("快照位置：{}", final_dir.display()));
        Ok(WeChatResult::ok(
            format!("已备份「{nickname}」（账号 {id}，{copied} 个凭据）。"),
            std::mem::take(details),
        ))
    })(&mut details);

    match result {
        Ok(done) => done,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            WeChatResult::fail(format!("备份失败：{e}"), details.clone())
        }
    }
}

/// 当前登录账号：`head_imgs\0` 下的文件（文件名 = 账号数字 ID）。
fn current_account(settings: &WeChatSettings) -> Option<(String, PathBuf)> {
    let head = settings.head_dir();
    let entries = std::fs::read_dir(head).ok()?;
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
    let id = first.file_name()?.to_string_lossy().to_string();
    Some((id, first))
}

// ================================================================ 切换

/// 把选中的快照写回微信 config 与 head_imgs，并（可选）再开一个微信。
pub fn restore(id: &str, settings: &WeChatSettings, launch_wechat: bool) -> WeChatResult {
    if !is_safe_id(id) {
        return WeChatResult::fail("快照标识不合法。", vec![]);
    }

    // 设置页与桌面快捷方式可能同时触发，凭据目录是全局的，必须串行。
    let gate = RestoreGate::acquire();
    let Some(gate) = gate else {
        return WeChatResult::fail("已有微信登录替换正在进行，请等它完成再试。", vec![]);
    };

    let result = restore_core(id, settings, launch_wechat);
    drop(gate);
    result
}

struct RestoreGate(windows::Win32::Foundation::HANDLE);

impl RestoreGate {
    fn acquire() -> Option<Self> {
        let wide: Vec<u16> = RESTORE_MUTEX.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }.ok()?;
        // 上一次进程崩了会拿到 abandoned 锁，这里等同于抢到。
        if unsafe { WaitForSingleObject(handle, 0) } != WAIT_EVENT(0) {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        }
        Some(Self(handle))
    }
}

impl Drop for RestoreGate {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

fn restore_core(id: &str, settings: &WeChatSettings, launch_wechat: bool) -> WeChatResult {
    let Some(mut profile) = list_profiles(&settings.profiles_dir)
        .into_iter()
        .find(|p| p.id == id)
    else {
        return WeChatResult::fail("找不到这份快照，可能已被删除。", vec![]);
    };

    if !profile.dir.join("global_config").is_file() {
        return WeChatResult::fail("这份快照缺少 global_config，凭证不完整。", vec![]);
    }
    let config_dir = settings.config_dir();
    if !settings.has_data_dir() || !config_dir.is_dir() {
        return WeChatResult::fail("找不到微信的 config 目录，请先在设置页检查路径。", vec![]);
    }

    let mut details = Vec::new();
    // 「下次启动清理」：历史遗留的改名文件现在可能已经没有句柄了。
    let cleaned = cleanup_old_files(&config_dir, false) + cleanup_old_files(&settings.head_dir(), true);
    if cleaned > 0 {
        details.push(format!("清理了 {cleaned} 个旧的改名文件。"));
    }

    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    let mut journal = RestoreJournal::new(&stamp);
    for name in CREDENTIAL_FILES {
        let source = profile.dir.join(name);
        if !source.is_file() {
            continue; // 旧版快照可能没有后两个文件
        }
        journal.replace(&source, &config_dir.join(name), name);
    }

    // 头像文件名就是账号 ID，切换账号时名字必然不同：先清旧头像再写回，
    // 否则 head_imgs\0 里两个头像并存，微信会认错当前账号。
    let avatar_source = profile.dir.join(AVATAR_FILE);
    let head_dir = settings.head_dir();
    if avatar_source.is_file() {
        if settings.data_dir.trim().is_empty() {
            journal.errors.push("找不到微信数据目录，头像没写回。".into());
        } else if let Err(e) = std::fs::create_dir_all(&head_dir) {
            journal.errors.push(format!("头像目录不可用：{e}"));
        } else {
            let target = head_dir.join(&profile.id);
            let mut removed = 0;
            if let Ok(entries) = std::fs::read_dir(&head_dir) {
                for entry in entries.filter_map(Result::ok) {
                    let file = entry.path();
                    if !file.is_file() {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') || paths_equal(&file, &target) {
                        continue;
                    }
                    journal.remove(&file, &format!("旧头像 {name}"));
                    removed += 1;
                }
            }
            journal.replace(&avatar_source, &target, "头像");
            details.push(if removed > 0 {
                format!("头像已替换（清掉 {removed} 个旧头像）。")
            } else {
                "头像已替换。".into()
            });
        }
    } else {
        details.push("快照里没有头像，保留微信当前头像。".into());
    }

    if !journal.is_empty_result() {
        // 整体回滚：宁可不切，也不要半新半旧（凭据和头像一起退回去）。
        journal.rollback();
        return WeChatResult::fail(
            "替换失败，已回滚到原来的登录态。",
            {
                details.extend(journal.errors.clone());
                details
            },
        );
    }
    details.push("凭据文件已替换。".into());

    let cleaned_now = journal.cleanup_moved();
    if cleaned_now > 0 {
        details.push(format!("已删掉 {cleaned_now} 个被占用过的旧文件。"));
    }
    let left = count_old_files(&config_dir, false) + count_old_files(&head_dir, true);
    if left > 0 {
        details.push(format!("还有 {left} 个旧文件仍被占用，下次登录时会自动清理。"));
    }

    if launch_wechat {
        let exe = settings.exe_path();
        if exe.as_os_str().is_empty() || !exe.is_file() {
            return WeChatResult::fail("凭据已替换，但找不到微信主程序，无法启动。", details);
        }
        match launch::launch_wechat(&exe) {
            Ok(pid) => {
                profile.last_pid = pid;
                if let Err(e) = write_profile(&profile) {
                    details.push(format!("已启动微信（pid={pid}），但登录态记录写盘失败：{e}"));
                } else {
                    details.push(format!("已启动微信（pid={pid}）。"));
                }
                details.push(if launch::bring_to_front(pid, 5000) {
                    "已把微信窗口切到最前面。".into()
                } else {
                    "微信已启动，但窗口没能抢到前台（可点任务栏图标切过去）。".into()
                });
            }
            Err(e) => {
                return WeChatResult::fail(format!("凭据已替换，但微信启动失败：{e}"), details);
            }
        }
    }

    let message = if launch_wechat {
        format!("已切换到「{}」并启动微信。", profile.nickname)
    } else {
        format!("已切换到「{}」。", profile.nickname)
    };
    WeChatResult::ok(message, details)
}

// ================================================================ 删除 / 清理

pub fn delete(id: &str, settings: &WeChatSettings) -> WeChatResult {
    if !is_safe_id(id) {
        return WeChatResult::fail("快照标识不合法。", vec![]);
    }
    let Some(profile) = list_profiles(&settings.profiles_dir)
        .into_iter()
        .find(|p| p.id == id)
    else {
        return WeChatResult::fail("找不到这份快照。", vec![]);
    };

    match std::fs::remove_dir_all(&profile.dir) {
        Ok(()) => WeChatResult::ok(format!("已删除快照「{}」。", profile.nickname), vec![]),
        Err(e) => WeChatResult::fail(format!("删除失败：{e}"), vec![]),
    }
}

/// 手动清理：删掉所有已经没有句柄的改名文件 + 中断留下的临时目录。
pub fn cleanup(settings: &WeChatSettings) -> WeChatResult {
    if !settings.has_data_dir() {
        return WeChatResult::fail("还没配置微信数据目录。", vec![]);
    }

    let files = cleanup_old_files(&settings.config_dir(), false);
    let avatars = cleanup_old_files(&settings.head_dir(), true);
    let mut staging = 0;
    if let Ok(entries) = std::fs::read_dir(&settings.profiles_dir) {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().to_string();
            let stale = std::fs::metadata(entry.path())
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|age| age > std::time::Duration::from_secs(600))
                .unwrap_or(true);
            if (name.starts_with(".staging-") || name.starts_with(".staging-old-"))
                && stale
                && std::fs::remove_dir_all(entry.path()).is_ok()
            {
                staging += 1;
            }
        }
    }

    WeChatResult::ok(
        format!("清理完成：删除 {files} 个凭据残留、{avatars} 个头像残留、{staging} 个临时目录。"),
        vec!["仍被微信占用的文件会保留，下次登录时再试。".into()],
    )
}

// ================================================================ 工具

fn cleanup_old_files(directory: &Path, avatar_directory: bool) -> usize {
    if directory.as_os_str().is_empty() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .filter(|e| {
            if avatar_directory {
                is_old_avatar_file(&e.path())
            } else {
                is_old_credential_file(&e.path())
            }
        })
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

fn count_old_files(directory: &Path, avatar_directory: bool) -> usize {
    if directory.as_os_str().is_empty() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(directory) else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|e| e.path().is_file())
        .filter(|e| {
            if avatar_directory {
                is_old_avatar_file(&e.path())
            } else {
                is_old_credential_file(&e.path())
            }
        })
        .count()
}

fn is_old_credential_file(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let marker = name
        .find(old_marker())
        .or_else(|| name.find(LOCKED_MARKER));
    let Some(index) = marker else { return false };
    let base = &name[..index];
    CREDENTIAL_FILES.iter().any(|n| n.eq_ignore_ascii_case(base))
}

fn is_old_avatar_file(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    name.contains(old_marker()) || name.contains(LOCKED_MARKER)
}

fn paths_equal(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn stamp_guid() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}{:x}", std::process::id())
}

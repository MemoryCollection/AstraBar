//! 桌面快捷方式：指向主程序 `--wechat-launch <账号ID>`，图标用该快照的头像。
//!
//! 直接写 `IShellLinkW` / `IPersistFile`，不经 WScript.Shell 反射（COM 错误会被包成
//! 一句无意义的英文）。COM 在独立线程里初始化，不打扰调用方线程的套间。

use std::path::{Path, PathBuf};

use windows::core::{Interface, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SHGetKnownFolderPath, FOLDERID_Desktop, KF_FLAG_DEFAULT};

use super::avatar;
use super::profile::list_profiles;
use super::settings::WeChatSettings;
use super::AVATAR_FILE;

const ICON_FILE: &str = "icon.ico";

/// 桌面快捷方式文件名 / 快捷方式里记录的账号。
pub fn create_desktop_shortcut(id: &str, settings: &WeChatSettings) -> Result<PathBuf, String> {
    let profile = list_profiles(&settings.profiles_dir)
        .into_iter()
        .find(|p| p.id == id)
        .ok_or("找不到这份快照，可能已被删除。")?;
    if !profile.dir.join("global_config").is_file() {
        return Err("这份快照的凭证不完整，不能创建快捷方式。".into());
    }

    let target = main_program();
    let desktop = desktop_dir()?;
    let file_name = format!("微信-{}.lnk", sanitize(&profile.nickname));
    let link_path = desktop.join(&file_name);

    // 快捷方式图标必须来自 .ico：每次创建按当前头像重生成，重新备份后图标跟着更新。
    let custom_icon = profile.dir.join(ICON_FILE);
    let avatar_path = profile.dir.join(AVATAR_FILE);
    let icon = if avatar_path.is_file() && avatar::write_ico(&avatar_path, &custom_icon).is_ok() {
        custom_icon.clone()
    } else if custom_icon.is_file() {
        custom_icon.clone()
    } else if settings.exe_path().is_file() {
        settings.exe_path()
    } else {
        main_program()
    };

    let args = format!("--wechat-launch \"{}\"", profile.id);
    let description = format!("星坞：切换到微信账号「{}」", profile.nickname);
    let working_dir = target.parent().map(|p| p.to_path_buf()).unwrap_or_default();

    write_link(&link_path, &target, &args, &working_dir, &description, &icon)?;
    if !link_path.is_file() {
        return Err("快捷方式文件没有生成。".into());
    }
    Ok(link_path)
}

/// 主程序：设置子进程的兄弟目录里的 astrabar.exe；找不到就退回自己。
fn main_program() -> PathBuf {
    let mut candidate = crate::core::support::exe_dir();
    candidate.push("astrabar.exe");
    if candidate.is_file() {
        return candidate;
    }
    std::env::current_exe().unwrap_or(candidate)
}

fn desktop_dir() -> Result<PathBuf, String> {
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
            .map_err(|e| format!("找不到桌面目录：{e}"))?;
        let text = raw.to_string().map_err(|e| e.to_string());
        CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
        text.map(PathBuf::from)
    }
}

fn write_link(
    path: &Path,
    target: &Path,
    args: &str,
    working_dir: &Path,
    description: &str,
    icon: &Path,
) -> Result<(), String> {
    let path = path.to_path_buf();
    let target = target.to_path_buf();
    let args = args.to_string();
    let working_dir = working_dir.to_path_buf();
    let description = description.to_string();
    let icon = icon.to_path_buf();

    // COM 在独立线程里初始化：settings-ui 的 UI 线程套间由 WebView2 决定，不该被我们改。
    let handle = std::thread::spawn(move || -> Result<(), String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let result = create_inner(&path, &target, &args, &working_dir, &description, &icon);
            CoUninitialize();
            result
        }
    });
    handle.join().unwrap_or_else(|_| Err("创建快捷方式的线程异常退出".into()))
}

unsafe fn create_inner(
    path: &Path,
    target: &Path,
    args: &str,
    working_dir: &Path,
    description: &str,
    icon: &Path,
) -> Result<(), String> {
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| format!("创建 ShellLink 失败：{e}"))?;

    let wide = |value: &Path| -> Vec<u16> {
        value
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    };
    let target_w = wide(target);
    let work_w = wide(working_dir);
    let icon_w = wide(icon);
    let args_w: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();
    let desc_w: Vec<u16> = description.encode_utf16().chain(std::iter::once(0)).collect();

    unsafe {
        link.SetPath(PCWSTR(target_w.as_ptr())).map_err(|e| e.to_string())?;
        link.SetArguments(PCWSTR(args_w.as_ptr())).map_err(|e| e.to_string())?;
        link.SetWorkingDirectory(PCWSTR(work_w.as_ptr())).map_err(|e| e.to_string())?;
        link.SetDescription(PCWSTR(desc_w.as_ptr())).map_err(|e| e.to_string())?;
        if icon.as_os_str().is_empty() {
            // 没有可用图标时留空，系统按目标 exe 显示。
        } else {
            link.SetIconLocation(PCWSTR(icon_w.as_ptr()), 0).map_err(|e| e.to_string())?;
        }

        let persist: IPersistFile = link.cast().map_err(|e| format!("取 IPersistFile 失败：{e}"))?;
        let path_w = wide(path);
        persist.Save(PCWSTR(path_w.as_ptr()), true).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 文件名里去掉 Windows 不允许的字符，空昵称退回 account。
fn sanitize(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|ch| if ch.is_control() || "<>:\"/\\|?*.".contains(ch) { '-' } else { ch })
        .collect();
    let trimmed = cleaned.trim_matches('-').trim();
    if trimmed.is_empty() { "account".into() } else { trimmed.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 实际写一个 .lnk 到临时目录：验证 IShellLinkW/IPersistFile 这条 COM 路径。
    #[test]
    fn writes_lnk_with_arguments_and_icon() {
        let dir = std::env::temp_dir().join(format!("astrabar-lnk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("测试.lnk");
        let target = std::env::current_exe().unwrap();
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("astrabar.ico");

        write_link(
            &link,
            &target,
            "--wechat-launch \"10001\"",
            &dir,
            "星坞：切换到微信账号「测试」",
            &icon,
        )
        .unwrap();

        assert!(link.is_file());
        assert!(std::fs::metadata(&link).unwrap().len() > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

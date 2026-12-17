//! Python 脚本固定项：定位本机解释器并用 ShellExecuteW 执行。
//! .py / .pyw 交给系统关联只会用编辑器打开，所以显式走解释器。

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONWARNING, MB_OK, SW_SHOWNORMAL,
};

/// 固定项是否是 Python 脚本。
pub fn is_python_script(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("py") || e.eq_ignore_ascii_case("pyw"))
}

/// 按优先级找解释器：正式安装的注册表记录 → py launcher → PATH → 常见安装目录。
/// 注册表优先，避免选中 PATH 里临时塞进来的便携版而丢掉用户装的第三方包。
pub fn find_python() -> Option<PathBuf> {
    find_in_registry()
        .or_else(|| find_in_path("py.exe"))
        .or_else(|| find_in_path("python.exe"))
        .or_else(|| find_in_path("python3.exe"))
        .or_else(find_in_common_dirs)
}

/// 执行脚本。admin 为真时用 runas 动词弹 UAC。
/// 返回 Err 表示没找到解释器或 ShellExecute 报错，调用方据此给用户提示。
pub fn run_python_script(script: &str, admin: bool) -> Result<(), String> {
    let interpreter = find_python().ok_or_else(|| {
        "未找到 Python 解释器（python.exe / py.exe），请先安装 Python 或把它加入 PATH".to_string()
    })?;
    let file = wide(interpreter.to_string_lossy().as_ref());
    // ShellExecuteW 的参数串按空格切分，脚本路径必须自带引号。
    let args = wide(&format!("\"{script}\""));
    // 工作目录设为脚本所在目录，脚本里的相对路径才和直接运行一致。
    let dir = Path::new(script)
        .parent()
        .map(|p| wide(p.to_string_lossy().as_ref()))
        .unwrap_or_else(|| vec![0]);
    let verb = wide("runas");
    let result = if admin {
        unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR(args.as_ptr()),
                PCWSTR(dir.as_ptr()),
                SW_SHOWNORMAL,
            )
        }
    } else {
        unsafe {
            ShellExecuteW(
                None,
                None,
                PCWSTR(file.as_ptr()),
                PCWSTR(args.as_ptr()),
                PCWSTR(dir.as_ptr()),
                SW_SHOWNORMAL,
            )
        }
    };
    let code = result.0 as isize;
    if code <= 32 {
        Err(format!(
            "启动 Python 失败（ShellExecute 返回 {code}）：脚本 {script}，解释器 {}",
            interpreter.display()
        ))
    } else {
        Ok(())
    }
}

/// 找不到解释器 / 启动失败时给用户一个可见提示，避免点击后毫无反应。
pub fn alert(message: &str) {
    let text = wide(message);
    let title = wide("星坞");
    let _ = unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_ICONWARNING | MB_OK,
        )
    };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 版本号比较用：把 "3.13.2" / "Python311" 拆成可用的数字序列。
fn version_key(s: &str) -> Vec<u32> {
    s.split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u32>().ok())
        .collect()
}

/// PATH 里找可执行文件；跳过 Microsoft Store 的 WindowsApps 别名（未安装时只是商店桩）。
fn find_in_path(file: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(file);
        if !candidate.is_file() {
            continue;
        }
        if candidate.to_string_lossy().to_lowercase().contains("\\windowsapps\\") {
            continue;
        }
        return Some(candidate);
    }
    None
}

/// 没写进 PATH 但按官方默认位置安装的 Python。
fn find_in_common_dirs() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join(r"Programs\Python"));
    }
    for key in ["PROGRAMFILES", "PROGRAMFILES(X86)"] {
        if let Some(value) = std::env::var_os(key) {
            roots.push(PathBuf::from(value));
        }
    }
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let name = dir.file_name().unwrap_or_default().to_string_lossy().to_string();
            if !name.to_lowercase().starts_with("python3") {
                continue;
            }
            let exe = dir.join("python.exe");
            if !exe.is_file() {
                continue;
            }
            let key = version_key(&name);
            if best.as_ref().is_none_or(|(k, _)| key > *k) {
                best = Some((key, exe));
            }
        }
    }
    best.map(|(_, exe)| exe)
}

/// 注册表 PythonCore：用户正式安装的版本，含 ExecutablePath 时不靠 PATH。
fn find_in_registry() -> Option<PathBuf> {
    const BASE: &str = r"Software\Python\PythonCore";
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let base = wide(BASE);
        let mut key = HKEY::default();
        if unsafe { RegOpenKeyExW(root, PCWSTR(base.as_ptr()), None, KEY_READ, &mut key) }.is_err() {
            continue;
        }
        let mut index = 0u32;
        loop {
            let mut name = [0u16; 64];
            let mut len = name.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    key,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if rc.is_err() {
                break;
            }
            index += 1;
            let version = String::from_utf16_lossy(&name[..len as usize]);
            let version_key = version_key(&version);
            if version_key.first() != Some(&3) {
                continue;
            }
            let sub = format!(r"{BASE}\{version}\InstallPath");
            let sub_wide = wide(&sub);
            let mut install = HKEY::default();
            if unsafe { RegOpenKeyExW(root, PCWSTR(sub_wide.as_ptr()), None, KEY_READ, &mut install) }
                .is_err()
            {
                continue;
            }
            let mut buf = [0u16; 1024];
            let candidate = read_reg_path(install, "ExecutablePath", &mut buf)
                .or_else(|| read_reg_path(install, "InstallPath", &mut buf).map(|p| p.join("python.exe")));
            let _ = unsafe { RegCloseKey(install) };
            if let Some(exe) = candidate {
                if exe.is_file() && best.as_ref().is_none_or(|(k, _)| version_key > *k) {
                    best = Some((version_key, exe));
                }
            }
        }
        let _ = unsafe { RegCloseKey(key) };
    }
    best.map(|(_, exe)| exe)
}

fn read_reg_path(key: HKEY, value: &str, buf: &mut [u16; 1024]) -> Option<PathBuf> {
    let name = wide(value);
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        )
    };
    if rc.is_err() {
        return None;
    }
    // REG_SZ 的 size 含结尾 NUL，去掉它再构造路径。
    let units = (size as usize / 2).min(buf.len()).saturating_sub(1);
    (units > 0).then(|| PathBuf::from(OsString::from_wide(&buf[..units])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_extension_detection() {
        assert!(is_python_script(r"C:\scripts\demo.py"));
        assert!(is_python_script(r"C:\scripts\demo.PYW"));
        assert!(!is_python_script(r"C:\Windows\System32\notepad.exe"));
        assert!(!is_python_script(r"C:\scripts\demo.py.txt"));
    }
}

use super::*;

/// 一个固定到开始菜单的快捷方式。path 可以是 exe 或 .lnk，直接用 ShellExecuteW 启动。
/// run_as_admin 为真时用 "runas" 动词提权启动（触发 UAC）；旧配置缺省为普通启动。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPin {
    pub name: String,
    pub path: String,
    pub run_as_admin: bool,
}

#[derive(Clone, Debug, Default)]
pub struct StartConfig {
    pub pins: Vec<StartPin>,
}

impl StartConfig {
    pub fn path() -> PathBuf {
        config_path_for("start-menu.json")
    }

    pub fn load() -> Self {
        let text = std::fs::read_to_string(Self::path()).unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        let pins = value
            .get("pins")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| {
                        let name = v.get("name")?.as_str()?.to_string();
                        let path = v.get("path")?.as_str()?.to_string();
                        let run_as_admin = v.get("run_as_admin").and_then(Value::as_bool).unwrap_or(false);
                        (!path.trim().is_empty()).then_some(StartPin { name, path, run_as_admin })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { pins }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(&serde_json::json!({
            "pins": self.pins.iter().map(|p| serde_json::json!({
                "name": p.name, "path": p.path, "run_as_admin": p.run_as_admin,
            })).collect::<Vec<_>>(),
        }))
        .map_err(|e| e.to_string())?;
        // 原子替换，固定项增删时不会写坏配置。
        astrabar::core::support::atomic_write_text(path, &text).map_err(|e| e.to_string())
    }
}

/// 「所有应用」里的一个条目。图标按需加载，列表本身只是路径。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartApp {
    pub name: String,
    pub path: String,
}

// 枚举结果后台预热 + 进程内缓存。
// 原实现在「所有应用」首次展开的 UI 线程里同步递归遍历两个 Programs 目录
// （几百个 .lnk + 字符串处理），首次展开必然卡一帧。现在启动后即由后台线程
// 预热；展开时若已就绪直接用缓存，未就绪先画空列表，tick 里轮询到就绪再刷新。
use std::sync::{OnceLock, RwLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppsCache {
    Pending,
    Ready(Vec<StartApp>),
}

static APPS: OnceLock<RwLock<AppsCache>> = OnceLock::new();

fn apps_slot() -> &'static RwLock<AppsCache> {
    APPS.get_or_init(|| RwLock::new(AppsCache::Pending))
}

/// 当前缓存快照。Pending 表示后台枚举还没完成。
pub fn cached_apps() -> AppsCache {
    apps_slot().read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// 启动后调用：后台线程预热「所有应用」列表（不阻塞 UI 线程）。
pub fn warm_apps_async() {
    if cached_apps() != AppsCache::Pending {
        return;
    }
    std::thread::Builder::new()
        .name("astrabar-start-apps".into())
        .spawn(|| {
            let apps = enumerate_apps();
            if let Ok(mut guard) = apps_slot().write() {
                *guard = AppsCache::Ready(apps);
            }
        })
        .ok();
}

/// 诊断/重建用：丢弃当前缓存并在后台重新枚举。
pub fn invalidate_apps_async() {
    if let Ok(mut guard) = apps_slot().write() {
        *guard = AppsCache::Pending;
    }
    warm_apps_async();
}

/// 枚举开始菜单两个 Programs 目录下的 .lnk（不做 UWP AppsFolder，避免 COM 枚举拖慢展开）。
pub fn enumerate_apps() -> Vec<StartApp> {
    let mut roots = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Ok(programdata) = std::env::var("ProgramData") {
        roots.push(PathBuf::from(programdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in roots {
        walk_shortcuts(&root, 0, &mut out, &mut seen);
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out.truncate(120);
    out
}

pub fn walk_shortcuts(
    dir: &std::path::Path,
    depth: u32,
    out: &mut Vec<StartApp>,
    seen: &mut std::collections::HashSet<String>,
) {
    if depth > 3 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_shortcuts(&path, depth + 1, out, seen);
            continue;
        }
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
            continue;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        if name.starts_with("卸载") || name.to_lowercase().starts_with("uninstall") {
            continue;
        }
        let full = path.to_string_lossy().to_string();
        if seen.insert(full.to_lowercase()) {
            out.push(StartApp { name, path: full });
        }
    }
}

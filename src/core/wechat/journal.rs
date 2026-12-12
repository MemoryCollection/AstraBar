//! 一次替换的账本：记住原内容、被改名的文件、新写的文件和错误。
//!
//! 凭据与头像共用同一本账，任一步失败一起回滚，不会出现「凭据换了头像没换」。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

const OLD_MARKER: &str = ".orbit-old-";

pub struct RestoreJournal {
    stamp: String,
    originals: HashMap<PathBuf, Vec<u8>>,
    moved: Vec<(PathBuf, PathBuf)>,
    written: Vec<PathBuf>,
    pub errors: Vec<String>,
}

impl RestoreJournal {
    pub fn new(stamp: &str) -> Self {
        Self {
            stamp: stamp.to_string(),
            originals: HashMap::new(),
            moved: Vec::new(),
            written: Vec::new(),
            errors: Vec::new(),
        }
    }

    pub fn is_empty_result(&self) -> bool {
        self.errors.is_empty()
    }

    /// 把 source 写到 target；target 被占用就先删、删不掉才改名。
    pub fn replace(&mut self, source: &Path, target: &Path, label: &str) {
        let result = self.replace_inner(source, target);
        if let Err(e) = result {
            self.errors.push(format!("{label} 替换失败：{e}"));
        }
    }

    fn replace_inner(&mut self, source: &Path, target: &Path) -> Result<(), String> {
        if target.exists() {
            self.remember(target);
            if !try_delete(target) {
                let renamed = renamed_path(target, &self.stamp);
                if try_move(target, &renamed) {
                    self.moved.push((target.to_path_buf(), renamed));
                } else {
                    // 改名也失败：个别环境锁写但不锁覆盖，最后试一次直接覆盖。
                    copy_file(source, target).map_err(|e| e.to_string())?;
                    self.written.push(target.to_path_buf());
                    return Ok(());
                }
            }
        }
        copy_file(source, target).map_err(|e| e.to_string())?;
        self.written.push(target.to_path_buf());
        Ok(())
    }

    /// 换账号时清掉旧头像（文件名和快照账号 ID 不一样）。
    pub fn remove(&mut self, target: &Path, label: &str) {
        if !target.exists() {
            return;
        }
        self.remember(target);
        if try_delete(target) {
            return;
        }
        let renamed = renamed_path(target, &self.stamp);
        if try_move(target, &renamed) {
            self.moved.push((target.to_path_buf(), renamed));
        } else {
            self.errors.push(format!("{label} 删不掉也改不了名，可能仍被占用"));
        }
    }

    pub fn rollback(&mut self) {
        for path in &self.written {
            let _ = try_delete(path);
        }
        for (original, renamed) in self.moved.iter().rev() {
            if !original.exists() && renamed.exists() {
                let _ = try_move(renamed, original);
            }
        }
        for (path, bytes) in &self.originals {
            if !path.exists() {
                let _ = std::fs::write(path, bytes);
            }
        }
    }

    /// 删除被改名的旧文件；返回删掉的个数（仍被占用的留到下次）。
    pub fn cleanup_moved(&self) -> usize {
        self.moved.iter().filter(|(_, renamed)| try_delete(renamed)).count()
    }

    fn remember(&mut self, path: &Path) {
        if self.originals.contains_key(path) {
            return;
        }
        if let Ok(bytes) = std::fs::read(path) {
            self.originals.insert(path.to_path_buf(), bytes);
        }
    }
}

pub fn old_marker() -> &'static str {
    OLD_MARKER
}

fn renamed_path(target: &Path, stamp: &str) -> PathBuf {
    let mut name = target.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(OLD_MARKER);
    name.push(stamp);
    target.with_file_name(name)
}

fn copy_file(source: &Path, target: &Path) -> std::io::Result<()> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(source, target)?;
    Ok(())
}

fn try_delete(path: &Path) -> bool {
    if !path.exists() {
        return true;
    }
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(path, perms);
        }
    }
    std::fs::remove_file(path).is_ok()
}

fn try_move(source: &Path, target: &Path) -> bool {
    if target.exists() {
        let _ = try_delete(target);
    }
    std::fs::rename(source, target).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_restores_original_bytes() {
        let dir = std::env::temp_dir().join(format!("astrabar-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source");
        let target = dir.join("target");
        std::fs::write(&source, b"new").unwrap();
        std::fs::write(&target, b"old").unwrap();

        let mut journal = RestoreJournal::new("t");
        journal.replace(&source, &target, "凭据");
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        journal.rollback();
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

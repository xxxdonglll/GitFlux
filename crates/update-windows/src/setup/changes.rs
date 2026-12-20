//! Only replace package-owned files. Keep a same-volume backup until the
//! launcher, version pointer, shortcuts and uninstall record have all succeeded.
use super::*;
use tempfile::TempPath;

#[derive(Default)]
pub(super) struct Changes {
    files: Vec<(PathBuf, Option<TempPath>)>,
    dirs: Vec<PathBuf>,
    pub(super) links: Vec<(PathBuf, Option<Vec<u8>>)>,
}
impl Changes {
    /// Move a managed file aside until the entire uninstall has succeeded.
    /// A failed attempt restores the launcher and files via the same rollback as repair.
    pub(super) fn stage_removal(&mut self, path: &Path, backup: TempPath) -> Result<()> {
        fs::rename(path, &backup)
            .with_context(|| format!("无法移除 {}，请检查占用和权限后重试", path.display()))?;
        self.files.push((path.to_owned(), Some(backup)));
        Ok(())
    }
    pub(super) fn directory(&mut self, path: &Path) -> Result<()> {
        if !path.try_exists()? {
            fs::create_dir(path)?;
            self.dirs.push(path.to_owned());
        }
        regular_dir(path)
    }
    pub(super) fn replace(&mut self, source: &Path, to: &Path, repair: bool) -> Result<()> {
        let backup = if to.try_exists()? {
            ensure!(
                to.symlink_metadata()?.is_file(),
                "文件被占用或不是普通文件：{}",
                to.display()
            );
            if repair
                && update_core::hash(File::open(source)?)? == update_core::hash(File::open(to)?)?
            {
                return Ok(());
            }
            let backup = tempfile::NamedTempFile::new_in(to.parent().context("无效安装目录")?)?
                .into_temp_path();
            fs::copy(to, &backup).with_context(|| format!("无法备份 {}", to.display()))?;
            Some(backup)
        } else {
            None
        };
        fs::rename(source, to)
            .with_context(|| format!("无法替换 {}，请关闭正在使用它的程序后重试", to.display()))?;
        self.files.push((to.to_owned(), backup));
        Ok(())
    }
    pub(super) fn commit(mut self) {
        self.files.clear();
        self.links.clear();
        self.dirs.clear();
    }
}
impl Drop for Changes {
    fn drop(&mut self) {
        for (path, old) in self.links.drain(..).rev() {
            if let Some(bytes) = old {
                let _ = atomic(&path, &bytes);
            } else {
                let _ = fs::remove_file(path);
            }
        }
        for (path, old) in self.files.drain(..).rev() {
            if let Some(backup) = old {
                if fs::rename(&backup, path).is_err() {
                    let _ = backup.keep();
                }
            } else {
                let _ = fs::remove_file(path);
            }
        }
        for path in self.dirs.drain(..).rev() {
            let _ = fs::remove_dir(path);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restore_old_files_if_later_write_fails() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("GitFlux.exe");
        let staged = dir.path().join("candidate");
        fs::write(&dest, "original").unwrap();
        fs::write(&staged, "replacement").unwrap();
        let mut changes = Changes::default();
        changes.replace(&staged, &dest, false).unwrap();
        assert_eq!(fs::read_to_string(&dest).unwrap(), "replacement");
        assert!(changes.replace(&staged, &dest, false).is_err());
        drop(changes);
        assert_eq!(fs::read_to_string(&dest).unwrap(), "original");
    }
}

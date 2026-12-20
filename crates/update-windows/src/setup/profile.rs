//! Deleting settings is opt-in for scripts. Never walk into other directories or
//! read a credential to remove it. A missing credential/file is already clean.
use super::*;
use std::{
    io::ErrorKind,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
};

pub fn profile_lease() -> Result<File> {
    let guard = user_lock("GitFlux-user-profile.lock")?;
    guard
        .try_lock_shared()
        .context("正在清理 GitFlux 个人数据，请稍后启动")?;
    Ok(guard)
}

pub(super) fn exclusive() -> Result<File> {
    let guard = user_lock("GitFlux-user-profile.lock")?;
    guard
        .try_lock()
        .context("个人配置正在使用，请关闭 GitFlux 和便携版后重试")?;
    Ok(guard)
}

fn personal_file(name: &str) -> bool {
    use platform::subscription::{FILE, LOCK, TEMP};
    if matches!(name, "settings.json" | FILE | LOCK | TEMP) {
        return true;
    }
    if let Some(pid) = name
        .strip_prefix("settings.")
        .and_then(|s| s.strip_suffix(".tmp"))
    {
        return pid
            .parse::<u32>()
            .is_ok_and(|p| p > 0 && p.to_string() == pid);
    }
    name.strip_prefix("update-")
        .and_then(|s| s.strip_suffix(".json"))
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(super) fn ordinary_file(path: &Path) -> Result<bool> {
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "文件类型异常，已停止清理 {}",
        path.display()
    );
    ensure!(
        !meta.permissions().readonly(),
        "文件只读，请检查权限后重试 {}",
        path.display()
    );
    Ok(true)
}

pub(super) fn check_ancestors(dir: &Path) -> Result<()> {
    ensure!(
        dir.is_absolute()
            && dir.parent().is_some()
            && !dir
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)),
        "无法确认数据目录，已停止清理"
    );
    for path in dir.ancestors().filter(|p| p.parent().is_some()) {
        if !path.try_exists()? {
            continue;
        }
        regular_dir(path).context("请检查目录是否包含链接或目录联接")?;
    }
    Ok(())
}

// Keep DELETE access on every identified file while preflighting the set. A
// single locked file must not cause a partial purge of the remaining settings.
pub(super) struct Data {
    dir: PathBuf,
    files: Vec<(PathBuf, File)>,
}
impl Data {
    pub(super) fn prepare(dir: PathBuf) -> Result<Self> {
        check_ancestors(&dir)?;
        let mut files = Vec::new();
        if dir.try_exists()? {
            for entry in dir.read_dir()? {
                let entry = entry?;
                if !entry.file_name().to_str().is_some_and(personal_file) {
                    continue;
                }
                let path = entry.path();
                if ordinary_file(&path)? {
                    let guard = File::options()
                        .access_mode(DELETE)
                        .share_mode(FILE_SHARE_DELETE)
                        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                        .open(&path)
                        .with_context(|| {
                            format!("无法清理 {}，请关闭占用文件的程序后重试", path.display())
                        })?;
                    files.push((path, guard));
                }
            }
        }
        Ok(Self { dir, files })
    }

    pub(super) fn clear(self, remove_key: impl FnOnce() -> Result<()>) -> Result<()> {
        remove_key().context("未能删除 AI 密钥，请检查 Windows 凭据管理器后重试")?;
        for (path, guard) in self.files {
            // Delete the checked file by handle, not whatever later occupies its name.
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
            };
            let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
            // SAFETY: guard owns the live DELETE handle and disposition has the specified size.
            if unsafe {
                SetFileInformationByHandle(
                    guard.as_raw_handle(),
                    FileDispositionInfo,
                    (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                    size_of::<FILE_DISPOSITION_INFO>() as u32,
                )
            } == 0
            {
                return Err(std::io::Error::last_os_error()).with_context(|| {
                    format!(
                        "AI 密钥已清理，个人配置未全部清理，请重试 {}",
                        path.display()
                    )
                });
            }
        }
        // Only remove an empty default profile, never a caller-supplied directory.
        if env::var_os("GITFLUX_HOME").is_none()
            && env::var_os("LOCALAPPDATA")
                .is_some_and(|d| PathBuf::from(d).join("GitFlux") == self.dir)
        {
            let _ = fs::remove_dir(self.dir);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The test harness injects the credential action. Never reach into a
    // developer's real vault, even if a test process has GITFLUX_HOME set.
    #[test]
    fn removes_only_owned_files_and_tolerates_an_empty_profile() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().to_owned();
        let managed = [
            "chatgpt.dpapi",
            "chatgpt.dpapi.tmp",
            "chatgpt.lock",
            "settings.json",
            "settings.137.tmp",
            "update-123456789abcdef0.json",
        ];
        let keep = [
            "chatgpt.dpapi.bak",
            "chatgpt.other",
            "settings.json.bak",
            "settings.old.tmp",
            "settings.0.tmp",
            "settings.42.tmp.txt",
            "update-other.json",
            "update-xxxxxxxxxxxxxxxx.json",
            "gitconfig",
            "unrelated.txt",
        ];
        for n in managed.iter().chain(&keep) {
            fs::write(home.join(n), "fixture").unwrap();
        }
        fs::create_dir(home.join("repo")).unwrap();
        fs::write(home.join("repo/settings.json"), "worktree").unwrap();
        let mut deletes = 0;
        for _ in 0..2 {
            Data::prepare(home.clone())
                .unwrap()
                .clear(|| {
                    deletes += 1;
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(deletes, 2);
        for n in managed {
            assert!(!home.join(n).exists())
        }
        for n in keep {
            assert_eq!(fs::read(home.join(n)).unwrap(), b"fixture")
        }
        assert_eq!(
            fs::read(home.join("repo/settings.json")).unwrap(),
            b"worktree"
        );
        Data::prepare(home.join("missing"))
            .unwrap()
            .clear(|| Ok(()))
            .unwrap();
        assert!(!home.join("missing").exists());
    }
    #[test]
    fn failed_preflight_or_vault_cleanup_keeps_settings_for_retry() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().to_owned();
        let path = home.join("settings.json");
        fs::write(&path, "fixture").unwrap();
        let held = File::options()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(Data::prepare(home.clone()).is_err());
        drop(held);
        assert!(
            Data::prepare(home.clone())
                .unwrap()
                .clear(|| bail!("fixture"))
                .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), b"fixture");
        Data::prepare(home).unwrap().clear(|| Ok(())).unwrap();
        assert!(!path.exists());
    }
    #[test]
    fn refuses_ambiguous_targets_and_does_not_descend_into_settings_directory() {
        assert!(check_ancestors(Path::new("relative")).is_err());
        assert!(check_ancestors(Path::new("C:\\")).is_err());
        let temp = tempfile::tempdir().unwrap();
        let sub = temp.path().join("settings.json");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("keep"), "fixture").unwrap();
        assert!(Data::prepare(temp.path().to_owned()).is_err());
        assert!(sub.join("keep").exists());
    }
}

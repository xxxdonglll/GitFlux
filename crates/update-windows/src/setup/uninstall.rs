//! Interactive and silent removals share one synchronous operation. The caller
//! receives the real result; only disposal of the running image is deferred.
use super::*;
use std::{ffi::OsString, os::windows::process::CommandExt};

pub(super) fn flags(args: &[OsString]) -> Result<bool> {
    let mut quiet = false;
    let mut purge = false;
    for arg in args {
        match arg.to_str() {
            Some("--silent") if !quiet => quiet = true,
            Some("--purge-user-data") if !purge => purge = true,
            _ => bail!(i18n::ui().invalid_uninstall_arguments),
        }
    }
    ensure!(!purge || quiet, i18n::ui().cleanup_requires_wizard);
    Ok(purge)
}

fn stage_file(changes: &mut Changes, path: &Path) -> Result<()> {
    if profile::ordinary_file(path)? {
        let backup = tempfile::NamedTempFile::new_in(
            path.parent().context(i18n::ui().invalid_file_location)?,
        )?;
        changes.stage_removal(path, backup.into_temp_path())?;
    }
    Ok(())
}

fn stage_versions(versions: &Path, current: &str, changes: &mut Changes) -> Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    if !versions.try_exists()? {
        return Ok(dirs);
    }
    regular_dir(versions)?;
    for entry in versions.read_dir()? {
        let p = entry?.path();
        if stable(&p.file_name().unwrap().to_string_lossy()).is_err() {
            continue;
        }
        if regular_dir(&p).is_err() {
            ensure!(
                p.file_name() != Some(current.as_ref()),
                i18n::ui().invalid_version_directory
            );
            continue;
        }
        if p.file_name() != Some(current.as_ref()) {
            let Ok(receipt) = fs::read(p.join("receipt.json")) else {
                continue;
            };
            let Ok(sig) = fs::read(p.join("receipt.sig")) else {
                continue;
            };
            let Ok(info) = update_core::signed::<update_core::Receipt>(&receipt, &sig) else {
                continue;
            };
            if p.file_name() != Some(info.version.as_ref()) {
                continue;
            }
        }
        for name in FILES.into_iter().chain(["receipt.json", "receipt.sig"]) {
            stage_file(changes, &p.join(name))?;
        }
        dirs.push(p);
    }
    Ok(dirs)
}

fn retire_image(dir: &Path, exe: &Path, changes: &mut Changes) -> Result<()> {
    // Windows permits a same-volume rename of the running image, but releases
    // it for deletion only after exit. Use a random name, never the live path.
    ensure!(
        profile::ordinary_file(exe)?,
        i18n::ui().installation_entry_missing
    );
    let temp = env::temp_dir();
    let location = if temp.starts_with(dir) || temp.components().next() != dir.components().next() {
        dir
    } else {
        &temp
    };
    let backup = tempfile::Builder::new()
        .prefix("GitFlux-uninstall-")
        .suffix(".tmp")
        .tempfile_in(location)?
        .into_temp_path();
    let path = backup.to_path_buf();
    changes.stage_removal(exe, backup)?;
    let powershell =
        PathBuf::from(env::var_os("SystemRoot").context(i18n::ui().windows_directory_missing)?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    const CLEANUP: &str = r#"
        Wait-Process -Id $env:GF_EXIT_PID -ErrorAction SilentlyContinue
        if ([IO.File]::Exists($env:GF_RETIRED)) {
            [IO.File]::Delete($env:GF_RETIRED)
            try { [IO.Directory]::Delete($env:GF_EMPTY_DIR, $false) } catch {}
        }"#;
    Command::new(powershell)
        .creation_flags(0x08000000)
        .current_dir(temp)
        .env("GF_EXIT_PID", std::process::id().to_string())
        .env("GF_RETIRED", path)
        .env("GF_EMPTY_DIR", dir)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            CLEANUP,
        ])
        .spawn()
        .context(i18n::ui().deferred_cleanup_failed)?;
    Ok(())
}

pub(super) fn remove(installed: &Existing, purge: bool, step: impl Fn(usize)) -> Result<()> {
    step(0);
    let _gate = setup_lock()?;
    ensure!(
        paths::registered()?.as_ref() == Some(installed),
        i18n::ui().uninstall_target_changed
    );
    let dir = &installed.dir;
    profile::check_ancestors(dir)?;
    let layout = Install(dir.clone());
    let lock = layout.lock_file()?;
    lock.try_lock()
        .context(i18n::ui().close_gitflux_and_retry_uninstall)?;
    ensure!(
        !dir.join(JOURNAL).try_exists()?,
        i18n::ui().wait_for_update_to_finish
    );
    let current = layout.current()?;
    ensure!(
        current == installed.version,
        i18n::ui().repair_version_record
    );
    let _shared = purge.then(profile::exclusive).transpose()?;
    let data = if purge {
        Some(profile::Data::prepare(
            platform::user_data_dir().context(i18n::ui().cannot_locate_profile_directory)?,
        )?)
    } else {
        None
    };

    step(1);
    let mut changes = Changes::default();
    let tx = winreg::transaction::Transaction::new()?;
    RegKey::predef(HKEY_CURRENT_USER)
        .delete_subkey_transacted(REG, &tx)
        .context(i18n::ui().cannot_remove_uninstall_entry)?;
    shell::shortcuts(dir, Some(installed), false, false, &mut changes)?;
    step(2);
    let versions = dir.join("versions");
    let desktop = versions.join(&current).join("GitFlux.exe");
    let launcher = dir.join("GitFlux.exe");
    let versioned = paths::same(&desktop, &env::current_exe()?);
    if versioned {
        retire_image(dir, &desktop, &mut changes)?;
    }
    let dirs = stage_versions(&versions, &current, &mut changes)?;
    for name in ["current", FAILED, READY] {
        stage_file(&mut changes, &dir.join(name))?;
    }
    if versioned {
        stage_file(&mut changes, &launcher)?;
    } else {
        retire_image(dir, &launcher, &mut changes)?;
    }
    step(3);
    if let Some(data) = data {
        data.clear(|| platform::credentials::replace(None))?;
    }
    // No further reversible operation may fail silently after personal data
    // has been cleared. Report this exceptional case accurately for a retry.
    step(4);
    tx.commit().context(if purge {
        i18n::ui().retry_unregister
    } else {
        i18n::ui().cannot_save_uninstall_entry_retry
    })?;
    changes.commit();
    for p in dirs {
        let _ = fs::remove_dir(p);
    }
    let _ = fs::remove_dir(versions);
    drop(lock);
    let _ = fs::remove_file(dir.join(".gitflux-lock"));
    let _ = fs::remove_dir(dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn silent_purge_requires_an_explicit_flag() {
        let parse = |s: &str| flags(&s.split_whitespace().map(OsString::from).collect::<Vec<_>>());
        assert!(!parse("").unwrap());
        assert!(!parse("--silent").unwrap());
        assert!(parse("--silent --purge-user-data").unwrap());
        assert!(parse("--purge-user-data --silent").unwrap());
        assert!(parse("--purge-user-data").is_err());
        assert!(parse("--silent --purge-user-data --other").is_err());
        assert!(parse("--silent --silent").is_err());
    }
    #[test]
    fn rollback_restores_program_files_and_preserves_unowned_versions() {
        let d = tempfile::tempdir().unwrap();
        for version in ["0.15.0", "0.10.0"] {
            let v = d.path().join(version);
            fs::create_dir(&v).unwrap();
            fs::write(v.join("GitFlux.exe"), version).unwrap();
            fs::write(v.join("user.txt"), "keep").unwrap();
        }
        let exe = d.path().join("0.15.0/GitFlux.exe");
        {
            let mut changes = Changes::default();
            stage_versions(d.path(), "0.15.0", &mut changes).unwrap();
            assert!(!exe.exists());
            assert!(d.path().join("0.10.0/GitFlux.exe").exists());
            assert!(d.path().join("0.15.0/user.txt").exists());
        }
        assert_eq!(fs::read_to_string(exe).unwrap(), "0.15.0");
    }
}

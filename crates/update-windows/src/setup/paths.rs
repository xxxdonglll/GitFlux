use super::*;
use std::{io::ErrorKind, os::windows::ffi::OsStrExt, path::Prefix, ptr::null_mut};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

const MIB: u64 = 1 << 20;

pub(super) fn registered() -> Result<Option<Existing>> {
    let key = match RegKey::predef(HKEY_CURRENT_USER).open_subkey(REG) {
        Ok(key) => key,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let dir = PathBuf::from(key.get_value::<String, _>("InstallLocation")?);
    validate_name(&dir)?;
    let version: String = key.get_value("DisplayVersion")?;
    stable(&version)?;
    Ok(Some(Existing {
        dir,
        version,
        desktop: key.get_value::<u32, _>("DesktopShortcut").unwrap_or(0) != 0,
        menu: key.get_value::<u32, _>("MenuShortcut").unwrap_or(1) != 0,
    }))
}

pub(super) fn same(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(a),Ok(b)) if a == b)
}

fn validate_name(dir: &Path) -> Result<()> {
    use std::path::Component;
    ensure!(
        dir.is_absolute()
            && dir.file_name().is_some()
            && matches!(dir.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_))),
        i18n::ui().absolute_folder_required
    );
    let path = dir
        .to_str()
        .context(i18n::ui().select_a_valid_installation_path)?;
    ensure!(
        path.encode_utf16().count() <= 200,
        i18n::ui().choose_a_shorter_path
    );
    for part in path[2..].split(['\\', '/']).filter(|s| !s.is_empty()) {
        let name = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(
            name.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || matches!(
            name.as_bytes(),
            [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
        );
        ensure!(
            !device
                && !part.ends_with([' ', '.'])
                && !part.contains(['<', '>', ':', '"', '|', '?', '*'])
                && !part.chars().any(char::is_control),
            i18n::ui().invalid_folder_name_choose_again
        );
    }
    Ok(())
}

// Probe only an existing ancestor. Advancing the wizard never creates the destination.
pub(super) fn check(dir: &Path, installed: Option<&Existing>, length: u64) -> Result<u64> {
    validate_name(dir)?;
    if let Some(previous) = installed {
        ensure!(
            same(dir, &previous.dir),
            i18n::ui().uninstall_before_relocating
        );
        ensure!(
            stable(&previous.version)? <= stable(VERSION)?,
            i18n::ui().newer_installation
        );
    }
    let mut ancestor = None;
    for path in dir.ancestors().filter(|p| p.parent().is_some()) {
        match path.symlink_metadata() {
            Ok(_) => {
                regular_dir(path).context(i18n::ui().regular_directory_required)?;
                ancestor.get_or_insert(path);
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e).context(i18n::ui().destination_access_error),
        }
    }
    let parent = ancestor.unwrap_or_else(|| dir.ancestors().last().unwrap());
    if dir.exists() {
        if installed.is_none() {
            ensure!(
                dir.read_dir()?.next().is_none(),
                i18n::ui().empty_install_folder_required
            );
        } else {
            let layout = Install(dir.to_owned());
            if let Ok(current) = layout.current() {
                ensure!(
                    stable(&current)? <= stable(VERSION)?,
                    i18n::ui().installer_too_old
                );
            }
            ensure!(
                !dir.join(JOURNAL).try_exists()?,
                i18n::ui().finish_previous_update_first
            );
        }
    }
    let path: Vec<_> = parent.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: path is terminated and the output pointer is valid for the call.
    ensure!(
        unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, null_mut(), null_mut()) } != 0,
        i18n::ui().cannot_read_free_space
    );
    let need = required_mb(length);
    ensure!(free / MIB >= need, i18n::fmt!(at_least_mb_required, need));
    tempfile::NamedTempFile::new_in(parent)
        .context(i18n::ui().choose_a_folder_writable_by_the_current)?;
    Ok(free / MIB)
}

// Include the temporary ZIP, extracted payload and room for metadata.
pub(super) fn required_mb(length: u64) -> u64 {
    (length.div_ceil(MIB) * 5).max(96)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_ambiguous_locations() {
        for path in [
            r"C:\",
            r"\\server\share\GitFlux",
            "relative",
            r"C:\one\..\two",
            r"D:\bad.",
            r"C:\con.txt",
            r"D:\file:stream",
        ] {
            assert!(validate_name(Path::new(path)).is_err(), "{path}");
        }
        validate_name(Path::new(r"D:\开发 工具\GitFlux")).unwrap();
    }
    #[test]
    fn registered_location_is_fixed_and_downgrades_are_blocked() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("GitFlux");
        let mut old = Existing {
            dir: dir.clone(),
            version: VERSION.into(),
            desktop: true,
            menu: false,
        };
        check(&dir, Some(&old), 10).unwrap();
        assert!(check(&root.path().join("Another"), Some(&old), 10).is_err());
        old.version = "999.0.0".into();
        assert!(check(&dir, Some(&old), 10).is_err());
        assert!(!dir.exists());
    }
    #[test]
    fn validation_leaves_no_install_and_rejects_other_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("中文 测试").join("App");
        check(&dir, None, 10).unwrap();
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
        fs::write(root.path().join("mine.txt"), "mine").unwrap();
        assert!(check(root.path(), None, 10).is_err());
    }
}

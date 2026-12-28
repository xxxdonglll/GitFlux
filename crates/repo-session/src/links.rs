//! Inspect a link as a leaf. Ancestors always use the normal no-reparse guard.
use crate::pull::{safe_path, validate_path};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn leaf(root: &Path, name: &str) -> Result<PathBuf> {
    validate_path(name)?;
    match name.rsplit_once('/') {
        Some((dir, base)) => Ok(safe_path(root, dir)?.join(base)),
        None => Ok(root.join(name)),
    }
}

pub(crate) fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match path.symlink_metadata() {
        Ok(meta) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    meta.file_attributes() & 0x400 == 0 || meta.is_symlink(),
                    i18n::ui().reparse_point_in_path_stopped
                );
            }
            Ok(Some(meta))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

// On Windows is_symlink() also matches junctions. Check the tag on the
// leaf handle and hold it against substitution until read_link completes.
#[cfg(windows)]
fn pin_symbolic_link(path: &Path) -> Result<fs::File> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::{
        Storage::FileSystem::{
            FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FileAttributeTagInfo,
            GetFileInformationByHandleEx,
        },
        System::SystemServices::IO_REPARSE_TAG_SYMLINK,
    };
    let file = fs::File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: file owns the open handle and info is the documented output
    // structure for FileAttributeTagInfo, with its exact byte size.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileAttributeTagInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    ensure!(
        info.ReparseTag == IO_REPARSE_TAG_SYMLINK,
        i18n::ui().reparse_point_in_path_stopped
    );
    Ok(file)
}

// OsString preserves the original encoding, including non-UTF8 paths and dangling targets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Link {
    target: OsString,
    directory: bool,
}

impl Link {
    pub(crate) fn read(path: &Path, meta: &fs::Metadata) -> Result<Self> {
        ensure!(
            meta.is_symlink(),
            i18n::ui().repository_changed_before_write
        );
        #[cfg(windows)]
        let pinned = pin_symbolic_link(path)?;
        #[cfg(windows)]
        let directory = {
            use std::os::windows::fs::FileTypeExt;
            pinned.metadata()?.file_type().is_symlink_dir()
        };
        #[cfg(not(windows))]
        let directory = false;
        Ok(Self {
            target: fs::read_link(path)?.into_os_string(),
            directory,
        })
    }

    pub(crate) fn describe(&self) -> String {
        let t = i18n::ui();
        let kind = if self.directory {
            t.recovery_directory_link
        } else {
            t.recovery_symbolic_link
        };
        let target = match self.target.to_str() {
            Some(text) if !text.chars().any(char::is_control) => text.to_owned(),
            _ => format!("{:?}", self.target),
        };
        format!("{kind} → {target}")
    }

    pub(crate) fn create(&self, path: &Path) -> Result<()> {
        #[cfg(windows)]
        if self.directory {
            std::os::windows::fs::symlink_dir(&self.target, path)?;
        } else {
            std::os::windows::fs::symlink_file(&self.target, path)?;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&self.target, path)?;
        ensure!(
            Self::read(path, &path.symlink_metadata()?)? == *self,
            i18n::ui().restore_inconsistent
        );
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;
    #[test]
    fn junction_is_not_a_recoverable_symbolic_link() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let destination = tmp.path().join("outside");
        fs::create_dir(&destination)?;
        let junction = tmp.path().join("junction");
        let proc=std::process::Command::new("powershell.exe")
            .args(["-NoProfile","-NonInteractive","-Command","$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:FIXTURE_LINK -Target $env:FIXTURE_DIR | Out-Null"])
            .env("FIXTURE_LINK",&junction).env("FIXTURE_DIR",&destination)
            .creation_flags(0x08000000)
            .output()?;
        assert!(
            proc.status.success(),
            "{}",
            String::from_utf8_lossy(&proc.stderr)
        );
        assert_eq!(
            pin_symbolic_link(&junction).unwrap_err().to_string(),
            i18n::ui().reparse_point_in_path_stopped
        );
        assert!(Link::read(&junction, &junction.symlink_metadata()?).is_err());
        assert!(leaf(tmp.path(), "junction/child").is_err());
        Ok(())
    }
}

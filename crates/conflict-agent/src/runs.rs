//! Keep the lease outside the temporary session directory. A host
//! crash releases it, so the next launch can remove that run's temporary home.
use super::*;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
};

const PREFIX: &str = "gitflux-agent-";
const LENGTH: usize = 14;

pub(super) fn root() -> Result<PathBuf> {
    Ok(windows::system_local()?
        .join("GitFlux")
        .join("ConflictAgents")
        .join("runs"))
}

pub(super) struct Run {
    // Release the lease only after TempDir has tried to remove the session.
    dir: tempfile::TempDir,
    lease: Lease,
}
struct Lease {
    file: fs::File,
    path: PathBuf,
}
impl Drop for Lease {
    fn drop(&mut self) {
        if self.path.with_extension("").try_exists().is_ok_and(|v| !v) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Run {
    pub fn new(parent: &Path) -> Result<Self> {
        fs::create_dir_all(parent)?;
        sweep(parent)?;
        let dir = tempfile::Builder::new()
            .prefix(PREFIX)
            .rand_bytes(LENGTH)
            .tempdir_in(parent)?;
        let path = dir.path().with_extension("lease");
        let file = fs::File::create_new(&path)?;
        file.try_lock()?;
        let mut lease = Lease { file, path };
        // An empty marker denotes an owner that has not acquired its lock yet.
        lease.file.write_all(b"1")?;
        lease.file.sync_all()?;
        Ok(Self { dir, lease })
    }
    pub fn path(&self) -> &Path {
        self.dir.path()
    }
    pub fn close(self) -> Result<()> {
        self.dir.close()?;
        drop(self.lease);
        Ok(())
    }
}

fn sweep(parent: &Path) -> Result<()> {
    let root = parent.canonicalize()?;
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix(".lease"))
            .and_then(|s| s.strip_prefix(PREFIX))
            .filter(|s| s.len() == LENGTH && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        else {
            continue;
        };
        if !entry.file_type()?.is_file() {
            continue;
        }
        let Ok(file) = fs::File::options()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)
        else {
            continue;
        };
        if file.metadata()?.len() != 1 || file.try_lock().is_err() {
            continue;
        }
        let dir = parent.join(format!("{PREFIX}{name}"));
        let lease = Lease { file, path };
        if !dir.try_exists()? {
            continue;
        }
        let meta = dir.symlink_metadata()?;
        ensure!(
            meta.is_dir()
                && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                && dir.canonicalize()?.parent() == Some(root.as_path()),
            i18n::ui().agent_isolation
        );
        windows::cleanup_alias(&dir);
        // The owner may have just crashed. Its lease is released before all
        // executable mappings of the closing Job have necessarily gone away.
        // Hold the exclusive lease throughout the bounded retry.
        for attempt in 0..=6 {
            match fs::remove_dir_all(&dir) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) if attempt < 6 && matches!(e.raw_os_error(), Some(5 | 32 | 33 | 145)) => {
                    std::thread::sleep(std::time::Duration::from_millis(40 << attempt));
                }
                Err(e) => return Err(e).with_context(|| dir.display().to_string()),
            }
        }
        drop(lease);
    }
    Ok(())
}

#[test]
fn abandoned_home_is_cleaned_without_touching_a_live_session() -> Result<()> {
    let root = tempfile::tempdir()?;
    let live = Run::new(root.path())?;
    let abandoned = Run::new(root.path())?;
    let abandoned_dir = abandoned.dir.keep();
    fs::write(abandoned_dir.join("auth.json"), "synthetic")?;
    drop(abandoned.lease);
    let unrelated = root.path().join("gitflux-agent-123456789abcde");
    fs::create_dir(&unrelated)?;
    sweep(root.path())?;
    assert!(live.path().is_dir());
    assert!(!abandoned_dir.exists());
    assert!(unrelated.exists());
    live.close()?;
    assert_eq!(root.path().read_dir()?.count(), 1);
    Ok(())
}

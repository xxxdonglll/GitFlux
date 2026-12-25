//! A failed or interrupted checkpoint must not appear as a recovery group.
//! Keep it outside the numeric namespace until the snapshot is ready.
use super::*;

const PREFIX: &str = "preparing-";
const LEASE: &[u8] = b"gitflux-pull-v1";

pub(super) struct Pending {
    dir: tempfile::TempDir,
    _lease: Lease,
}

struct Lease {
    path: PathBuf,
    _file: fs::File,
}
impl Drop for Lease {
    fn drop(&mut self) {
        if self.path.with_extension("").try_exists().is_ok_and(|v| !v) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Pending {
    pub fn new(root: &Path) -> Result<Self> {
        // Cleanup is best effort. Never guess ownership of older, unmarked backups.
        for entry in fs::read_dir(root)?.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && name.ends_with(".lease")
                && name.starts_with(PREFIX)
            {
                let _ = sweep(root, name);
            }
        }
        let dir = tempfile::Builder::new()
            .prefix(PREFIX)
            .rand_bytes(16)
            .tempdir_in(root)?;
        let path = dir.path().with_extension("lease");
        let mut file = fs::File::create_new(&path)?;
        file.try_lock()?;
        file.write_all(LEASE)?;
        Ok(Self {
            dir,
            _lease: Lease { path, _file: file },
        })
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }
    pub fn publish(self, dst: &Path) -> Result<()> {
        ensure!(!dst.try_exists()?, i18n::ui().invalid_pull_record);
        fs::rename(self.dir.path(), dst)?;
        // The directory now belongs to the recovery journal.
        let _ = self.dir.keep();
        Ok(())
    }
}

fn sweep(root: &Path, name: &str) -> Result<()> {
    let Some(stem) = name.strip_suffix(".lease") else {
        return Ok(());
    };
    if !stem
        .strip_prefix(PREFIX)
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|c| c.is_ascii_alphanumeric()))
    {
        return Ok(());
    }
    let path = safe_path(root, name)?;
    if !path.symlink_metadata()?.is_file() {
        return Ok(());
    }
    let file = fs::File::options().read(true).write(true).open(&path)?;
    if file.try_lock().is_err() || file.metadata()?.len() != LEASE.len() as u64 {
        return Ok(());
    }
    let mut bytes = [0; LEASE.len()];
    std::io::Read::read_exact(&mut &file, &mut bytes)?;
    if bytes != LEASE {
        return Ok(());
    }
    let _lease = Lease { path, _file: file };
    let dir = safe_path(root, stem)?;
    // Only the flat data files produced by this version are eligible. Never
    // descend into a directory or remove an unfamiliar record.
    let mut files = Vec::new();
    for item in fs::read_dir(&dir)? {
        let item = item?;
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!(i18n::ui().invalid_pull_record))?;
        if !(item.file_type()?.is_file()
            && (name == "0.json"
                || name == "record"
                || name.len() == 64 && name.bytes().all(|v| v.is_ascii_hexdigit())
                || name.strip_prefix(".tmp").is_some_and(|suffix| {
                    suffix.len() == 6 && suffix.bytes().all(|v| v.is_ascii_alphanumeric())
                })))
        {
            return Ok(());
        }
        files.push(safe_path(&dir, &name)?);
    }
    for file in files {
        fs::remove_file(file)?;
    }
    fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn sweep_only_owned_abandoned_directories() -> Result<()> {
    let root = tempfile::tempdir()?;
    let live = Pending::new(root.path())?;
    let abandoned = Pending::new(root.path())?;
    let other = Pending::new(root.path())?;
    let unknown = other.dir.keep();
    fs::write(unknown.join("not-a-checkpoint"), "retain")?;
    drop(other._lease);
    let old = abandoned.dir.keep();
    let lease = abandoned._lease.path.clone();
    fs::write(old.join("a".repeat(64)), "scratch")?;
    drop(abandoned._lease);
    let legacy = root.path().join("1234");
    fs::create_dir(&legacy)?;
    let new = Pending::new(root.path())?;
    assert!(live.path().is_dir() && new.path().is_dir());
    assert!(!old.exists() && !lease.exists());
    assert!(legacy.is_dir() && unknown.join("not-a-checkpoint").exists());
    Ok(())
}

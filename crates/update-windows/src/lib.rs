//! Windows distribution layout. Keep the entry point and user data outside
//! immutable version directories. Only the small "current" file is switched.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::Duration,
};
use update_core::{Release, atomic, stable, verify_dir};
#[cfg(windows)]
pub mod setup;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const JOURNAL: &str = ".gitflux-pending";
const READY: &str = ".gitflux-ready";
const FAILED: &str = ".gitflux-failed";

#[derive(Clone, Debug)]
pub struct Install(pub PathBuf);
pub struct Instance {
    pub install: Install,
    _lease: File,
}
impl Instance {
    pub fn alone(&self) -> bool {
        if self._lease.unlock().is_err() {
            return false;
        }
        let only = self._lease.try_lock().is_ok();
        if only {
            let _ = self._lease.unlock();
        }
        self._lease.try_lock_shared().is_ok() && only
    }
}
#[derive(Serialize, Deserialize, Debug)]
struct Journal {
    from: String,
    to: String,
    digest: String,
}

fn regular_dir(p: &Path) -> Result<()> {
    ensure!(
        p.symlink_metadata()?.is_dir(),
        i18n::ui().folder_unavailable
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            p.symlink_metadata()?.file_attributes() & 0x400 == 0,
            i18n::ui().reparse_directories_unsupported
        );
    }
    Ok(())
}
fn wait_lock(file: &File) -> Result<()> {
    for _ in 0..100 {
        if file.try_lock().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!(i18n::ui().close_other_instances)
}
pub fn instance() -> Result<Option<Instance>> {
    let exe = env::current_exe()?;
    let parent = exe.parent().context(i18n::ui().missing_program_directory)?;
    if parent.file_name().is_none_or(|n| n != VERSION)
        || parent
            .parent()
            .and_then(Path::file_name)
            .is_none_or(|n| n != "versions")
    {
        return Ok(None);
    }
    let install = Install(
        parent
            .parent()
            .unwrap()
            .parent()
            .context(i18n::ui().missing_installation_folder)?
            .to_owned(),
    );
    let lease = install.lock_file()?;
    lease
        .try_lock_shared()
        .context(i18n::ui().gitflux_is_updating)?;
    ensure!(
        install.current()? == VERSION,
        i18n::ui().start_gitflux_exe_in_the_installation
    );
    Ok(Some(Instance {
        install,
        _lease: lease,
    }))
}

impl Install {
    pub fn current(&self) -> Result<String> {
        let v = fs::read_to_string(self.0.join("current"))?;
        stable(&v)?;
        Ok(v)
    }
    pub fn lock_file(&self) -> Result<File> {
        let p = self.0.join(".gitflux-lock");
        File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&p)
            .or_else(|_| File::open(p))
            .context(i18n::ui().cannot_access_installation_folder)
    }
    pub fn version_dir(&self, v: &str) -> Result<PathBuf> {
        stable(v)?;
        let versions = self.0.join("versions");
        regular_dir(&versions)?;
        Ok(versions.join(v))
    }
    pub fn blocked(&self, release: &Release) -> bool {
        fs::read_to_string(self.0.join(FAILED)).is_ok_and(|d| d == release.sha256)
    }
    pub fn verify_current(&self) -> Result<()> {
        let current = self.current()?;
        verify_dir(&self.version_dir(&current)?, &current)
            .context(i18n::ui().incomplete_installation)
    }
    pub fn stage(&self, release: &Release, package: File) -> Result<()> {
        ensure!(
            release.newer(&self.current()?)? && !self.blocked(release),
            i18n::ui().target_version_unavailable
        );
        let work = tempfile::tempdir_in(&self.0).context(i18n::ui().installation_unwritable)?;
        update_core::unpack(package, release, work.path())?;
        let dir = self.version_dir(&release.version)?;
        if dir.try_exists()? {
            regular_dir(&dir)?;
            verify_dir(&dir, &release.version)?;
        } else {
            fs::rename(work.path().join("versions").join(&release.version), &dir)?;
        }
        Ok(())
    }
    pub fn handoff(&self, release: &Release) -> Result<()> {
        ensure!(
            self.current()? == VERSION && release.newer(VERSION)? && !self.blocked(release),
            i18n::ui().current_version_changed_check_again
        );
        ensure!(
            !self.0.join(JOURNAL).try_exists()?,
            i18n::ui().previous_upgrade_still_recovering
        );
        let mut probe = tempfile::NamedTempFile::new_in(&self.0)?;
        probe.write_all(b"GitFlux")?;
        Command::new(self.0.join("GitFlux.exe"))
            .current_dir(&self.0)
            .args(["--apply", VERSION, &release.version, &release.sha256])
            .spawn()?;
        Ok(())
    }
    fn launch(&self, v: &str, args: &[std::ffi::OsString], probe: bool) -> Result<Child> {
        let mut cmd = Command::new(self.version_dir(v)?.join("GitFlux.exe"));
        cmd.args(args);
        if probe {
            cmd.env("GITFLUX_UPDATE_PROBE", v);
        }
        Ok(cmd.spawn()?)
    }
    pub fn ready(&self) -> Result<()> {
        if env::var("GITFLUX_UPDATE_PROBE").as_deref() == Ok(VERSION)
            && self.0.join(JOURNAL).is_file()
        {
            atomic(&self.0.join(READY), VERSION.as_bytes())?;
        }
        Ok(())
    }
    fn complete(&self, j: &Journal) -> Result<()> {
        if fs::read_to_string(self.0.join(READY)).is_ok_and(|v| v == j.to)
            && self.current()? == j.to
        {
            #[cfg(windows)]
            setup::refresh_version(&self.0, &j.to)?;
        } else {
            // Record the failed package before attempting the one recovery.
            atomic(&self.0.join(FAILED), j.digest.as_bytes())?;
            let old = self.version_dir(&j.from)?;
            regular_dir(&old)?;
            verify_dir(&old, &j.from).context(i18n::ui().previous_version_invalid_reinstall)?;
            atomic(&self.0.join("current"), j.from.as_bytes())?;
        }
        fs::remove_file(self.0.join(JOURNAL))?;
        let _ = fs::remove_file(self.0.join(READY));
        Ok(())
    }
    pub fn start(&self, args: &[std::ffi::OsString]) -> Result<()> {
        let lock = self.lock_file()?;
        if self.0.join(JOURNAL).try_exists()? {
            lock.try_lock()
                .context(i18n::ui().upgrade_in_progress_try_again_later)?;
            if self.0.join(JOURNAL).try_exists()? {
                let j: Journal = serde_json::from_slice(&fs::read(self.0.join(JOURNAL))?)?;
                stable(&j.to)?;
                stable(&j.from)?;
                let current = self.current()?;
                ensure!(
                    current == j.from || current == j.to,
                    i18n::ui().cannot_verify_upgrade_status
                );
                self.complete(&j)?;
            }
            lock.unlock()?;
        }
        self.launch(&self.current()?, args, false)?;
        Ok(())
    }
    pub fn apply(&self, from: &str, to: &str, digest: &str) -> Result<()> {
        ensure!(
            stable(to)? > stable(from)?
                && digest.len() == 64
                && digest.bytes().all(|c| c.is_ascii_hexdigit()),
            i18n::ui().invalid_update_arguments
        );
        let lock = self.lock_file()?;
        wait_lock(&lock)?;
        ensure!(
            self.current()? == from && !self.0.join(JOURNAL).exists(),
            i18n::ui().installation_state_changed
        );
        let dir = self.version_dir(to)?;
        regular_dir(&dir)?;
        verify_dir(&dir, to)?;
        verify_dir(&self.version_dir(from)?, from)?;
        let j = Journal {
            from: from.into(),
            to: to.into(),
            digest: digest.into(),
        };
        let _ = fs::remove_file(self.0.join(READY));
        ensure!(
            !self.0.join(READY).try_exists()?,
            i18n::ui().cannot_reset_launch_marker
        );
        atomic(&self.0.join(JOURNAL), &serde_json::to_vec(&j)?)?;
        atomic(&self.0.join("current"), to.as_bytes())?;
        lock.unlock()?;
        if let Ok(mut child) = self.launch(to, &[], true) {
            for _ in 0..600 {
                if fs::read_to_string(self.0.join(READY)).is_ok_and(|v| v == to) {
                    return self.complete(&j);
                }
                if child.try_wait()?.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            // A slow but live app must not be overwritten. The next start
            // reconciles the journal once the process has actually exited.
            if child.try_wait()?.is_none() {
                return Ok(());
            }
        }
        wait_lock(&lock)?;
        self.complete(&j)?;
        lock.unlock()?;
        self.launch(&self.current()?, &[], false)?;
        Ok(())
    }
    pub fn session(&self) -> Result<PathBuf> {
        let base = platform::user_data_dir().context(i18n::ui().cannot_locate_profile)?;
        fs::create_dir_all(&base)?;
        let hash = update_core::hash(self.0.to_string_lossy().to_lowercase().as_bytes())?;
        Ok(base.join(format!("update-{}.json", &hash[..16])))
    }
    pub fn save_drafts(&self, drafts: &std::collections::BTreeMap<PathBuf, String>) -> Result<()> {
        atomic(&self.session()?, &serde_json::to_vec(drafts)?)
    }
    pub fn load_drafts(&self) -> Result<std::collections::BTreeMap<PathBuf, String>> {
        let file = self.session()?;
        if !file.try_exists()? {
            return Ok(Default::default());
        }
        Ok(serde_json::from_slice(&fs::read(file)?)?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pointers_cannot_escape() {
        let t = tempfile::tempdir().unwrap();
        let s = Install(t.path().to_owned());
        atomic(&s.0.join("current"), b"../bad").unwrap();
        assert!(s.current().is_err());
        assert!(s.version_dir("../bad").is_err());
    }
    #[test]
    fn lock_is_exclusive_for_handoff() {
        let t = tempfile::tempdir().unwrap();
        let s = Install(t.path().to_owned());
        let a = s.lock_file().unwrap();
        a.try_lock_shared().unwrap();
        let b = s.lock_file().unwrap();
        assert!(b.try_lock().is_err());
        drop(a);
        b.try_lock().unwrap();
    }
}

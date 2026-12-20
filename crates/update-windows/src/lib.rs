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
    ensure!(p.symlink_metadata()?.is_dir(), "目录不可用");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            p.symlink_metadata()?.file_attributes() & 0x400 == 0,
            "不支持重解析目录"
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
    bail!("请关闭该目录中其他 GitFlux 实例后重试")
}
pub fn instance() -> Result<Option<Instance>> {
    let exe = env::current_exe()?;
    let parent = exe.parent().context("无程序目录")?;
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
            .context("无安装目录")?
            .to_owned(),
    );
    let lease = install.lock_file()?;
    lease.try_lock_shared().context("GitFlux 正在更新")?;
    ensure!(
        install.current()? == VERSION,
        "请从安装目录顶层的 GitFlux.exe 启动"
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
            .context("无法访问安装目录")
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
            .context("当前安装不完整，请重新安装后再试")
    }
    pub fn stage(&self, release: &Release, package: File) -> Result<()> {
        ensure!(
            release.newer(&self.current()?)? && !self.blocked(release),
            "目标版本不可用"
        );
        let work = tempfile::tempdir_in(&self.0).context("安装目录不可写或空间不足")?;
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
            "当前版本已变化，请重新检查"
        );
        ensure!(!self.0.join(JOURNAL).try_exists()?, "上次升级仍在恢复中");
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
            verify_dir(&old, &j.from).context("旧版校验失败，请重新安装")?;
            atomic(&self.0.join("current"), j.from.as_bytes())?;
        }
        fs::remove_file(self.0.join(JOURNAL))?;
        let _ = fs::remove_file(self.0.join(READY));
        Ok(())
    }
    pub fn start(&self, args: &[std::ffi::OsString]) -> Result<()> {
        let lock = self.lock_file()?;
        if self.0.join(JOURNAL).try_exists()? {
            lock.try_lock().context("正在升级，请稍候再启动")?;
            if self.0.join(JOURNAL).try_exists()? {
                let j: Journal = serde_json::from_slice(&fs::read(self.0.join(JOURNAL))?)?;
                stable(&j.to)?;
                stable(&j.from)?;
                let current = self.current()?;
                ensure!(current == j.from || current == j.to, "无法确认升级状态");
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
            "更新参数无效"
        );
        let lock = self.lock_file()?;
        wait_lock(&lock)?;
        ensure!(
            self.current()? == from && !self.0.join(JOURNAL).exists(),
            "安装状态已改变"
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
        ensure!(!self.0.join(READY).try_exists()?, "无法重置启动标记");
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
        let base = env::var_os("GITFLUX_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("GitFlux")))
            .context("无法定位用户配置")?;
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

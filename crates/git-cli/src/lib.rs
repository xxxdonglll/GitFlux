//! Run Git without a shell or console window. Mutations are never retried automatically.
use anyhow::{Context, Result, bail, ensure};
use git_model::RepoConfig;
use std::{
    ffi::OsStr,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
mod config;
pub use config::{Identity, Scope};
mod ignore;
mod launch;
pub use launch::MissingGit;
mod pull;
mod rebase;
mod resolve;
mod rewrite;
mod selection;
mod sync;
mod transport;
mod undo;
mod workflows;
mod write;
pub use sync::{Divergence, SyncOutcome, SyncPlan};
pub use transport::{Progress, Transfer};
pub use workflows::WorkflowPlan;
pub use write::hunk_patch;

#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);
impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release)
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
#[derive(Debug, Clone)]
pub struct Git {
    config: RepoConfig,
    reader: PathBuf,
    git_dir: PathBuf,
    common_dir: PathBuf,
}

fn read_capped(reader: impl Read, cap: usize) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(cap as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}
fn safe_error(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let lower = s.to_ascii_lowercase();
    if s.contains("://")
        || [
            "authorization:",
            "password=",
            "token=",
            "bearer ",
            "ghp_",
            "github_pat_",
        ]
        .iter()
        .any(|k| lower.contains(k))
    {
        return "Git 操作失败，请检查远端地址、权限和凭据。".into();
    }
    s.trim().chars().take(1600).collect()
}
pub fn validate_ref(s: &str) -> Result<()> {
    ensure!(
        !s.trim().is_empty() && !s.starts_with('-') && !s.contains(['\r', '\n', '\0']),
        "请输入有效的分支、标签或提交 ID"
    );
    Ok(())
}
pub fn validate_url(url: &str) -> Result<()> {
    ensure!(
        !url.trim().is_empty()
            && !url.starts_with('-')
            && !url.contains(['\r', '\n', '\0'])
            && !url.contains("::")
            && !url.contains(['?', '#'])
            && !url.chars().any(char::is_control),
        "无效或不受支持的远端地址"
    );
    if let Some((scheme, rest)) = url.split_once("://") {
        ensure!(
            matches!(scheme, "https" | "http" | "ssh" | "git" | "file"),
            "不支持此协议"
        );
        let authority = rest.split('/').next().unwrap_or_default();
        if scheme != "file" {
            ensure!(
                !authority.is_empty() && !authority.contains([' ', '\\']),
                "请输入有效的主机地址"
            );
        }
        if let Some((user, host)) = authority.rsplit_once('@') {
            ensure!(
                scheme == "ssh"
                    && !user.is_empty()
                    && !host.is_empty()
                    && !user.contains([':', '@', '%']),
                "请通过系统凭据管理器登录，地址中不能含密码或令牌"
            );
        }
    }
    Ok(())
}
/// Avoid the wrapper process for built-in reads in the standard Git for Windows layout.
fn read_executable(exe: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("ProgramFiles") {
        let root = PathBuf::from(root).join("Git");
        let direct = root.join("mingw64/bin/git.exe");
        if exe == root.join("cmd/git.exe") && direct.is_file() {
            return direct;
        }
    }
    exe.to_owned()
}
impl Git {
    pub fn new(dir: impl Into<PathBuf>, executable: impl Into<PathBuf>) -> Self {
        let path = dir.into();
        let executable = executable.into();
        let git_dir = path.join(".git");
        Self {
            common_dir: git_dir.clone(),
            reader: read_executable(&executable),
            git_dir,
            config: RepoConfig { path, executable },
        }
    }
    pub fn dir(&self) -> &Path {
        &self.config.path
    }
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }
    pub fn common_dir(&self) -> &Path {
        &self.common_dir
    }
    pub fn open(dir: &Path, exe: &Path) -> Result<Self> {
        ensure!(dir.is_dir(), "请选择已有的本地仓库目录");
        let mut g = Self::new(dir, exe);
        let paths = g.text(&[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--absolute-git-dir",
            "--git-common-dir",
        ])?;
        let mut lines = paths.lines();
        g.config.path = PathBuf::from(lines.next().context("找不到工作区")?);
        g.git_dir = PathBuf::from(lines.next().context("找不到 Git 目录")?);
        g.common_dir = PathBuf::from(lines.next().context("找不到共享 Git 目录")?);
        ensure!(
            lines.next().is_none()
                && g.config.path.is_absolute()
                && g.git_dir.is_absolute()
                && g.common_dir.is_absolute(),
            "无法解析 Git 目录"
        );
        Ok(g)
    }
    pub fn create(dir: &Path, exe: &Path, remote: Option<&str>) -> Result<Self> {
        Self::create_with_transfer(dir, exe, remote, &Transfer::default())
    }
    pub fn create_with_transfer(
        dir: &Path,
        exe: &Path,
        remote: Option<&str>,
        transfer: &Transfer,
    ) -> Result<Self> {
        ensure!(
            !dir.exists() || (dir.is_dir() && dir.read_dir()?.next().is_none()),
            "目标目录必须为空"
        );
        let parent = dir
            .parent()
            .filter(|d| d.is_dir())
            .context("请先选择存在的上级目录")?;
        let target = dir.to_str().context("无效的目标路径")?;
        let git = Self::new(parent, exe);
        if let Some(url) = remote {
            validate_url(url)?;
            git.transmit(
                &["clone", "--progress", "--", url, target],
                transfer,
                "克隆仓库",
            )?;
        } else {
            git.write(&["init", "-b", "main", "--", target], None)?;
        }
        Self::open(dir, exe)
    }
    fn command(&self, read: bool, op: &str) -> Command {
        let fast = read
            && matches!(
                op,
                "rev-parse"
                    | "log"
                    | "status"
                    | "diff"
                    | "show"
                    | "blame"
                    | "for-each-ref"
                    | "remote"
                    | "stash"
                    | "symbolic-ref"
                    | "config"
                    | "check-ref-format"
                    | "ls-files"
                    | "cat-file"
                    | "rev-list"
            );
        let mut c = Command::new(if fast {
            &self.reader
        } else {
            &self.config.executable
        });
        c.current_dir(self.dir())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .env("GIT_MERGE_AUTOEDIT", "no")
            .env("GIT_PAGER", "cat")
            .env("LC_ALL", "C");
        for key in [
            "GIT_DIR",
            "GIT_INDEX_FILE",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_PREFIX",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
            "GIT_LITERAL_PATHSPECS",
            "GIT_GLOB_PATHSPECS",
            "GIT_NOGLOB_PATHSPECS",
            "GIT_ICASE_PATHSPECS",
        ] {
            c.env_remove(key);
        }
        c.args([
            "--no-pager",
            "-c",
            "core.quotepath=false",
            "-c",
            "color.ui=false",
            "-c",
            "log.showSignature=false",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "i18n.logOutputEncoding=UTF-8",
        ]);
        if matches!(op, "diff" | "show") {
            c.args(["-c", "core.bigFileThreshold=8m"]);
        }
        if read {
            c.env("GIT_OPTIONAL_LOCKS", "0").args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "diff.suppressBlankEmpty=false",
            ]);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // The built-in read commands only use pipes. DETACHED_PROCESS also
            // avoids provisioning an invisible console on each short-lived read.
            use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};
            c.creation_flags(if fast {
                DETACHED_PROCESS
            } else {
                CREATE_NO_WINDOW
            });
        }
        c
    }
    pub fn query(&self, args: &[&str], cancel: &Cancel, cap: usize) -> Result<Vec<u8>> {
        self.run(args, None, Some(cancel), cap)
    }
    pub fn text(&self, args: &[&str]) -> Result<String> {
        Ok(String::from_utf8(self.query(
            args,
            &Cancel::default(),
            8 * 1024 * 1024,
        )?)?)
    }
    fn write(&self, args: &[&str], data: Option<&[u8]>) -> Result<String> {
        let out = self.run(args, data, None, 8 * 1024 * 1024)?;
        Ok(safe_error(&out))
    }
    fn run(
        &self,
        args: &[&str],
        data: Option<&[u8]>,
        cancel: Option<&Cancel>,
        cap: usize,
    ) -> Result<Vec<u8>> {
        self.run_with_env(args, data, cancel, cap, &[])
    }
    fn run_with_env(
        &self,
        args: &[&str],
        data: Option<&[u8]>,
        cancel: Option<&Cancel>,
        cap: usize,
        env: &[(&str, &str)],
    ) -> Result<Vec<u8>> {
        ensure!(!cancel.is_some_and(Cancel::cancelled), "读取已取消");
        let mut command = self.command(cancel.is_some(), args[0]);
        command.envs(env.iter().copied());
        // Restrict literal matching to commands receiving our pathspecs. A blanket
        // override breaks the internal cleanup performed by "stash push -u".
        if matches!(
            args.first(),
            Some(
                &("add"
                    | "reset"
                    | "diff"
                    | "show"
                    | "log"
                    | "blame"
                    | "restore"
                    | "ls-files"
                    | "status"
                    | "checkout"
                    | "rm")
            )
        ) {
            command.env("GIT_LITERAL_PATHSPECS", "1");
        }
        // A literal path query already has a bounded candidate set. Parallel
        // preloading competes with the native walk and scans the full index.
        if cfg!(windows)
            && cancel.is_some()
            && args.first() == Some(&"status")
            && args.contains(&"--")
        {
            command.args(["-c", "core.preloadindex=false", "-c", "index.threads=4"]);
        }
        command
            .args(args.iter().map(OsStr::new))
            .stdin(if data.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = launch::spawn(&mut command, "无法运行 Git，请检查 Git 路径与仓库目录")?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let read = thread::spawn(move || read_capped(stdout, cap));
        let err = thread::spawn(move || read_capped(stderr, 512 * 1024));
        let sent = if let Some(input) = data {
            child.stdin.take().unwrap().write_all(input)
        } else {
            Ok(())
        };
        let status = if let Some(token) = cancel {
            loop {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                if token.cancelled() {
                    let _ = child.kill();
                    let _ = child.wait();
                    bail!("读取已取消")
                }
                wait_for_read(&child)?;
            }
        } else {
            child.wait()?
        };
        let out = read
            .join()
            .map_err(|_| anyhow::anyhow!("读取 Git 输出失败"))??;
        let diag = err
            .join()
            .map_err(|_| anyhow::anyhow!("读取 Git 错误失败"))??;
        ensure!(
            out.len() <= cap,
            "结果过大，已停止加载。请使用更小的范围或外部工具查看"
        );
        let conflict = (args.contains(&"--no-index") || matches!(args[0], "merge-tree" | "grep"))
            && status.code() == Some(1);
        if !status.success() && !conflict {
            let msg = safe_error(if diag.is_empty() { &out } else { &diag });
            bail!(
                "git {} 失败 · {}",
                args[0],
                if msg.is_empty() {
                    status.to_string()
                } else {
                    msg
                }
            );
        }
        sent?;
        Ok(out)
    }
}

// Windows timers can round a 2 ms sleep up to a full scheduler tick. Wait on
// the actual process so short reads wake immediately, even on an idle desktop.
#[cfg(windows)]
fn wait_for_read(child: &std::process::Child) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::WAIT_FAILED, System::Threading::WaitForSingleObject};
    // SAFETY: the borrowed Child owns the live handle for the duration of this call.
    if unsafe { WaitForSingleObject(child.as_raw_handle(), 8) } == WAIT_FAILED {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn wait_for_read(_: &std::process::Child) -> std::io::Result<()> {
    thread::sleep(std::time::Duration::from_millis(2));
    Ok(())
}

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
mod credentials;
pub use credentials::CredentialTarget;
mod limits;
pub use config::{Identity, Scope};
mod ignore;
mod launch;
pub use launch::MissingGit;
mod pull;
mod rebase;
mod recovery;
mod resolve;
mod rewrite;
mod selection;
mod submodules;
pub use submodules::Submodule;
mod sync;
mod transport;
mod undo;
mod workflows;
mod write;
pub use sync::{
    Divergence, LoginReason, PushNotSent, ResumeSync, SyncLogin, SyncOutcome, SyncPlan,
};
pub use transport::{Progress, Transfer};
pub use undo::history_backup_id;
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
    reset_no_refresh: Arc<std::sync::OnceLock<bool>>,
}

#[derive(Debug)]
pub struct OutputTooLarge;

impl std::fmt::Display for OutputTooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(i18n::ui().result_too_large)
    }
}
impl std::error::Error for OutputTooLarge {}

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
        return i18n::ui().git_operation_error.into();
    }
    s.trim().chars().take(1600).collect()
}
pub fn validate_ref(s: &str) -> Result<()> {
    ensure!(
        !s.trim().is_empty() && !s.starts_with('-') && !s.contains(['\r', '\n', '\0']),
        i18n::ui().enter_a_valid_branch_tag_or_commit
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
        i18n::ui().invalid_or_unsupported_remote_url
    );
    if let Some((scheme, rest)) = url.split_once("://") {
        ensure!(
            matches!(scheme, "https" | "http" | "ssh" | "git" | "file"),
            i18n::ui().unsupported_protocol
        );
        let authority = rest.split('/').next().unwrap_or_default();
        if scheme != "file" {
            ensure!(
                !authority.is_empty() && !authority.contains([' ', '\\']),
                i18n::ui().enter_a_valid_host
            );
        }
        if let Some((user, host)) = authority.rsplit_once('@') {
            ensure!(
                scheme == "ssh"
                    && !user.is_empty()
                    && !host.is_empty()
                    && !user.contains([':', '@', '%']),
                i18n::ui().remote_credentials_warning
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
            reset_no_refresh: Arc::default(),
            reader: read_executable(&executable),
            git_dir,
            config: RepoConfig { path, executable },
        }
    }
    /// Independent Git metadata for a local rehearsal. Only existing objects
    /// are borrowed. In particular, no worktree registration, hooks or remote.
    pub fn rehearsal(&self, dir: &Path) -> Result<Self> {
        let g = Self::new(dir, &self.config.executable);
        let format = self.text(&["rev-parse", "--show-object-format"])?;
        ensure!(
            matches!(format.trim(), "sha1" | "sha256"),
            i18n::ui().invalid_object_list
        );
        g.write(
            &[
                "init",
                "--template=",
                "-b",
                "preview",
                &format!("--object-format={}", format.trim()),
            ],
            None,
        )?;
        let objects = self.common_dir().join("objects");
        let name = objects.to_str().context(i18n::ui().invalid_destination)?;
        ensure!(!name.contains(['\n', '\r']), i18n::ui().invalid_destination);
        std::fs::create_dir_all(g.git_dir().join("objects/info"))?;
        std::fs::write(
            g.git_dir().join("objects/info/alternates"),
            format!("{name}\n"),
        )?;
        let hooks = g.git_dir().join("disabled-hooks");
        g.write(
            &[
                "config",
                "core.hooksPath",
                hooks.to_str().context(i18n::ui().invalid_destination)?,
            ],
            None,
        )?;
        for (key, val) in [
            // Replays must never materialize a live link into the source or outside the copy.
            ("core.symlinks", "false"),
            ("commit.gpgSign", "false"),
            ("rerere.enabled", "false"),
            ("gc.auto", "0"),
            ("maintenance.auto", "false"),
            ("core.fsmonitor", "false"),
        ] {
            g.write(&["config", key, val], None)?;
        }
        for key in [
            "user.name",
            "user.email",
            "core.autocrlf",
            "core.eol",
            "core.filemode",
            "merge.conflictStyle",
            "core.ignorecase",
        ] {
            if let Ok(value) = self.text(&["config", "--get", key]) {
                g.write(&["config", key, value.trim_end()], None)?;
            }
        }
        // Preserve packed refs too, without copying config, credentials or .git links.
        let refs = self.query(
            &[
                "for-each-ref",
                "--format=%(objectname) %(refname)",
                "refs/heads",
                "refs/gitflux/pull",
            ],
            &Cancel::default(),
            16 * 1024 * 1024,
        )?;
        std::fs::write(g.git_dir().join("packed-refs"), refs)?;
        Ok(g)
    }
    pub fn executable(&self) -> &Path {
        &self.config.executable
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
        ensure!(dir.is_dir(), i18n::ui().choose_an_existing_local_repository);
        let mut g = Self::new(dir, exe);
        let paths = g.text(&[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--absolute-git-dir",
            "--git-common-dir",
        ])?;
        let mut lines = paths.lines();
        g.config.path = PathBuf::from(lines.next().context(i18n::ui().working_tree_not_found)?);
        g.git_dir = PathBuf::from(lines.next().context(i18n::ui().git_directory_not_found)?);
        g.common_dir = PathBuf::from(
            lines
                .next()
                .context(i18n::ui().shared_git_directory_not_found)?,
        );
        ensure!(
            lines.next().is_none()
                && g.config.path.is_absolute()
                && g.git_dir.is_absolute()
                && g.common_dir.is_absolute(),
            i18n::ui().cannot_resolve_git_directory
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
            i18n::ui().destination_must_be_empty
        );
        let parent = dir
            .parent()
            .filter(|d| d.is_dir())
            .context(i18n::ui().select_an_existing_parent_folder)?;
        let target = dir.to_str().context(i18n::ui().invalid_destination)?;
        let git = Self::new(parent, exe);
        if let Some(url) = remote {
            validate_url(url)?;
            git.transmit(
                &["clone", "--progress", "--", url, target],
                transfer,
                i18n::ui().clone_repository,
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
            limits::COMMAND_OUTPUT,
        )?)?)
    }
    fn write(&self, args: &[&str], data: Option<&[u8]>) -> Result<String> {
        let out = self.run(args, data, None, limits::COMMAND_OUTPUT)?;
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
        let mut command = self.command(cancel.is_some(), args[0]);
        if matches!(args[0], "diff" | "show") {
            command.args(["-c", "core.bigFileThreshold=8m"]);
        }
        command.envs(env.iter().copied());
        Self::run_reader(command, args, data, cancel, move |stdout| {
            let out = read_capped(stdout, cap)?;
            ensure!(out.len() <= cap, OutputTooLarge);
            Ok((out, ()))
        })
        .map(|(bytes, _)| bytes)
    }
    // Streaming consumers use the same restricted process, cancellation and error handling.
    fn run_reader<T: Send + 'static>(
        mut command: Command,
        args: &[&str],
        data: Option<&[u8]>,
        cancel: Option<&Cancel>,
        consume: impl FnOnce(std::process::ChildStdout) -> Result<(Vec<u8>, T)> + Send + 'static,
    ) -> Result<(Vec<u8>, T)> {
        ensure!(
            !cancel.is_some_and(Cancel::cancelled),
            i18n::ui().read_canceled
        );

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
        let mut child = launch::spawn(&mut command, i18n::ui().git_launch_error)?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let read = thread::spawn(move || consume(stdout));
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
                    bail!(i18n::ui().read_canceled)
                }
                wait_for_read(&child)?;
            }
        } else {
            child.wait()?
        };
        let (out, value) = read
            .join()
            .map_err(|_| anyhow::anyhow!(i18n::ui().cannot_read_git_output))??;
        let diag = err
            .join()
            .map_err(|_| anyhow::anyhow!(i18n::ui().cannot_read_git_errors))??;
        let conflict = (args.contains(&"--no-index") || matches!(args[0], "merge-tree" | "grep"))
            && status.code() == Some(1);
        if !status.success() && !conflict {
            let msg = safe_error(if diag.is_empty() { &out } else { &diag });
            bail!(i18n::fmt!(
                git_failed,
                args[0],
                if msg.is_empty() {
                    status.to_string()
                } else {
                    msg
                }
            ));
        }
        sent?;
        Ok((out, value))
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

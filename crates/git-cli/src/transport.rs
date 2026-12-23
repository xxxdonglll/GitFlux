//! Only accept known progress stages and numbers. Never forward raw remote messages.
use super::{Cancel, Git, wait_for_read};
use anyhow::{Result, bail, ensure};
use std::{
    fmt,
    io::Read,
    process::Stdio,
    sync::{Arc, Mutex},
    thread,
};

/// Only Git's own diagnostics can request a login. A URL, progress line or
/// free-form server message may contain numbers such as 401 or 403.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Issue {
    MissingLogin,
    InvalidLogin,
    Forbidden,
    Other(&'static str),
}
impl Issue {
    fn priority(self) -> u8 {
        match self {
            Self::Forbidden => 3,
            Self::MissingLogin | Self::InvalidLogin => 2,
            Self::Other(_) => 1,
        }
    }
    fn combine(self, next: Self) -> Self {
        if next.priority() > self.priority() {
            next
        } else {
            self
        }
    }
}
impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MissingLogin | Self::InvalidLogin => i18n::ui().git_auth_failed,
            Self::Forbidden => i18n::ui().git_access_denied,
            Self::Other(message) => message,
        })
    }
}
impl std::error::Error for Issue {}

fn http_issue(line: &str) -> Option<Issue> {
    let msg = line
        .strip_prefix("fatal: ")
        .or_else(|| line.strip_prefix("error: "))?;
    if msg.starts_with("could not read username for ")
        || msg.starts_with("could not read password for ")
        || msg.starts_with("could not get a username from the user")
        || msg.starts_with("could not get a password from the user")
        // Git for Windows with credential.interactive=false.
        || matches!(msg, "unable to get password from user" | "unable to get username from user")
    {
        return Some(Issue::MissingLogin);
    }
    if msg.starts_with("authentication failed for ")
        || msg == "authentication failed"
        || msg == "authentication required"
    {
        return Some(Issue::InvalidLogin);
    }
    let status = if let Some(rpc) = msg.strip_prefix("rpc failed; http ") {
        rpc.split_whitespace().next()?
    } else {
        let detail = msg
            .strip_prefix("unable to access '")
            .and_then(|s| s.rsplit_once("': "))
            .map_or(msg, |(_, detail)| detail);
        detail.strip_prefix("the requested url returned error: ")?
    };
    match status {
        "401" => Some(Issue::InvalidLogin),
        "403" => Some(Issue::Forbidden),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: &'static str,
    pub percent: Option<u8>,
    pub cancellable: bool,
    pub cancelled: bool,
    pub preparing_pull: bool,
    /// Snapshot paths examined, including deletions. Not a count of files copied.
    pub files: Option<(usize, usize)>,
    pub bytes_read: u64,
    pub elapsed_secs: u64,
}
impl Default for Progress {
    fn default() -> Self {
        Self {
            stage: i18n::ui().connecting_to_remote,
            percent: None,
            cancellable: true,
            cancelled: false,
            preparing_pull: false,
            files: None,
            bytes_read: 0,
            elapsed_secs: 0,
        }
    }
}

#[derive(Clone)]
pub struct Transfer {
    state: Arc<Mutex<Progress>>,
    stop: Cancel,
    started: std::time::Instant,
    background: bool,
}
impl Default for Transfer {
    fn default() -> Self {
        Self {
            state: Default::default(),
            stop: Cancel::default(),
            started: std::time::Instant::now(),
            background: false,
        }
    }
}
impl Transfer {
    pub fn background() -> Self {
        Self {
            background: true,
            ..Self::default()
        }
    }
    pub(super) fn is_background(&self) -> bool {
        self.background
    }
    pub fn progress(&self) -> Progress {
        let mut p = *self.state.lock().unwrap();
        p.elapsed_secs = self.started.elapsed().as_secs();
        p
    }
    pub fn cancel(&self) {
        let mut state = self.state.lock().unwrap();
        if state.cancellable {
            state.cancelled = true;
            self.stop.cancel();
        }
    }
    pub fn check_pull(&self) -> Result<()> {
        ensure!(!self.stop.cancelled(), i18n::ui().pull_stopped_before_merge);
        Ok(())
    }
    pub fn prepare_pull(&self) -> Result<()> {
        self.begin(i18n::ui().pull_checking_changes)?;
        self.state.lock().unwrap().preparing_pull = true;
        Ok(())
    }
    /// Share the cancellation token with read-only Git enumeration without
    /// exposing a way to cancel an already sealed operation.
    pub fn query(&self, git: &Git, args: &[&str], cap: usize) -> Result<Vec<u8>> {
        let output = git.query(args, &self.stop, cap);
        self.check_pull()?;
        output
    }
    pub fn start_snapshot(&self, total: usize) -> Result<()> {
        self.begin(i18n::ui().pull_saving_files)?;
        let mut state = self.state.lock().unwrap();
        state.files = Some((0, total));
        state.bytes_read = 0;
        Ok(())
    }
    pub fn snapshot_progress(&self, paths: usize, bytes: u64) {
        let mut state = self.state.lock().unwrap();
        if let Some((done, total)) = state.files {
            let done = done.saturating_add(paths).min(total);
            state.files = Some((done, total));
            state.bytes_read = state.bytes_read.saturating_add(bytes);
            state.percent = done.saturating_mul(100).checked_div(total).map(|n| n as u8);
        }
    }
    pub fn begin(&self, stage: &'static str) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        ensure!(!state.cancelled, i18n::ui().transfer_canceled);
        state.stage = stage;
        state.percent = None;
        state.files = None;
        Ok(())
    }
    pub(crate) fn integrating(&self) -> Result<()> {
        self.seal(i18n::ui().updating_working_tree)
    }
    // One gate shared with cancel(). If cancellation wins, the caller must not
    // publish any recovery references, clean local files or advance HEAD.
    pub fn seal(&self, stage: &'static str) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        ensure!(!state.cancelled, i18n::ui().pull_stopped_before_merge);
        state.stage = stage;
        state.files = None;
        state.percent = None;
        state.preparing_pull = false;
        state.cancellable = false;
        Ok(())
    }
    fn line(&self, raw: &[u8]) -> Option<Issue> {
        let line = String::from_utf8_lossy(raw);
        let progress = line
            .trim_start()
            .strip_prefix("remote: ")
            .unwrap_or(line.trim_start());
        for (label, stage) in [
            ("Enumerating objects:", i18n::ui().enumerating_objects),
            ("Counting objects:", i18n::ui().counting_objects),
            ("Compressing objects:", i18n::ui().compressing_objects),
            ("Writing objects:", i18n::ui().sending_objects),
            ("Receiving objects:", i18n::ui().receiving_objects),
            ("Resolving deltas:", i18n::ui().resolving_deltas),
            ("Updating files:", i18n::ui().updating_files),
            ("Checking out files:", i18n::ui().checking_out_files),
        ] {
            if let Some(tail) = progress.strip_prefix(label) {
                let percent = tail
                    .trim_start()
                    .split_once('%')
                    .and_then(|(v, _)| v.parse::<u8>().ok())
                    .filter(|v| *v <= 100);
                let mut state = self.state.lock().unwrap();
                state.stage = stage;
                state.percent = percent;
                return None;
            }
        }
        let s = line.to_ascii_lowercase();
        if let Some(kind) = http_issue(s.trim()) {
            return Some(kind);
        }
        let has = |terms: &[&str]| terms.iter().any(|t| s.contains(t));
        let message = if has(&[
            "stale info",
            "non-fast-forward",
            "fetch first",
            "[rejected]",
            "remote rejected",
            "would clobber",
        ]) {
            Some(i18n::ui().push_rejected)
        } else if has(&[
            "host key verification failed",
            "remote host identification has changed",
        ]) {
            Some(i18n::ui().ssh_host_verification_failed)
        } else if has(&[
            "publickey",
            "permission denied (",
            "no supported authentication",
        ]) {
            Some(i18n::ui().ssh_auth_failed)
        } else if has(&[
            "authentication failed",
            "could not read username",
            "could not read password",
            "terminal prompts disabled",
            "access denied",
            "permission denied",
            "authentication required",
        ]) {
            Some(i18n::ui().git_auth_failed)
        } else if has(&["certificate", "ssl problem", "tls handshake"]) {
            Some(i18n::ui().certificate_error)
        } else if has(&[
            "could not resolve",
            "unable to access",
            "connection",
            "timed out",
            "early eof",
            "unexpected disconnect",
            "could not connect",
            "rpc failed",
        ]) {
            Some(i18n::ui().network_error_check_url_network_and_proxy)
        } else if has(&[
            "does not appear to be a git repository",
            "repository not found",
            "couldn't find remote ref",
        ]) {
            Some(i18n::ui().remote_repository_or_ref_missing_check_url)
        } else {
            None
        };
        message.map(Issue::Other)
    }
    fn consume(&self, mut r: impl Read) -> std::io::Result<Option<Issue>> {
        let mut buf = [0; 8192];
        let mut line = Vec::with_capacity(256);
        let mut issue = None;
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                return Ok(issue
                    .into_iter()
                    .chain(self.line(&line))
                    .reduce(Issue::combine));
            }
            for &b in &buf[..n] {
                if matches!(b, b'\r' | b'\n') {
                    if !line.is_empty() {
                        if let Some(diagnostic) = self.line(&line) {
                            issue = Some(issue.map_or(diagnostic, |old| old.combine(diagnostic)));
                        }
                        line.clear();
                    }
                } else if line.len() < 4096 {
                    line.push(b)
                }
            }
        }
    }
}

impl Git {
    pub(super) fn transmit(
        &self,
        args: &[&str],
        task: &Transfer,
        stage: &'static str,
    ) -> Result<Vec<u8>> {
        task.begin(stage)?;
        let mut command = self.command(false, args[0]);
        if task.background {
            command
                .args(["-c", "credential.interactive=false", "-c", "core.askPass="])
                .env("GCM_INTERACTIVE", "Never")
                .env("SSH_ASKPASS_REQUIRE", "never")
                .env_remove("GIT_ASKPASS");
        }
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = super::launch::spawn(&mut command, i18n::ui().cannot_start_git_transfer)?;
        #[cfg(windows)]
        let job = job::Group::attach(&child);
        let stdout = child.stdout.take().unwrap();
        let mut input = child.stderr.take().unwrap();
        let listener = task.clone();
        let errors = thread::spawn(move || listener.consume(&mut input));
        let inspect = args[0] == "ls-remote";
        let cap = if inspect && args.contains(&"refs/heads/*") {
            16 * 1024 * 1024
        } else {
            4096
        };
        let output = thread::spawn(move || -> std::io::Result<_> {
            let mut src = stdout;
            let data = if inspect {
                super::read_capped(src.by_ref(), cap)?
            } else {
                Vec::new()
            };
            std::io::copy(&mut src, &mut std::io::sink())?;
            Ok(data)
        });
        let status = loop {
            if let Some(exit) = child.try_wait()? {
                break exit;
            }
            if task.progress().cancelled {
                #[cfg(windows)]
                if let Some(job) = job {
                    job.terminate()
                }
                #[cfg(unix)]
                // SAFETY: this child leads its own process group and has not been reaped.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                if args[0] == "clone" {
                    bail!(i18n::ui().clone_canceled)
                }
                bail!(i18n::ui().transfer_canceled_check_repository_status)
            }
            wait_for_read(&child)?;
        };
        let diag = errors
            .join()
            .map_err(|_| anyhow::anyhow!(i18n::ui().cannot_read_transfer_status))??;
        let data = output
            .join()
            .map_err(|_| anyhow::anyhow!(i18n::ui().cannot_read_transfer_result))??;
        if !status.success() {
            return Err(diag
                .unwrap_or(Issue::Other(i18n::ui().transfer_failed))
                .into());
        }
        ensure!(data.len() <= cap, i18n::ui().remote_ref_result_too_long);
        Ok(data)
    }
}

#[cfg(windows)]
mod job {
    use std::{os::windows::io::AsRawHandle, process::Child};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject},
    };
    pub struct Group(HANDLE);
    impl Group {
        pub fn attach(child: &Child) -> Option<Self> {
            // SAFETY: Windows owns the group and the child handle remains borrowed.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let group = Self(handle);
                (AssignProcessToJobObject(handle, child.as_raw_handle()) != 0).then_some(group)
            }
        }
        pub fn terminate(&self) {
            // SAFETY: only this transfer's Git and descendants belong to the job.
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }
    impl Drop for Group {
        fn drop(&mut self) {
            // SAFETY: Group owns exactly one job handle.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_requires_a_git_diagnostic_and_explicit_forbidden_wins() {
        let issue = |message: &str| Transfer::default().consume(message.as_bytes()).unwrap();
        for msg in [
            "fatal: could not read Username for 'https://git.invalid': terminal prompts disabled",
            "fatal: could not read Password for 'https://account@git.invalid': terminal prompts disabled",
            "fatal: could not get a username from the user",
            "fatal: unable to get password from user",
        ] {
            assert_eq!(issue(msg), Some(Issue::MissingLogin));
        }
        for msg in [
            "remote: HTTP Basic: Access denied\r\nfatal: Authentication failed for 'https://git.invalid/repo/'",
            "fatal: unable to access 'https://git.invalid/': The requested URL returned error: 401",
            "error: RPC failed; HTTP 401 curl 22",
        ] {
            assert_eq!(issue(msg), Some(Issue::InvalidLogin));
        }
        let forbidden =
            "fatal: unable to access 'https://git.invalid/': The requested URL returned error: 403";
        let rejected = "fatal: Authentication failed";
        for msg in [
            format!("{forbidden}\r{rejected}"),
            format!("{rejected}\n{forbidden}"),
        ] {
            assert_eq!(issue(&msg), Some(Issue::Forbidden));
        }
        for msg in [
            "remote: fatal: Authentication failed",
            "remote: Access denied",
            "fatal: unable to access 'https://git.invalid:4010/403.git': Failed to connect",
            "fatal: unable to access 'https://git.invalid/401.git': SSL certificate problem",
            "fatal: unable to access 'https://git.invalid/': The requested URL returned error: 404",
            "Permission denied (publickey).",
        ] {
            assert!(matches!(issue(msg), None | Some(Issue::Other(_))));
        }
    }

    #[test]
    fn progress_accepts_cr_lf_but_never_echoes_servers() {
        let t = Transfer::default();
        let result=t.consume(&b"remote: Counting objects:  72% (36/50)\rReceiving objects:  93% (93/100)\r\nfatal: Authentication failed for https://id:secret@host/repo\n"[..]).unwrap().unwrap();
        assert_eq!(result, Issue::InvalidLogin);
        assert!(
            result.to_string().contains("凭据管理器") && !result.to_string().contains("secret")
        );
        assert_eq!(t.progress().percent, Some(93));
        assert_eq!(t.progress().stage, "接收对象");
        assert!(
            t.line(b"Permission denied (publickey).")
                .unwrap()
                .to_string()
                .contains("SSH")
        );
        assert!(
            t.line(b"Host key verification failed.")
                .unwrap()
                .to_string()
                .contains("指纹")
        );
        assert!(
            t.line(b"fatal: unable to access https://x/?token=secret")
                .unwrap()
                .to_string()
                .contains("网络")
        );
        t.integrating().unwrap();
        t.cancel();
        assert!(!t.progress().cancelled);
    }
}

#[test]
fn cancellation_and_publication_are_mutually_exclusive() {
    for _ in 0..32 {
        let task = Transfer::default();
        task.start_snapshot(3).unwrap();
        task.snapshot_progress(1, 1234);
        let p = task.progress();
        assert_eq!(p.files, Some((1, 3)));
        assert_eq!(p.percent, Some(33));
        assert_eq!(p.bytes_read, 1234);
        let gate = std::sync::Barrier::new(2);
        let published = std::thread::scope(|scope| {
            scope.spawn(|| {
                gate.wait();
                task.cancel();
            });
            gate.wait();
            task.seal(i18n::ui().pull_sealing).is_ok()
        });
        assert_ne!(published, task.progress().cancelled);
        assert_eq!(published, task.check_pull().is_ok());
        if published {
            assert_eq!(task.progress().files, None);
        }
    }
}

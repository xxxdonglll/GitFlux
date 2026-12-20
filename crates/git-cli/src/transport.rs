//! Only accept known progress stages and numbers. Never forward raw remote messages.
use super::{Git, wait_for_read};
use anyhow::{Result, bail, ensure};
use std::{
    io::Read,
    process::Stdio,
    sync::{Arc, Mutex},
    thread,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: &'static str,
    pub percent: Option<u8>,
    pub cancellable: bool,
    pub cancelled: bool,
}
impl Default for Progress {
    fn default() -> Self {
        Self {
            stage: "正在连接远端",
            percent: None,
            cancellable: true,
            cancelled: false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Transfer(Arc<Mutex<Progress>>, bool);
impl Transfer {
    pub fn background() -> Self {
        Self(Default::default(), true)
    }
    pub fn progress(&self) -> Progress {
        *self.0.lock().unwrap()
    }
    pub fn cancel(&self) {
        let mut state = self.0.lock().unwrap();
        if state.cancellable {
            state.cancelled = true;
        }
    }
    pub(crate) fn begin(&self, stage: &'static str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        ensure!(!state.cancelled, "已取消传输");
        state.stage = stage;
        state.percent = None;
        Ok(())
    }
    // Cancellation is safe until Git starts changing the working tree.
    pub(crate) fn integrating(&self) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        ensure!(!state.cancelled, "已停止拉取，尚未合并本地分支");
        state.stage = "正在更新工作区";
        state.percent = None;
        state.cancellable = false;
        Ok(())
    }
    fn line(&self, raw: &[u8]) -> Option<&'static str> {
        let line = String::from_utf8_lossy(raw);
        let progress = line
            .trim_start()
            .strip_prefix("remote: ")
            .unwrap_or(line.trim_start());
        for (label, stage) in [
            ("Enumerating objects:", "枚举对象"),
            ("Counting objects:", "统计对象"),
            ("Compressing objects:", "压缩对象"),
            ("Writing objects:", "发送对象"),
            ("Receiving objects:", "接收对象"),
            ("Resolving deltas:", "解析差异"),
            ("Updating files:", "更新文件"),
            ("Checking out files:", "检出文件"),
        ] {
            if let Some(tail) = progress.strip_prefix(label) {
                let percent = tail
                    .trim_start()
                    .split_once('%')
                    .and_then(|(v, _)| v.parse::<u8>().ok())
                    .filter(|v| *v <= 100);
                let mut state = self.0.lock().unwrap();
                state.stage = stage;
                state.percent = percent;
                return None;
            }
        }
        let s = line.to_ascii_lowercase();
        let has = |terms: &[&str]| terms.iter().any(|t| s.contains(t));
        if has(&[
            "stale info",
            "non-fast-forward",
            "fetch first",
            "[rejected]",
            "remote rejected",
            "would clobber",
        ]) {
            Some("远端拒绝更新。请先获取并核对分叉、权限和目标引用，本地提交已保留")
        } else if has(&[
            "host key verification failed",
            "remote host identification has changed",
        ]) {
            Some("SSH 主机验证失败。请在系统 SSH 中核对主机指纹")
        } else if has(&[
            "publickey",
            "permission denied (",
            "no supported authentication",
        ]) {
            Some("SSH 认证失败。请检查系统 SSH 密钥、代理和仓库权限")
        } else if has(&[
            "authentication failed",
            "could not read username",
            "could not read password",
            "terminal prompts disabled",
            "401",
            "403",
            "access denied",
            "permission denied",
            "authentication required",
        ]) {
            Some("认证或授权失败。请在系统 Git 凭据管理器中重新登录并核对仓库权限")
        } else if has(&["certificate", "ssl problem", "tls handshake"]) {
            Some("证书验证失败。请检查系统信任设置和服务器证书")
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
            Some("网络连接失败或中断。请检查地址、网络和代理")
        } else if has(&[
            "does not appear to be a git repository",
            "repository not found",
            "couldn't find remote ref",
        ]) {
            Some("找不到远端仓库或引用，请检查地址、目标分支和权限")
        } else {
            None
        }
    }
    fn consume(&self, mut r: impl Read) -> std::io::Result<Option<&'static str>> {
        let mut buf = [0; 8192];
        let mut line = Vec::with_capacity(256);
        let mut issue = None;
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                return Ok(issue.or_else(|| self.line(&line)));
            }
            for &b in &buf[..n] {
                if matches!(b, b'\r' | b'\n') {
                    if !line.is_empty() {
                        let diagnostic = self.line(&line);
                        issue = issue.or(diagnostic);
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
        if task.1 {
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
        let mut child = super::launch::spawn(&mut command, "无法启动 Git 传输")?;
        #[cfg(windows)]
        let job = job::Group::attach(&child);
        let stdout = child.stdout.take().unwrap();
        let mut input = child.stderr.take().unwrap();
        let listener = task.clone();
        let errors = thread::spawn(move || listener.consume(&mut input));
        let inspect = args[0] == "ls-remote";
        let output = thread::spawn(move || -> std::io::Result<_> {
            let mut src = stdout;
            let data = if inspect {
                super::read_capped(src.by_ref(), 4096)?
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
                    bail!("已取消克隆。目标目录可能留有未完成的文件，请检查后再试")
                }
                bail!("已取消传输，请核对仓库状态")
            }
            wait_for_read(&child)?;
        };
        let diag = errors
            .join()
            .map_err(|_| anyhow::anyhow!("无法读取传输状态"))??;
        let data = output
            .join()
            .map_err(|_| anyhow::anyhow!("无法读取传输结果"))??;
        if !status.success() {
            bail!(
                "{}",
                diag.unwrap_or("Git 传输失败。请检查远端、凭据和仓库状态")
            )
        }
        ensure!(data.len() <= 4096, "远端引用结果过长");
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
    fn progress_accepts_cr_lf_but_never_echoes_servers() {
        let t = Transfer::default();
        let result=t.consume(&b"remote: Counting objects:  72% (36/50)\rReceiving objects:  93% (93/100)\r\nfatal: Authentication failed for https://id:secret@host/repo\n"[..]).unwrap().unwrap();
        assert!(result.contains("凭据管理器") && !result.contains("secret"));
        assert_eq!(t.progress().percent, Some(93));
        assert_eq!(t.progress().stage, "接收对象");
        assert!(
            t.line(b"Permission denied (publickey).")
                .unwrap()
                .contains("SSH")
        );
        assert!(
            t.line(b"Host key verification failed.")
                .unwrap()
                .contains("指纹")
        );
        assert!(
            t.line(b"fatal: unable to access https://x/?token=secret")
                .unwrap()
                .contains("网络")
        );
        t.integrating().unwrap();
        t.cancel();
        assert!(!t.progress().cancelled);
    }
}

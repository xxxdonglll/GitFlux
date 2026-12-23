//! Launch the verified installation in place. The job owns this invocation's
//! descendants for cancellation only. Agent policies control tool execution.
use super::*;
use conflict_sandbox::check as wincheck;
use std::{
    io,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child, Command, Stdio},
    ptr::null,
};
use windows_sys::Win32::System::{JobObjects::*, Threading::CREATE_NO_WINDOW};

pub(super) struct Process {
    child: Child,
    job: OwnedHandle,
    startup: Mutex<std::sync::mpsc::Receiver<windows::StartupIssue>>,
}
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: job is held until after the child exits. No other invocation
        // shares this unnamed handle.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
        }
        let _ = self.child.wait();
    }
}
impl Process {
    pub(super) fn diagnose(&self, e: anyhow::Error) -> anyhow::Error {
        windows::diagnose(&self.startup, e)
    }
}
impl Program {
    pub fn executable(&self) -> &Path {
        self.node_path().unwrap_or(&self.path)
    }
    pub fn cli_entry(&self) -> Option<PathBuf> {
        if self.is_node() {
            Some(self.path.clone())
        } else if self.is_desktop() {
            Some(self.path.parent()?.join(
                "resources/app.asar/dsh/node_modules/@deepseek-ai/dsh-desktop-host/lib/cli.js",
            ))
        } else {
            None
        }
    }
}

pub(super) fn launch(
    program: &Program,
    cwd: &Path,
    home: Option<&Path>,
    offline: bool,
    key: Option<&str>,
) -> Result<(Process, io::PipeWriter, io::PipeReader)> {
    let mut command = Command::new(program.executable());
    command.current_dir(cwd).creation_flags(CREATE_NO_WINDOW);
    // Never inherit pointers into a different worktree or credentials for
    // a different billing route. Leave normal PATH and tool configuration intact.
    for (name, _) in std::env::vars_os() {
        let key = name.to_string_lossy().to_ascii_uppercase();
        if key.starts_with("GIT_")
            || key.starts_with("GITFLUX_")
            || matches!(
                key.as_str(),
                "ELECTRON_RUN_AS_NODE"
                    | "OPENAI_API_KEY"
                    | "CODEX_API_KEY"
                    | "DEEPSEEK_API_KEY"
                    | "CODEX_THREAD_ID"
                    | "CODEX_INTERNAL_ORIGINATOR_OVERRIDE"
                    | "NODE_OPTIONS"
                    | "NODE_PATH"
            )
        {
            command.env_remove(name);
        }
    }
    if offline {
        let test_home = home.context("test profile")?;
        command.env_clear();
        for var in [
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "PATH",
            "PATHEXT",
            "TEMP",
            "TMP",
            "PROCESSOR_ARCHITECTURE",
        ] {
            if let Some(v) = std::env::var_os(var) {
                command.env(var, v);
            }
        }
        for var in ["APPDATA", "LOCALAPPDATA", "USERPROFILE", "HOME"] {
            command.env(var, test_home);
        }
        for name in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            command.env(name, "http://127.0.0.1:1");
        }
    } else if program.direct {
        command.env(
            "NO_PROXY",
            match program.kind {
                Kind::Codex => "chatgpt.com,openai.com",
                Kind::Dsh => "deepseek.com",
            },
        );
    }
    if let Some(home) = home {
        command.env(
            match program.kind {
                Kind::Codex => "CODEX_HOME",
                Kind::Dsh => "DSH_HOME",
            },
            home,
        );
    }
    if let Some(key) = key {
        command.env("DEEPSEEK_API_KEY", key);
    }
    match program.kind {
        Kind::Codex => {
            command.args(["app-server", "--listen", "stdio://"]);
            if home.is_some() {
                command.args([
                    "-c",
                    "cli_auth_credentials_store=\"file\"",
                    "-c",
                    "check_for_update_on_startup=false",
                ]);
            }
        }
        Kind::Dsh => {
            if program.is_desktop() {
                command
                    .env("ELECTRON_RUN_AS_NODE", "1")
                    .arg("--expose-internals");
            }
            if let Some(entry) = program.cli_entry() {
                command.arg(entry);
            }
            command.args(["--profile", "acp"]);
        }
    }
    let (read, tx) = io::pipe()?;
    let (rx, write) = io::pipe()?;
    let (err, stderr) = io::pipe()?;
    command
        .stdin(Stdio::from(read))
        .stdout(Stdio::from(write))
        .stderr(Stdio::from(stderr));
    // SAFETY: no inherited job handle. Attach the tool before sending any
    // RPC, dropping it immediately if this host cannot own the child.
    let job = unsafe {
        let h = CreateJobObjectW(null(), null());
        wincheck(i32::from(!h.is_null()))?;
        let job = OwnedHandle::from_raw_handle(h);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        wincheck(SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        ))?;
        job
    };
    let mut child = command.spawn().context(i18n::ui().agent_native_launch)?;
    drop(command);
    // SAFETY: both handles are open, and belong to this task.
    if let Err(e) = unsafe {
        wincheck(AssignProcessToJobObject(
            job.as_raw_handle(),
            child.as_raw_handle(),
        ))
    } {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    let process = Process {
        child,
        job,
        startup: Mutex::new(windows::drain(err)),
    };
    Ok((process, tx, rx))
}

//! Model transport only. Project tools run in separate, offline jobs.
use super::*;
#[cfg(test)]
use conflict_sandbox::job;
use conflict_sandbox::{check, wide};
use std::io;
use windows_sys::Win32::Storage::FileSystem::*;
use zeroize::Zeroizing;

// The sandbox must use the same LocalAppData as Windows' profile store.
// Redirecting process environment variables is fine for persistent GitFlux
// state, but breaks native sandbox initialization and can exceed Win32 limits.
pub(super) fn system_local() -> Result<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr::null_mut};
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath},
    };
    // SHGetKnownFolderPath expands USERPROFILE and can fail before it
    // returns anything if that expansion exceeds MAX_PATH. Resolve the
    // profile from our own token first when a launcher has substituted it.
    let actual = token_home()?;
    if std::env::var_os("USERPROFILE").is_some_and(|home| actual.as_os_str() != home) {
        return Ok(actual.join("AppData/Local"));
    }
    // SAFETY: the shell returns a task-allocated, NUL-terminated path for
    // the current user. Copy it before freeing it, including on failure.
    unsafe {
        let mut buffer = null_mut();
        let hr = SHGetKnownFolderPath(
            &FOLDERID_LocalAppData,
            KF_FLAG_DONT_VERIFY as u32,
            null_mut(),
            &mut buffer,
        );
        let path = if hr >= 0 && !buffer.is_null() {
            let mut len = 0;
            while *buffer.add(len) != 0 {
                len += 1;
            }
            Some(PathBuf::from(OsString::from_wide(
                std::slice::from_raw_parts(buffer, len),
            )))
        } else {
            None
        };
        CoTaskMemFree(buffer.cast());
        path.filter(|p| p.is_absolute())
            .context(i18n::ui().agent_isolation)
    }
}

fn token_home() -> Result<PathBuf> {
    use std::{
        ffi::OsString,
        os::windows::{
            ffi::OsStringExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
        },
        ptr::null_mut,
    };
    use windows_sys::Win32::{
        Security::TOKEN_QUERY,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
        UI::Shell::GetUserProfileDirectoryW,
    };
    // SAFETY: query the process' own token. OwnedHandle closes it. The size
    // returned by userenv includes the terminating NUL.
    unsafe {
        let mut token = null_mut();
        check(OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY,
            &mut token,
        ))?;
        let handle = OwnedHandle::from_raw_handle(token);
        let mut size = 0u32;
        GetUserProfileDirectoryW(handle.as_raw_handle(), null_mut(), &mut size);
        ensure!((2..=32768).contains(&size), i18n::ui().agent_isolation);
        let mut buf = vec![0u16; size as usize];
        check(GetUserProfileDirectoryW(
            handle.as_raw_handle(),
            buf.as_mut_ptr(),
            &mut size,
        ))?;
        let name = OsString::from_wide(&buf[..size as usize - 1]);
        let path = PathBuf::from(name);
        ensure!(path.is_absolute(), i18n::ui().agent_isolation);
        Ok(path)
    }
}

// A uniquely named, per-logon alias to a fresh empty directory. This never
// assigns a drive letter or modifies permissions on the volume root.
struct SessionRoot {
    name: Vec<u16>,
    target: Vec<u16>,
}
pub(super) fn cleanup_alias(dir: &Path) {
    // Drop requests removal only if the per-logon alias still names this store.
    if let Some(name) = dir.file_name() {
        drop(SessionRoot {
            name: wide(name),
            target: wide(dir.join("sessions")),
        });
    }
}
#[cfg(test)]
impl SessionRoot {
    fn new(dir: &Path) -> Result<Self> {
        let name = dir
            .file_name()
            .and_then(|s| s.to_str())
            .context("agent directory")?;
        let store = dir.join("sessions");
        fs::create_dir(&store)?;
        let alias = Self {
            name: wide(name),
            target: wide(&store),
        };
        // SAFETY: both arguments are valid NUL-terminated local paths.
        unsafe {
            check(DefineDosDeviceW(
                DDD_NO_BROADCAST_SYSTEM,
                alias.name.as_ptr(),
                alias.target.as_ptr(),
            ))?;
        }
        let root = format!(r"\\?\{name}\data");
        fs::write(
            dir.join("home/acp.yml"),
            include_str!("acp.yml")
                .replace("SESSION_ROOT", &root)
                .replace(
                    "DISABLE_LOGIN",
                    if dir.join("home/.credentials.yaml").is_file() {
                        "false"
                    } else {
                        "true"
                    },
                ),
        )?;
        Ok(alias)
    }
}
impl Drop for SessionRoot {
    fn drop(&mut self) {
        // SAFETY: remove only this exact name/target pair.
        unsafe {
            DefineDosDeviceW(
                DDD_NO_BROADCAST_SYSTEM | DDD_REMOVE_DEFINITION | DDD_EXACT_MATCH_ON_REMOVE,
                self.name.as_ptr(),
                self.target.as_ptr(),
            );
        }
    }
}
// Never surface or store stderr (paths, login details, prompts). Keep only a
// bounded diagnostic category in memory for failures before initialize.
#[derive(Debug, Copy, Clone, PartialEq)]
pub(super) enum StartupIssue {
    Path,
    Components,
}
fn startup_issue(input: &[u8]) -> Option<StartupIssue> {
    let has = |needle: &[u8]| input.windows(needle.len()).any(|part| part == needle);
    if has(b"failed to canonicalize CODEX_HOME") || has(b"EPERM: operation not permitted, realpath")
    {
        Some(StartupIssue::Path)
    } else if has(b"Error: Cannot find module") || has(b"Error [ERR_MODULE_NOT_FOUND]") {
        Some(StartupIssue::Components)
    } else {
        None
    }
}
pub(super) fn drain(mut pipe: io::PipeReader) -> std::sync::mpsc::Receiver<StartupIssue> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut buf = Zeroizing::new([0u8; 4096]);
        let mut used = 0;
        while let Ok(n) = pipe.read(&mut buf[used..]) {
            if n == 0 {
                break;
            }
            used += n;
            if let Some(issue) = startup_issue(&buf[..used]) {
                let _ = tx.try_send(issue);
                break;
            }
            let start = used.saturating_sub(64);
            buf.copy_within(start..used, 0);
            used -= start;
        }
        drop(tx);
        let _ = io::copy(&mut pipe, &mut io::sink());
    });
    rx
}

#[cfg(test)]
pub struct Process {
    _startup: std::sync::Mutex<std::sync::mpsc::Receiver<StartupIssue>>,
    _job: job::Process,
    _alias: Option<SessionRoot>,
}
pub(super) fn diagnose(
    startup: &std::sync::Mutex<std::sync::mpsc::Receiver<StartupIssue>>,
    error: anyhow::Error,
) -> anyhow::Error {
    if !error.is::<protocol::Disconnected>() {
        return error;
    }
    let issue = startup
        .lock()
        .ok()
        .and_then(|rx| rx.recv_timeout(std::time::Duration::from_millis(150)).ok());
    match issue {
        Some(StartupIssue::Path) => anyhow!(i18n::ui().agent_home_blocked),
        Some(StartupIssue::Components) => anyhow!(i18n::ui().agent_runtime_missing),
        None => error,
    }
}
#[cfg(test)]
pub fn launch(
    dir: &Path,
    kind: Kind,
    key: Option<&str>,
    network: bool,
    direct: bool,
) -> Result<(Process, io::PipeWriter, io::PipeReader)> {
    let alias = if kind == Kind::Dsh {
        Some(SessionRoot::new(dir)?)
    } else {
        None
    };
    let home = dir.join("home");
    let local = dir.to_str().context("agent directory")?;
    let system = std::env::var("SystemRoot")?;
    let local_profile = system_local()?;
    let desktop = kind == Kind::Dsh && dir.join(discovery::DESKTOP_EXE).is_file();
    let mut env = Zeroizing::new(Vec::<u16>::new());
    for name in [
        "APPDATA",
        "CODEX_HOME",
        "DEEPSEEK_API_KEY",
        "DSH_HOME",
        "ELECTRON_RUN_AS_NODE",
        "HOME",
        "LOCALAPPDATA",
        "NARB_DISABLE_NATIVE_CACHE",
        "NO_PROXY",
        "PATH",
        "SystemRoot",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "windir",
    ] {
        let v = match name {
            "SystemRoot" | "windir" => &system,
            "NARB_DISABLE_NATIVE_CACHE" => "1",
            "ELECTRON_RUN_AS_NODE" if desktop => "1",
            "ELECTRON_RUN_AS_NODE" => continue,
            "NO_PROXY" => {
                if !network || !direct {
                    continue;
                }
                match kind {
                    Kind::Codex => "chatgpt.com,openai.com",
                    Kind::Dsh => "deepseek.com",
                }
            }
            "PATH" => &format!(r"{system}\System32"),
            "DEEPSEEK_API_KEY" => {
                if let Some(k) = key {
                    k
                } else {
                    continue;
                }
            }
            // Windows redirects SQLite temporary files to this profile’s AC/Temp.
            "LOCALAPPDATA" if kind == Kind::Codex => {
                local_profile.to_str().context(i18n::ui().agent_isolation)?
            }
            "TEMP" | "TMP" => local,
            "CODEX_HOME" | "DSH_HOME" => home.to_str().context("agent home")?,
            _ => local,
        };
        env.extend(name.encode_utf16());
        env.push(b'=' as u16);
        env.extend(v.encode_utf16());
        env.push(0);
    }
    env.push(0);
    let node = kind == Kind::Dsh && dir.join("node.exe").is_file();
    if node {
        let container = format!(
            "GitFlux.Conflict.{}",
            dir.file_name()
                .context("agent directory")?
                .to_string_lossy()
        );
        fs::create_dir_all(dir.join("Packages").join(container).join("AC/Temp"))?;
        // Use the installed CLI's public carrier entry. The standalone shim
        // calls realpath on the drive root, outside the AppContainer.
        fs::write(dir.join("launch.mjs"), include_bytes!("node-launch.mjs"))?;
    }
    let exe = dir.join(if desktop {
        discovery::DESKTOP_EXE
    } else if node {
        "node.exe"
    } else {
        kind.exe()
    });
    let cwd = dir.join("workspace");
    let mut cmd = wide(match kind {
        Kind::Codex => {
            r#"codex.exe app-server --listen stdio:// --disable apps --disable plugins --disable shell_tool --disable shell_snapshot --disable multi_agent -c web_search=\"disabled\" -c cli_auth_credentials_store=\"file\" -c check_for_update_on_startup=false"#
        }
        Kind::Dsh if desktop => {
            r#""DeepSeek Harness.exe" --expose-internals ../resources/app.asar/dsh/node_modules/@deepseek-ai/dsh-desktop-host/lib/cli.js --profile acp --patch ../home/acp.yml"#
        }
        Kind::Dsh if node => {
            "node.exe --preserve-symlinks --preserve-symlinks-main ../launch.mjs --profile acp --patch ../home/acp.yml"
        }
        Kind::Dsh => "dsh.exe --profile acp --patch ../home/acp.yml",
    });
    let (err, stderr) = io::pipe()?;
    let (job, tx, rx) = job::launch(dir, &cwd, &exe, &mut cmd, &env, network, Some(&stderr))?;
    Ok((
        Process {
            _startup: std::sync::Mutex::new(drain(err)),
            _job: job,
            _alias: alias,
        },
        tx,
        rx,
    ))
}

#[test]
fn diagnostic_pipe_categorizes_split_messages_without_returning_private_text() -> Result<()> {
    let (r, mut w) = io::pipe()?;
    let rx = drain(r);
    w.write_all(b"private message: failed to canon")?;
    w.write_all(b"icalize CODEX_HOME path, account, details")?;
    drop(w);
    assert_eq!(rx.recv()?, StartupIssue::Path);
    assert_eq!(
        startup_issue(b"Error [ERR_MODULE_NOT_FOUND] private path"),
        Some(StartupIssue::Components)
    );
    assert_eq!(startup_issue(b"client disconnected user@example.org"), None);
    Ok(())
}

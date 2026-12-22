//! Model transport only. Project tools run in separate, offline jobs.
use super::*;
use conflict_sandbox::{check, job, wide};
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
pub struct Process {
    _job: job::Process,
    _alias: Option<SessionRoot>,
}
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
    let mut env = Zeroizing::new(Vec::<u16>::new());
    for name in [
        "APPDATA",
        "CODEX_HOME",
        "DEEPSEEK_API_KEY",
        "DSH_HOME",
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
    let exe = dir.join(kind.exe());
    let cwd = dir.join("workspace");
    let mut cmd = wide(match kind {
        Kind::Codex => {
            r#"codex.exe app-server --listen stdio:// --disable apps --disable plugins --disable shell_tool --disable shell_snapshot --disable multi_agent -c web_search=\"disabled\" -c cli_auth_credentials_store=\"file\" -c check_for_update_on_startup=false"#
        }
        Kind::Dsh => "dsh.exe --profile acp --patch ../home/acp.yml",
    });
    let (job, tx, rx) = job::launch(dir, &cwd, &exe, &mut cmd, &env, network)?;
    Ok((
        Process {
            _job: job,
            _alias: alias,
        },
        tx,
        rx,
    ))
}

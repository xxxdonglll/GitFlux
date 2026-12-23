//! A private desktop, process tree limit and a Job installed at process creation.
use super::*;
use anyhow::Context;
use std::{
    fs, io,
    time::{Duration, Instant},
};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::*,
    System::{JobObjects::*, Threading::*, WindowsProgramming::*},
};

use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::System::StationsAndDesktops::*;

// CLI binaries that import USER32 need an accessible desktop at DLL load.
// Give only this AppContainer and the owner access to a new invisible one.
struct Desktop(isize);
impl Drop for Desktop {
    fn drop(&mut self) {
        unsafe {
            CloseDesktop(self.0 as HDESK);
        }
    }
}
fn desktop(name: &[u16], container: &Container) -> Result<Desktop> {
    // SAFETY: Windows allocates both buffers with LocalAlloc. CreateDesktop
    // copies the descriptor. The handle is not inherited by other processes.
    unsafe {
        let mut str_sid = null_mut();
        check(ConvertSidToStringSidW(container.sid(), &mut str_sid))?;
        let mut len = 0;
        while *str_sid.add(len) != 0 {
            len += 1
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(str_sid, len));
        LocalFree(str_sid.cast());
        let sddl = wide(format!("D:P(A;;GA;;;OW)(A;;GA;;;{sid})S:(ML;;NW;;;LW)"));
        let mut sd = null_mut();
        check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut sd,
            null_mut(),
        ))?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let h = CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, &sa);
        let result = check(i32::from(!h.is_null()));
        LocalFree(sd);
        result?;
        Ok(Desktop(h as isize))
    }
}
pub struct Process {
    _desktop: Desktop,
    job: OwnedHandle,
    process: OwnedHandle,
    _container: Container,
}
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: both handles belong to this launch. The job also kills on close.
        unsafe {
            TerminateJobObject(self.job.as_raw_handle(), 1);
            WaitForSingleObject(self.process.as_raw_handle(), 3000);
        }
    }
}
fn inherit(source: &impl AsRawHandle) -> Result<OwnedHandle> {
    let mut copy = null_mut();
    // SAFETY: duplicate only the specified local handle for inheritance.
    unsafe {
        let host = GetCurrentProcess();
        check(DuplicateHandle(
            host,
            source.as_raw_handle(),
            host,
            &mut copy,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        ))?;
        Ok(OwnedHandle::from_raw_handle(copy))
    }
}
pub fn launch(
    dir: &Path,
    cwd: &Path,
    exe: &Path,
    cmd: &mut [u16],
    env: &[u16],
    network: bool,
    diagnostics: Option<&io::PipeWriter>,
) -> Result<(Process, io::PipeWriter, io::PipeReader)> {
    ensure!(
        cmd.last() == Some(&0) && env.ends_with(&[0, 0]),
        "Unterminated process parameters"
    );
    let exe = wide(exe);
    let cwd = wide(cwd);
    let container = Container::new(dir, true).context("create container")?;
    let mut name = wide(format!(
        "gitflux-{}",
        dir.file_name().unwrap().to_string_lossy()
    ));
    let private = desktop(&name, &container).context("private desktop")?;
    let (input, tx) = io::pipe()?;
    let (rx, output) = io::pipe()?;
    let output_err = match diagnostics {
        Some(pipe) => inherit(pipe)?,
        None => inherit(&fs::OpenOptions::new().write(true).open("NUL")?)?,
    };
    let handles = [inherit(&input)?, inherit(&output)?, output_err];
    let fds = handles.each_ref().map(AsRawHandle::as_raw_handle);
    // SAFETY: attribute values, aligned storage, command line and SID all
    // outlive CreateProcessW. Attach the job before the first instruction.
    unsafe {
        let j = CreateJobObjectW(null(), null());
        check(i32::from(!j.is_null()))?;
        let job = OwnedHandle::from_raw_handle(j);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.BasicLimitInformation.ActiveProcessLimit = 1;
        info.JobMemoryLimit = 1536 * 1024 * 1024;
        check(SetInformationJobObject(
            j,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        ))?;
        let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
        let mut bytes = SECURITY_MAX_SID_SIZE;
        check(CreateWellKnownSid(
            WinCapabilityInternetClientSid,
            null_mut(),
            sid.as_mut_ptr().cast(),
            &mut bytes,
        ))?;
        let mut internet = SID_AND_ATTRIBUTES {
            Sid: sid.as_mut_ptr().cast(),
            Attributes: 4,
        };
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: container.sid(),
            Capabilities: if network { &mut internet } else { null_mut() },
            CapabilityCount: network.into(),
            Reserved: 0,
        };
        let child = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
        let mut bytes = 0;
        InitializeProcThreadAttributeList(null_mut(), 4, 0, &mut bytes);
        ensure!(bytes > 0 && bytes < 65536, "attribute list");
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 4, 0, &mut bytes))?;
        let _attrs = Attributes(list);
        macro_rules! attr {
            ($k:expr,$val:ident) => {
                check(UpdateProcThreadAttribute(
                    list,
                    0,
                    $k as usize,
                    (&raw const $val).cast(),
                    size_of_val(&$val),
                    null_mut(),
                    null(),
                ))
                .context(stringify!($k))?
            };
        }
        attr!(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, caps);

        attr!(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, child);
        attr!(PROC_THREAD_ATTRIBUTE_JOB_LIST, j);
        attr!(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, fds);
        let start = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                lpDesktop: name.as_mut_ptr(),
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: fds[0],
                hStdOutput: fds[1],
                hStdError: fds[2],
                ..Default::default()
            },
            lpAttributeList: list,
        };
        let mut pi = PROCESS_INFORMATION::default();
        check(CreateProcessW(
            exe.as_ptr(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS | CREATE_UNICODE_ENVIRONMENT,
            env.as_ptr().cast(),
            cwd.as_ptr(),
            &start.StartupInfo,
            &mut pi,
        ))
        .context("launch isolated executable")?;
        CloseHandle(pi.hThread);
        let process = OwnedHandle::from_raw_handle(pi.hProcess);
        Ok((
            Process {
                job,
                process,
                _container: container,
                _desktop: private,
            },
            tx,
            rx,
        ))
    }
}

/// A checker runs without any network capability or model credentials.
/// Only GitFlux's fixed Unity arguments and the empty checker argv are accepted.
pub fn validate(
    exe: &Path,
    copy: &Path,
    args: &[&str],
    timeout: Duration,
    stop: &dyn Fn() -> bool,
) -> Result<Option<u32>> {
    ensure!(
        args.is_empty() || args == ["merge", "-p", "base", "remote", "local", "merged"],
        "Invalid checker arguments"
    );
    let name = if args.is_empty() {
        "verify.exe"
    } else {
        "UnityYAMLMerge.exe"
    };
    let program = copy.join(name);
    ensure!(!program.try_exists()?, "Checker path collision");
    fs::copy(exe, &program)?;
    let system = std::env::var("SystemRoot")?;
    let root = copy.to_str().context("checker path")?;
    let mut cmd = wide(format!("{name} {}", args.join(" ")));
    let env = wide(format!(
        "APPDATA={root}\0LOCALAPPDATA={root}\0PATH={system}\\System32\0SystemRoot={system}\0TEMP={root}\0TMP={root}\0USERPROFILE={root}\0windir={system}\0"
    ));
    let (process, tx, mut rx) = launch(copy, copy, &program, &mut cmd, &env, false, None)?;
    drop(tx);
    let drain = std::thread::spawn(move || io::copy(&mut rx, &mut io::sink()));
    let start = Instant::now();
    let mut exit = None;
    // SAFETY: process owns the handle and is dropped only after the wait.
    unsafe {
        while !stop() && start.elapsed() < timeout {
            match WaitForSingleObject(process.process.as_raw_handle(), 40) {
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    check(GetExitCodeProcess(
                        process.process.as_raw_handle(),
                        &mut code,
                    ))?;
                    exit = Some(code);
                    break;
                }
                WAIT_TIMEOUT => {}
                _ => return Err(io::Error::last_os_error().into()),
            }
        }
    }
    drop(process);
    let _ = drain.join();
    Ok(exit)
}

#[test]
fn offline_checker_is_confined_and_stoppable() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let src = root.join("probe.rs");
    let exe = root.join("probe.exe");
    fs::write(root.join("outside.txt"), "private")?;
    fs::write(
        &src,
        r#"
        fn main(){
            use std::{fs,env,process::Command};
            assert!(env::var_os("DEEPSEEK_API_KEY").is_none());
            assert!(env::var_os("CODEX_HOME").is_none());
            assert!(fs::read("../outside.txt").is_err());
            assert!(fs::write("../outside.txt","changed").is_err());
            if let Ok(address) = fs::read_to_string("endpoint") {
                assert!(std::net::TcpStream::connect_timeout(
                    &address.parse().unwrap(), std::time::Duration::from_secs(1)
                ).is_err());
            }
            assert!(Command::new("cmd.exe").args(["/c","exit"]).status().is_err());
            if fs::read("wait").is_ok(){
                std::thread::sleep(std::time::Duration::from_secs(20));
            }
            fs::write("result","ok").unwrap();
        }
    "#,
    )?;
    assert!(
        std::process::Command::new("rustc")
            .current_dir(root)
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .status()?
            .success()
    );
    let copy = tempfile::tempdir_in(root)?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    fs::write(
        copy.path().join("endpoint"),
        listener.local_addr()?.to_string(),
    )?;
    assert_eq!(
        validate(&exe, copy.path(), &[], Duration::from_secs(6), &|| false)?,
        Some(0)
    );
    assert_eq!(fs::read_to_string(copy.path().join("result"))?, "ok");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(fs::read_to_string(root.join("outside.txt"))?, "private");
    let wait = tempfile::tempdir_in(root)?;
    fs::write(wait.path().join("wait"), "")?;
    let start = Instant::now();
    assert_eq!(
        validate(&exe, wait.path(), &[], Duration::from_secs(10), &|| start
            .elapsed()
            > Duration::from_millis(300))?,
        None
    );
    assert!(start.elapsed() < Duration::from_secs(5));
    wait.close()?;
    Ok(())
}

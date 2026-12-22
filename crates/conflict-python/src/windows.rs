//! Untrusted programs are never passed to a shell. A distinct low-privilege
//! AppContainer reads only its own snapshots. The only output handle is a pipe.
use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::OsStr,
    io::{self, Read},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, Isolation::*, *},
    System::{JobObjects::*, Threading::*, WindowsProgramming::*},
};

fn wide(v: impl AsRef<OsStr>) -> Vec<u16> {
    v.as_ref().encode_wide().chain([0]).collect()
}
fn check(ok: i32) -> Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
fn win(code: u32) -> Result<()> {
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32).into());
    }
    Ok(())
}
pub struct Container(PSID, Vec<u16>);
impl Drop for Container {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.0);
            DeleteAppContainerProfile(self.1.as_ptr());
        }
    }
}
struct Local(*mut std::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0) }
    }
}
impl Container {
    pub fn new(path: &Path) -> Result<Self> {
        let id = wide(format!(
            "GitFlux.Conflict.{}",
            path.file_name().unwrap().to_string_lossy()
        ));
        let mut sid = null_mut();
        // SAFETY: all input strings outlive these calls; each returned owner
        // uses the matching Win32 allocator and is released on every exit.
        unsafe {
            let hr = CreateAppContainerProfile(
                id.as_ptr(),
                id.as_ptr(),
                id.as_ptr(),
                null(),
                0,
                &mut sid,
            );
            ensure!(hr >= 0, "AppContainer SID {hr:x}");
            let container = Self(sid, id);
            let dir = wide(path);
            let (mut acl, mut sd) = (null_mut(), null_mut());
            win(GetNamedSecurityInfoW(
                dir.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut acl,
                null_mut(),
                &mut sd,
            ))?;
            let _sd = Local(sd);
            let access = EXPLICIT_ACCESS_W {
                grfAccessPermissions: GENERIC_READ | GENERIC_EXECUTE,
                grfAccessMode: GRANT_ACCESS,
                grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
                Trustee: TRUSTEE_W {
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_UNKNOWN,
                    ptstrName: sid.cast(),
                    ..Default::default()
                },
            };
            let mut next = null_mut();
            win(SetEntriesInAclW(1, &access, acl, &mut next))?;
            let _acl = Local(next.cast());
            win(SetNamedSecurityInfoW(
                dir.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                next,
                null(),
            ))?;
            Ok(container)
        }
    }
    pub fn run(&self, path: &Path, stop: &dyn Fn() -> bool, limit: usize) -> Result<Vec<u8>> {
        let (reader, writer) = io::pipe()?;
        let exe = wide(path.join("python.exe"));
        ensure!(
            path.join("python.exe").is_file(),
            "embedded interpreter missing"
        );
        let mut cmd = wide("python.exe -I -B -X utf8 runner.py");
        let mut env = Vec::new();
        for key in [
            "APPDATA",
            "LOCALAPPDATA",
            "SystemRoot",
            "TEMP",
            "TMP",
            "USERPROFILE",
            "windir",
        ] {
            env.extend(wide(format!("{key}={}", std::env::var(key)?)));
        }
        env.push(0);
        let cwd = wide(path);
        // SAFETY: the attribute values, SID, environment and aligned list
        // storage remain alive until CreateProcessW returns. No downgrade on
        // failure. The job is attached at creation, before any code executes.
        let (job, process) = unsafe {
            let j = CreateJobObjectW(null(), null());
            check((!j.is_null()) as i32)?;
            let job = OwnedHandle::from_raw_handle(j);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_JOB_MEMORY;
            info.BasicLimitInformation.ActiveProcessLimit = 1;
            info.JobMemoryLimit = 512 * 1024 * 1024;
            check(SetInformationJobObject(
                j,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of_val(&info) as u32,
            ))?;
            let mut out = null_mut();
            let host = GetCurrentProcess();
            check(DuplicateHandle(
                host,
                writer.as_raw_handle(),
                host,
                &mut out,
                0,
                1,
                DUPLICATE_SAME_ACCESS,
            ))?;
            let _out = OwnedHandle::from_raw_handle(out);
            let caps = SECURITY_CAPABILITIES {
                AppContainerSid: self.0,
                ..Default::default()
            };

            let child = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
            let mut bytes = 0;
            InitializeProcThreadAttributeList(null_mut(), 5, 0, &mut bytes);
            ensure!(bytes > 0 && bytes < 65536, "attribute list");
            let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            let ptr = storage.as_mut_ptr().cast();
            check(InitializeProcThreadAttributeList(ptr, 5, 0, &mut bytes))?;
            let _attrs = Attributes(ptr);
            macro_rules! attr {
                ($k:expr,$val:ident) => {
                    check(UpdateProcThreadAttribute(
                        ptr,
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
            let mitigation = 1u64 << 28; // PROCESS_CREATION_MITIGATION_POLICY_WIN32K_SYSTEM_CALL_DISABLE_ALWAYS_ON
            attr!(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, mitigation);

            attr!(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, child);
            attr!(PROC_THREAD_ATTRIBUTE_JOB_LIST, j);
            attr!(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, out);
            let start = STARTUPINFOEXW {
                StartupInfo: STARTUPINFOW {
                    cb: size_of::<STARTUPINFOEXW>() as u32,
                    dwFlags: STARTF_USESTDHANDLES,
                    hStdOutput: out,
                    hStdError: out,
                    ..Default::default()
                },
                lpAttributeList: ptr,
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
            .context("AppContainer")?;
            CloseHandle(pi.hThread);
            (job, OwnedHandle::from_raw_handle(pi.hProcess))
        };
        drop(writer);
        let started = Instant::now();
        let read = std::thread::spawn(move || {
            let mut buf = Vec::new();
            reader.take(limit as u64 + 1).read_to_end(&mut buf)?;
            Ok::<_, io::Error>(buf)
        });
        let outcome = (|| -> Result<u32> {
            loop {
                if stop() || started.elapsed() >= Duration::from_secs(45) {
                    bail!("Python stopped or timed out")
                }
                match unsafe { WaitForSingleObject(process.as_raw_handle(), 40) } {
                    WAIT_OBJECT_0 => break,
                    WAIT_TIMEOUT => continue,
                    _ => bail!("Python process wait failed"),
                }
            }
            let mut exit = 0;
            check(unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut exit) })?;
            Ok(exit)
        })();
        drop(job);
        let buf = read
            .join()
            .map_err(|_| anyhow::anyhow!("Python output"))??;
        ensure!(buf.len() <= limit, "Python output limit");
        let exit = outcome?;
        ensure!(
            exit == 0,
            "Python exit {exit:x}: {}",
            String::from_utf8_lossy(&buf[..buf.len().min(800)])
        );
        Ok(buf)
    }
}

//! Untrusted programs are never passed to a shell. A distinct low-privilege
//! AppContainer reads only its own snapshots. The only output handle is a pipe.
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{self, Read},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::*,
    System::{JobObjects::*, Threading::*, WindowsProgramming::*},
};

use conflict_sandbox::{Attributes, check, wide};
pub struct Container(conflict_sandbox::Container);
impl Container {
    pub fn new(path: &Path) -> Result<Self> {
        Ok(Self(conflict_sandbox::Container::new(path, false)?))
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
                AppContainerSid: self.0.sid(),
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

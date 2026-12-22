//! Windows AppContainer profile and ACL for a fresh, private staging directory.
#![cfg(windows)]
pub mod job;
use anyhow::{Result, ensure};
use std::{
    ffi::OsStr,
    io,
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, Isolation::*, *},
    System::Threading::*,
};

pub fn wide(v: impl AsRef<OsStr>) -> Vec<u16> {
    v.as_ref().encode_wide().chain([0]).collect()
}
pub fn check(ok: i32) -> Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
pub fn win(code: u32) -> Result<()> {
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32).into());
    }
    Ok(())
}
pub struct Container(PSID, Vec<u16>);
// SAFETY: this profile exclusively owns its SID. FreeSid and profile deletion
// are thread-independent. No references to attribute storage are retained.
unsafe impl Send for Container {}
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
pub struct Attributes(pub LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0) }
    }
}
impl Container {
    pub fn new(path: &Path, writable: bool) -> Result<Self> {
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
                grfAccessPermissions: GENERIC_READ
                    | GENERIC_EXECUTE
                    | if writable {
                        GENERIC_WRITE | 0x00010000
                    } else {
                        0
                    },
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
    /// The pointer remains valid for the lifetime of this container.
    pub fn sid(&self) -> PSID {
        self.0
    }
}

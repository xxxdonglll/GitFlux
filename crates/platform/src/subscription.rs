//! Per-user encrypted subscription vault. An exclusive lease covers read,
//! refresh-token rotation and atomic replacement across portable/installed copies.
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub const FILE: &str = "chatgpt.dpapi";
pub const TEMP: &str = "chatgpt.dpapi.tmp";
pub const LOCK: &str = "chatgpt.lock";
const LIMIT: usize = 2 * 1024 * 1024;

pub struct Vault {
    dir: PathBuf,
    _guard: File,
}
impl Vault {
    pub fn lock(dir: &Path, stop: &ai_core::Stop<'_>) -> Result<Self> {
        ai_core::check(stop)?;
        ensure!(dir.is_absolute(), i18n::ui().chatgpt_credentials_error);
        fs::create_dir_all(dir)?;
        let guard = options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(LOCK))
            .context(i18n::ui().chatgpt_credentials_error)?;
        let start = Instant::now();
        loop {
            ai_core::check(stop)?;
            match guard.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock)
                    if start.elapsed() < Duration::from_secs(35) =>
                {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Err(_) => anyhow::bail!(i18n::ui().chatgpt_sign_in_busy_retry_later),
            }
        }
        Ok(Self {
            dir: dir.into(),
            _guard: guard,
        })
    }
    pub fn read(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let f = match options().read(true).open(self.dir.join(FILE)) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => anyhow::bail!(i18n::ui().chatgpt_credentials_error),
        };
        let mut data = Vec::new();
        f.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
        ensure!(
            !data.is_empty() && data.len() <= LIMIT,
            i18n::ui().chatgpt_credentials_error
        );
        protect(&data, false).map(Some)
    }
    /// Delete just the record held under this lease, never its parent directory.
    pub fn clear(&self) -> Result<()> {
        for name in [FILE, TEMP] {
            match fs::remove_file(self.dir.join(name)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
    pub fn write(&self, plain: &[u8]) -> Result<()> {
        ensure!(
            !plain.is_empty() && plain.len() < LIMIT,
            i18n::ui().chatgpt_credentials_error
        );
        let encrypted = protect(plain, true)?;
        ensure!(
            encrypted.len() <= LIMIT,
            i18n::ui().chatgpt_credentials_error
        );
        let path = self.dir.join(TEMP);
        // Never truncate a pre-existing file through a link.
        if let Ok(meta) = path.symlink_metadata() {
            ensure!(meta.is_file(), i18n::ui().chatgpt_credentials_error);
            fs::remove_file(&path)?;
        }
        let mut f = options().write(true).create_new(true).open(&path)?;
        f.write_all(&encrypted)?;
        f.sync_all()?;
        drop(f);
        fs::rename(path, self.dir.join(FILE)).context(i18n::ui().chatgpt_credentials_error)
    }
}

fn options() -> fs::OpenOptions {
    let o = File::options();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let mut o = o;
        o.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
        o
    }
    #[cfg(not(windows))]
    o
}

#[cfg(windows)]
fn protect(data: &[u8], seal: bool) -> Result<Zeroizing<Vec<u8>>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    use zeroize::Zeroize;
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len().try_into()?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI borrows the input for this call and returns a LocalAlloc
    // buffer. No machine scope or interactive fallback. Zero before LocalFree.
    unsafe {
        let ok = if seal {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        ensure!(
            ok != 0 && !out.pbData.is_null(),
            i18n::ui().chatgpt_credentials_error
        );
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}

#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Result<Zeroizing<Vec<u8>>> {
    anyhow::bail!(i18n::ui().unsupported_subscription_store)
}

#[cfg(all(test, windows))]
#[test]
fn encrypted_roundtrip_across_process_leases() {
    let tmp = tempfile::tempdir().unwrap();
    let a = Vault::lock(tmp.path(), &|| false).unwrap();
    assert!(a.read().unwrap().is_none());
    let secret = b"synthetic-refresh-token".repeat(500);
    a.write(&secret).unwrap();
    assert!(
        !fs::read(tmp.path().join(FILE))
            .unwrap()
            .windows(9)
            .any(|w| w == b"synthetic")
    );
    let path = tmp.path().to_path_buf();
    let waiter = std::thread::spawn(move || {
        Vault::lock(&path, &|| false)
            .unwrap()
            .read()
            .unwrap()
            .unwrap()
    });
    a.write(b"rotated").unwrap();
    drop(a);
    assert_eq!(&**waiter.join().unwrap(), b"rotated");
    fs::write(tmp.path().join(FILE), b"bad").unwrap();
    assert!(Vault::lock(tmp.path(), &|| false).unwrap().read().is_err());
}

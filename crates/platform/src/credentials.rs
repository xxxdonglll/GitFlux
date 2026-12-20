//! Current-user Credential Manager, with no file fallback.
use ai_core::{AuthProvider, Connection, Secret};
use anyhow::{Context, Result, ensure};
pub struct Vault;
const NAME: &str = "GitFlux/DeepSeek/default";
impl AuthProvider for Vault {
    fn authorize(&self, c: &Connection<'_>) -> Result<Secret> {
        ensure!(
            c.credential == NAME
                && c.service == "deepseek"
                && c.authorization == ai_core::Authorization::ApiKey,
            "不支持的 AI 连接"
        );
        read()?.context("请先在设置 → AI 中绑定 DeepSeek API Key")
    }
}
#[cfg(windows)]
mod os {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::*,
    };
    use zeroize::Zeroize;
    #[cfg(not(test))]
    fn target() -> Vec<u16> {
        NAME.encode_utf16().chain([0]).collect()
    }
    #[cfg(test)]
    fn target() -> Vec<u16> {
        format!("GitFlux/Test/{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect()
    }
    #[test]
    fn credential_roundtrip_uses_a_disposable_target() {
        assert!(read().unwrap().is_none());
        for value in ["synthetic-first", "synthetic-replacement"] {
            replace(Some(&Secret::new(value.into()).unwrap())).unwrap();
            assert_eq!(read().unwrap().unwrap().expose(), value);
        }
        replace(None).unwrap();
        assert!(read().unwrap().is_none());
    }
    const ERROR: &str = "无法访问 Windows 凭据管理器，请检查当前用户权限";
    pub fn read() -> Result<Option<Secret>> {
        let mut ptr = std::ptr::null_mut();
        // SAFETY: CredRead owns the buffer until CredFree. Copy the bounded bytes before freeing.
        unsafe {
            if CredReadW(target().as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) == 0 {
                ensure!(GetLastError() == ERROR_NOT_FOUND, "{ERROR}");
                return Ok(None);
            }
            let c = &*ptr;
            let value = if c.CredentialBlob.is_null() || c.CredentialBlobSize > 512 {
                None
            } else {
                let b =
                    std::slice::from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize);
                let v = std::str::from_utf8(b).ok().map(str::to_owned);
                b.zeroize();
                v
            };
            CredFree(ptr.cast());
            Ok(Some(Secret::new(value.context(ERROR)?)?))
        }
    }
    pub fn replace(key: Option<&Secret>) -> Result<()> {
        let mut name = target();
        // SAFETY: target and borrowed secret outlive the synchronous API call.
        unsafe {
            if let Some(s) = key {
                let entry = CREDENTIALW {
                    Type: CRED_TYPE_GENERIC,
                    TargetName: name.as_mut_ptr(),
                    CredentialBlob: s.expose().as_ptr().cast_mut(),
                    CredentialBlobSize: s.expose().len() as u32,
                    Persist: CRED_PERSIST_LOCAL_MACHINE,
                    ..Default::default()
                };
                ensure!(CredWriteW(&entry, 0) != 0, "无法保存至 Windows 凭据管理器");
            } else {
                ensure!(
                    CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) != 0
                        || GetLastError() == ERROR_NOT_FOUND,
                    "无法移除凭据"
                );
            }
        }
        Ok(())
    }
}
#[cfg(windows)]
pub use os::{read, replace};
#[cfg(not(windows))]
pub fn read() -> Result<Option<Secret>> {
    anyhow::bail!("当前平台尚无可用的凭据服务")
}
#[cfg(not(windows))]
pub fn replace(_: Option<&Secret>) -> Result<()> {
    anyhow::bail!("当前平台尚无可用的凭据服务")
}

//! Read the verified leaf from WinTrust's provider state. A certificate merely
//! embedded in an executable is not evidence of authorship.
use super::*;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Security::{Cryptography::*, WinTrust::*};

pub(super) fn openai(path: &Path, file: &fs::File) -> bool {
    if !path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("codex.exe"))
    {
        return false;
    }
    let name = conflict_sandbox::wide(path);
    let mut subject = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: name.as_ptr(),
        hFile: file.as_raw_handle(),
        ..Default::default()
    };
    let mut state = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 {
            pFile: &mut subject,
        },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: subject, filename and read handle outlive both Trust calls. The
    // chain and leaf are borrowed from the provider until STATEACTION_CLOSE.
    unsafe {
        let hwnd = windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        let status = WinVerifyTrust(hwnd, &mut action, (&raw mut state).cast());
        let verified = || -> Option<bool> {
            if status != 0 || state.hWVTStateData.is_null() {
                return None;
            }
            let provider = WTHelperProvDataFromStateData(state.hWVTStateData);
            provider.as_ref()?;
            let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
            signer.as_ref()?;
            let leaf = WTHelperGetProvCertFromChain(signer, 0).as_ref()?.pCert;
            leaf.as_ref()?;
            let mut org = [0u16; 128];
            let len = CertGetNameStringW(
                leaf,
                CERT_NAME_ATTR_TYPE,
                0,
                szOID_ORGANIZATION_NAME.cast(),
                org.as_mut_ptr(),
                org.len() as u32,
            );
            let value = String::from_utf16(org.get(..(len as usize).checked_sub(1)?)?).ok()?;
            Some(matches!(
                value.as_str(),
                "OpenAI OpCo, LLC" | "OpenAI, L.L.C."
            ))
        }();
        state.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(hwnd, &mut action, (&raw mut state).cast());
        verified == Some(true)
    }
}

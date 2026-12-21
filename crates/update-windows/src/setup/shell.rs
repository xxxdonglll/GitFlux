//! Keep Shell objects in a single-threaded apartment on the calling thread.
use super::*;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr::null_mut};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::*,
        UI::Shell::*,
    },
    core::{HSTRING, Interface, PWSTR},
};

struct Apartment;
impl Apartment {
    fn enter() -> Result<Self> {
        // SAFETY: a successful call is paired with CoUninitialize on this thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

// SAFETY: the caller must transfer a CoTaskMem-allocated Shell string.
unsafe fn take_path(value: PWSTR) -> PathBuf {
    unsafe {
        let path = OsString::from_wide(value.as_wide());
        CoTaskMemFree(Some(value.as_ptr().cast()));
        path.into()
    }
}

pub(super) fn browse(parent: HWND, dir: &Path) -> Result<Option<PathBuf>> {
    let _com = Apartment::enter()?;
    // SAFETY: parent remains live for the modal call, and the COM interfaces
    // and allocated strings are released before the apartment is closed.
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dlg.SetOptions(
            dlg.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
        )?;
        dlg.SetTitle(&HSTRING::from(
            i18n::ui().choose_gitflux_installation_folder,
        ))?;
        if let Some(initial) = dir.ancestors().find(|d| d.is_dir())
            && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(
                &HSTRING::from(initial.as_os_str()),
                None,
            )
        {
            dlg.SetFolder(&item)?;
        }
        if let Err(e) = dlg.Show(Some(parent)) {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(e.into());
        }
        Ok(Some(take_path(
            dlg.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?,
        )))
    }
}

fn desktop() -> Result<PathBuf> {
    // SAFETY: the desktop may be redirected (e.g. OneDrive). Use the Shell location.
    let folder = unsafe {
        take_path(SHGetKnownFolderPath(
            &FOLDERID_Desktop,
            KF_FLAG_DEFAULT,
            None,
        )?)
    };
    Ok(folder.join("GitFlux.lnk"))
}

fn menu() -> Result<PathBuf> {
    Ok(
        PathBuf::from(env::var_os("APPDATA").context(i18n::ui().cannot_locate_start_menu)?)
            .join(r"Microsoft\Windows\Start Menu\Programs\GitFlux.lnk"),
    )
}

// Preserve an unrelated shortcut even if it happens to have our display name.
fn change_link(path: &Path, dir: &Path, enabled: bool, changes: &mut Changes) -> Result<()> {
    let exe = dir.join("GitFlux.exe");
    let name = HSTRING::from(path.as_os_str());
    // SAFETY: the caller holds an apartment. GetPath writes to a bounded buffer.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        if path.try_exists()? {
            let mut target = vec![0u16; 32768];
            let ours = path.symlink_metadata()?.is_file()
                && file.Load(&name, STGM_READ).is_ok()
                && link
                    .GetPath(&mut target, null_mut(), SLGP_RAWPATH.0 as u32)
                    .is_ok()
                && paths::same(
                    &PathBuf::from(OsString::from_wide(
                        target.split(|u| *u == 0).next().unwrap_or_default(),
                    )),
                    &exe,
                );
            if !ours {
                ensure!(!enabled, i18n::fmt!(shortcut_exists, path.display()));
                return Ok(());
            }
            if enabled {
                return Ok(());
            }
            changes.links.push((path.to_owned(), Some(fs::read(path)?)));
            fs::remove_file(path)?;
        } else if enabled {
            fs::create_dir_all(
                path.parent()
                    .context(i18n::ui().invalid_shortcut_directory)?,
            )?;
            link.SetPath(&HSTRING::from(exe.as_os_str()))?;
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
            changes.links.push((path.to_owned(), None));
            file.Save(&name, true)?;
        }
    }
    Ok(())
}

pub(super) fn shortcuts(
    dir: &Path,
    previous: Option<&Existing>,
    desktop_on: bool,
    menu_on: bool,
    changes: &mut Changes,
) -> Result<()> {
    let _com = Apartment::enter()?;
    if menu_on || previous.is_some_and(|i| i.menu) {
        change_link(&menu()?, dir, menu_on, changes)
            .context(i18n::ui().cannot_update_start_menu_shortcut)?;
    }
    if desktop_on || previous.is_some_and(|i| i.desktop) {
        change_link(&desktop()?, dir, desktop_on, changes)
            .context(i18n::ui().cannot_update_desktop_shortcut)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_choices_and_ownership() {
        let _com = Apartment::enter().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join("GitFlux.exe"), "fixture").unwrap();
        let desktop = root.join("desktop.lnk");
        let menu = root.join("menu.lnk");
        for (d, m) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut c = Changes::default();
            change_link(&desktop, root, d, &mut c).unwrap();
            change_link(&menu, root, m, &mut c).unwrap();
            assert_eq!((desktop.exists(), menu.exists()), (d, m));
            if d {
                change_link(&desktop, &root.join("other"), false, &mut c).unwrap();
                assert!(desktop.exists());
            }
            c.commit();
        }
    }
}

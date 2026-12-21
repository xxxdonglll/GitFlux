//! Per-user installation. No elevation, machine settings or Git configuration.
use super::*;
use std::io::{Read, Seek, SeekFrom};
use update_core::{FILES, FOOTER};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
};
mod changes;
mod paths;
mod profile;
mod shell;
mod uninstall;
mod wizard;
use changes::Changes;
pub use profile::profile_lease;
const REG: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\GitFlux";
fn message(s: &str, style: u32) -> i32 {
    let text: Vec<_> = s.encode_utf16().chain([0]).collect();
    // SAFETY: both strings are null terminated and live for the duration of the dialog.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            windows_sys::core::w!("GitFlux"),
            style,
        )
    }
}
pub fn error(s: &str) {
    message(s, MB_ICONERROR | MB_OK);
}
fn root() -> Result<PathBuf> {
    Ok(
        PathBuf::from(
            env::var_os("LOCALAPPDATA").context(i18n::ui().cannot_determine_user_folder)?,
        )
        .join("Programs")
        .join("GitFlux"),
    )
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct Existing {
    dir: PathBuf,
    version: String,
    desktop: bool,
    menu: bool,
}

#[derive(Clone)]
struct Options {
    dir: PathBuf,
    previous: Option<Existing>,
    desktop: bool,
    menu: bool,
    repair: bool,
}

impl Options {
    fn new(quiet: bool) -> Result<Self> {
        let previous = paths::registered()?;
        Ok(Self {
            dir: match &previous {
                Some(i) => i.dir.clone(),
                None => root()?,
            },
            desktop: if quiet {
                previous.as_ref().is_some_and(|i| i.desktop)
            } else {
                true
            },
            menu: !quiet || previous.as_ref().is_none_or(|i| i.menu),
            repair: false,
            previous,
        })
    }
    fn action(&self) -> &'static str {
        match &self.previous {
            None => i18n::ui().install,
            Some(i) if i.version != VERSION => i18n::ui().upgrade,
            Some(_) if self.repair => i18n::ui().repair,
            _ => i18n::ui().replace_installation,
        }
    }
}

fn register(options: &Options) -> Result<()> {
    let dir = &options.dir;
    let exe = dir.join("GitFlux.exe");
    let tx = winreg::transaction::Transaction::new()?;
    let (reg, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey_transacted(REG, &tx)?;
    reg.set_value("DesktopShortcut", &u32::from(options.desktop))?;
    reg.set_value("MenuShortcut", &u32::from(options.menu))?;
    reg.set_value("DisplayName", &"GitFlux")?;
    reg.set_value("DisplayVersion", &VERSION)?;
    reg.set_value("SubscriptionCleanup", &1u32)?;
    reg.set_value("Publisher", &"GitFlux Contributors")?;
    reg.set_value("URLInfoAbout", &update_core::REPO)?;
    reg.set_value("InstallLocation", &dir.as_os_str())?;
    reg.set_value("DisplayIcon", &exe.as_os_str())?;
    reg.set_value(
        "UninstallString",
        &format!("\"{}\" --uninstall", exe.display()),
    )?;
    reg.set_value(
        "QuietUninstallString",
        &format!("\"{}\" --uninstall --silent", exe.display()),
    )?;
    reg.set_value("NoModify", &1u32)?;
    reg.set_value("NoRepair", &1u32)?;
    drop(reg);
    tx.commit()?;
    Ok(())
}

pub fn refresh_version(dir: &Path, v: &str) -> Result<()> {
    if let Ok(key) =
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(REG, KEY_READ | KEY_WRITE)
        && let Ok(location) = key.get_value::<String, _>("InstallLocation")
        && paths::same(Path::new(&location), dir)
    {
        key.set_value("DisplayVersion", &v)?;
    }
    Ok(())
}

// Legacy in-app upgrades only replace the version folder. Point Windows at
// the signed desktop image that contains the new removal dialog. No changes
// to portable copies, current installers or an unrelated installation.
pub fn ensure_cleanup_entry(layout: &Install) -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(key) = hkcu.open_subkey(REG) else {
        return Ok(());
    };
    let root: PathBuf = key.get_value::<String, _>("InstallLocation")?.into();
    if !paths::same(&root, &layout.0)
        || key.get_value::<u32, _>("SubscriptionCleanup").ok() == Some(1)
    {
        return Ok(());
    }
    let _gate = setup_lock()?;
    let exe = layout.version_dir(VERSION)?.join("GitFlux.exe");
    ensure!(
        layout.current()? == VERSION && paths::same(&exe, &env::current_exe()?),
        i18n::ui().cannot_determine_installed_version
    );
    layout.verify_current()?;
    let tx = winreg::transaction::Transaction::new()?;
    let reg = hkcu.open_subkey_transacted_with_flags(REG, &tx, KEY_READ | KEY_WRITE)?;
    ensure!(
        paths::same(
            Path::new(&reg.get_value::<String, _>("InstallLocation")?),
            &root
        ),
        i18n::ui().installation_folder_changed
    );
    let command = format!("\"{}\" --uninstall-current", exe.display());
    reg.set_value("UninstallString", &command)?;
    reg.set_value("QuietUninstallString", &format!("{command} --silent"))?;
    drop(reg);
    tx.commit()?;
    Ok(())
}

pub fn uninstall_current() -> Result<()> {
    i18n::set_language(platform::Preferences::load().language);
    let args: Vec<_> = env::args_os().skip(2).collect();
    let purge = uninstall::flags(&args)?;
    let registered = paths::registered()?.context(i18n::ui().gitflux_installation_missing)?;
    let layout = Install(registered.dir.clone());
    let exe = layout.version_dir(VERSION)?.join("GitFlux.exe");
    ensure!(
        registered.version == VERSION && paths::same(&exe, &env::current_exe()?),
        i18n::ui().registered_version_mismatch
    );
    layout.verify_current()?;
    if args.iter().any(|s| s == "--silent") {
        uninstall::remove(&registered, purge, |_| {})
    } else {
        wizard::uninstall(registered)
    }
}

struct Package {
    file: File,
    release: Release,
    offset: u64,
}
impl Package {
    fn read(mut exe: File) -> Result<Self> {
        exe.seek(SeekFrom::End(-16))?;
        let mut len = [0; 8];
        exe.read_exact(&mut len)?;
        let n = u64::from_le_bytes(len);
        ensure!(n <= 32768, i18n::ui().damaged_installation_manifest);
        let manifest = exe.seek(SeekFrom::End(-80 - n as i64))?;
        let mut bytes = vec![0; n as usize];
        let mut sig = [0; 64];
        exe.read_exact(&mut bytes)?;
        exe.read_exact(&mut sig)?;
        let release = Release::parse(&bytes, &sig)?;
        ensure!(
            release.version == VERSION,
            i18n::ui().invalid_installed_version
        );
        let offset = manifest
            .checked_sub(release.length)
            .context(i18n::ui().incomplete_package)?;
        Ok(Self {
            file: exe,
            release,
            offset,
        })
    }
    fn install(&self, options: &Options, step: impl Fn(usize)) -> Result<()> {
        step(0);
        let dir = &options.dir;
        let _gate = setup_lock()?;
        ensure!(
            paths::registered()? == options.previous,
            i18n::ui().setup_record_changed
        );
        paths::check(dir, options.previous.as_ref(), self.release.length)?;
        let created = !dir.try_exists()?;
        let fresh_lock = !dir.join(".gitflux-lock").try_exists()?;
        fs::create_dir_all(dir)?;
        let result = self.write(options, step);
        if result.is_err() && fresh_lock {
            let _ = fs::remove_file(dir.join(".gitflux-lock"));
            if created {
                let _ = fs::remove_dir(dir);
            }
        }
        result
    }
    fn write(&self, options: &Options, step: impl Fn(usize)) -> Result<()> {
        let dir = &options.dir;
        regular_dir(dir)?;
        let layout = Install(dir.clone());
        let lock = layout.lock_file()?;
        lock.try_lock()
            .context(i18n::ui().close_gitflux_and_retry)?;
        ensure!(
            !dir.join(JOURNAL).try_exists()?,
            i18n::ui().finish_previous_update_first
        );
        let work = tempfile::tempdir_in(dir).context(i18n::ui().installation_unwritable)?;
        let mut zip = tempfile::tempfile_in(work.path())?;
        let mut source = self.file.try_clone()?;
        source.seek(SeekFrom::Start(self.offset))?;
        step(1);
        std::io::copy(&mut source.take(self.release.length), &mut zip)?;
        step(2);
        update_core::unpack(zip, &self.release, work.path())?;
        step(3);
        let versions = dir.join("versions");
        let dest = versions.join(VERSION);
        let staged = work.path().join("versions").join(VERSION);
        let mut changes = Changes::default();
        changes.directory(&versions)?;
        changes.directory(&dest)?;
        for name in FILES.into_iter().chain(["receipt.json", "receipt.sig"]) {
            changes.replace(&staged.join(name), &dest.join(name), options.repair)?;
        }
        step(4);
        verify_dir(&dest, VERSION)?;
        for name in ["GitFlux.exe", "current"] {
            changes.replace(&work.path().join(name), &dir.join(name), options.repair)?;
        }
        ensure!(
            layout.current()? == VERSION,
            i18n::ui().cannot_switch_versions
        );
        step(5);
        shell::shortcuts(
            dir,
            options.previous.as_ref(),
            options.desktop,
            options.menu,
            &mut changes,
        )?;
        register(options).context(i18n::ui().setup_registration_failed)?;
        changes.commit();
        Ok(())
    }
}

fn install(file: File, quiet: bool, destination: Option<PathBuf>) -> Result<()> {
    let package = Package::read(file)?;
    let mut options = Options::new(quiet)?;
    if quiet {
        if let Some(path) = destination {
            options.dir = path;
        }
        package.install(&options, |_| {})
    } else {
        wizard::run(package, options)
    }
}
fn user_lock(name: &str) -> Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(env::temp_dir().join(name))
        .context(i18n::ui().cannot_access_gitflux_user_lock)
}
fn setup_lock() -> Result<File> {
    let gate = user_lock("GitFlux-user-setup.lock")?;
    gate.try_lock().context(i18n::ui().setup_busy)?;
    Ok(gate)
}
pub fn run() -> Result<()> {
    i18n::set_language(platform::Preferences::load().language);
    let exe = env::current_exe()?;
    let mut f = File::open(&exe)?;
    let mut footer = [0; 8];
    f.seek(SeekFrom::End(-8))?;
    f.read_exact(&mut footer)?;
    let args: Vec<_> = env::args_os().skip(1).collect();
    let quiet = args.iter().any(|s| s == "--silent");
    ensure!(
        !args.iter().any(|a| a == "--purge-user-data")
            || (&footer != FOOTER && args.first().is_some_and(|a| a == "--uninstall")),
        i18n::ui().cleanup_arguments_require_silent_uninstall
    );
    if &footer == FOOTER {
        let path = args
            .iter()
            .position(|s| s == "--install-dir")
            .map(|i| {
                args.get(i + 1)
                    .map(PathBuf::from)
                    .context(i18n::ui().missing_installation_path)
            })
            .transpose()?;
        return install(f, quiet, path);
    }
    let layout = Install(exe.parent().unwrap().to_path_buf());
    match args.first().and_then(|s| s.to_str()) {
        Some("--uninstall") => {
            let purge = uninstall::flags(&args[1..])?;
            let registered =
                paths::registered()?.context(i18n::ui().gitflux_installation_missing)?;
            ensure!(
                paths::same(&layout.0, &registered.dir)
                    && paths::same(&exe, &registered.dir.join("GitFlux.exe")),
                i18n::ui().unregistered_installer
            );
            drop(f);
            if quiet {
                uninstall::remove(&registered, purge, |_| {})
            } else {
                wizard::uninstall(registered)
            }
        }
        Some("--apply") if args.len() == 4 => layout.apply(
            &args[1].to_string_lossy(),
            &args[2].to_string_lossy(),
            &args[3].to_string_lossy(),
        ),
        _ => layout.start(&args),
    }
}

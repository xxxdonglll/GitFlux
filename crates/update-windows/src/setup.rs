//! Per-user installation. No elevation, machine settings or Git configuration.
use super::*;
use std::{
    io::{Read, Seek, SeekFrom},
    os::windows::process::CommandExt,
};
use update_core::{FILES, FOOTER};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_YESNO, MessageBoxW,
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE},
};
mod changes;
mod paths;
mod shell;
mod wizard;
use changes::Changes;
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
        PathBuf::from(env::var_os("LOCALAPPDATA").context("无法确定用户目录")?)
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
            None => "安装",
            Some(i) if i.version != VERSION => "升级",
            Some(_) if self.repair => "修复",
            _ => "覆盖安装",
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
    reg.set_value("Publisher", &"GitFlux Contributors")?;
    reg.set_value("URLInfoAbout", &update_core::REPO)?;
    reg.set_value("InstallLocation", &dir.as_os_str())?;
    reg.set_value("DisplayIcon", &exe.as_os_str())?;
    reg.set_value(
        "UninstallString",
        &format!("\"{}\" --uninstall", exe.display()),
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
        ensure!(n <= 32768, "安装清单损坏");
        let manifest = exe.seek(SeekFrom::End(-80 - n as i64))?;
        let mut bytes = vec![0; n as usize];
        let mut sig = [0; 64];
        exe.read_exact(&mut bytes)?;
        exe.read_exact(&mut sig)?;
        let release = Release::parse(&bytes, &sig)?;
        ensure!(release.version == VERSION, "安装版本异常");
        let offset = manifest
            .checked_sub(release.length)
            .context("安装包不完整")?;
        Ok(Self {
            file: exe,
            release,
            offset,
        })
    }
    fn install(&self, options: &Options, step: impl Fn(usize)) -> Result<()> {
        step(0);
        let dir = &options.dir;
        let guard = env::temp_dir().join("GitFlux-user-setup.lock");
        let gate = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(guard)?;
        gate.try_lock().context("另一个安装程序正在运行")?;
        ensure!(
            paths::registered()? == options.previous,
            "安装记录已更改，请重新打开安装向导"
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
        lock.try_lock().context("请关闭 GitFlux 后重试")?;
        ensure!(!dir.join(JOURNAL).try_exists()?, "请先完成上次更新");
        let work = tempfile::tempdir_in(dir).context("安装目录不可写或空间不足")?;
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
        ensure!(layout.current()? == VERSION, "无法切换当前版本");
        step(5);
        shell::shortcuts(
            dir,
            options.previous.as_ref(),
            options.desktop,
            options.menu,
            &mut changes,
        )?;
        register(options).context("无法登记当前用户的安装信息")?;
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
fn uninstall(quiet: bool, expected: &Path) -> Result<()> {
    let installed = paths::registered()?.context("没有找到已安装的 GitFlux")?;
    let dir = installed.dir.clone();
    ensure!(paths::same(&dir, expected), "安装位置已变化，请重新卸载");
    regular_dir(&dir)?;
    let layout = Install(dir.clone());
    let current = layout.current()?;
    ensure!(
        current == installed.version,
        "安装记录与当前版本不符，请先修复"
    );
    let lock = layout.lock_file()?;
    wait_lock(&lock)?;
    ensure!(!dir.join(JOURNAL).try_exists()?, "请等待更新完成");
    let versions = dir.join("versions");
    regular_dir(&versions)?;
    let mut changes = Changes::default();
    shell::shortcuts(&dir, Some(&installed), false, false, &mut changes)?;
    // Only delete explicitly managed names, never arbitrary files or user repositories.
    for entry in versions.read_dir()? {
        let p = entry?.path();
        if stable(&p.file_name().unwrap().to_string_lossy()).is_err() || regular_dir(&p).is_err() {
            continue;
        }
        if p.file_name() != Some(current.as_ref()) {
            let Ok(receipt) = fs::read(p.join("receipt.json")) else {
                continue;
            };
            let Ok(sig) = fs::read(p.join("receipt.sig")) else {
                continue;
            };
            let Ok(info) = update_core::signed::<update_core::Receipt>(&receipt, &sig) else {
                continue;
            };
            if p.file_name() != Some(info.version.as_ref()) {
                continue;
            }
        }
        for name in FILES.into_iter().chain(["receipt.json", "receipt.sig"]) {
            let f = p.join(name);
            if f.try_exists()? {
                fs::remove_file(f)?;
            }
        }
        let _ = fs::remove_dir(p);
    }
    let _ = fs::remove_dir(versions);
    changes.commit();
    for file in ["GitFlux.exe", "current", FAILED, READY] {
        let f = dir.join(file);
        if f.try_exists()? {
            fs::remove_file(f)?;
        }
    }
    drop(lock);
    let _ = fs::remove_file(dir.join(".gitflux-lock"));
    let _ = fs::remove_dir(dir);
    RegKey::predef(HKEY_CURRENT_USER).delete_subkey(REG)?;
    if !quiet {
        message(
            "已卸载 GitFlux。仓库和个人设置已保留。",
            MB_OK | MB_ICONINFORMATION,
        );
    }
    Ok(())
}
pub fn run() -> Result<()> {
    let exe = env::current_exe()?;
    let mut f = File::open(&exe)?;
    let mut footer = [0; 8];
    f.seek(SeekFrom::End(-8))?;
    f.read_exact(&mut footer)?;
    let args: Vec<_> = env::args_os().skip(1).collect();
    let quiet = args.iter().any(|s| s == "--silent");
    if &footer == FOOTER {
        let path = args
            .iter()
            .position(|s| s == "--install-dir")
            .map(|i| args.get(i + 1).map(PathBuf::from).context("缺少安装位置"))
            .transpose()?;
        return install(f, quiet, path);
    }
    let layout = Install(exe.parent().unwrap().to_path_buf());
    match args.first().and_then(|s| s.to_str()) {
        Some("--uninstall") => {
            ensure!(
                paths::registered()?.is_some_and(|i| paths::same(&layout.0, &i.dir)),
                "此目录不是已登记的安装位置"
            );
            if !quiet && message("卸载 GitFlux？仓库和个人设置将保留。", MB_YESNO) != IDYES
            {
                return Ok(());
            }
            let mut tmp = tempfile::Builder::new()
                .prefix("GitFlux-uninstall-")
                .suffix(".exe")
                .tempfile()?;
            f.rewind()?;
            std::io::copy(&mut f, &mut tmp)?;
            let tmp = tmp.into_temp_path();
            let mut cmd = Command::new(&tmp);
            cmd.arg("--remove-installed")
                .arg(&layout.0)
                .current_dir(env::temp_dir());
            if quiet {
                cmd.arg("--silent");
            }
            // The running launcher cannot delete itself. Use a short-lived
            // copy that waits for this process to release the image.
            let path = tmp.keep()?;
            cmd.spawn()?;
            let _ = path;
            Ok(())
        }
        Some("--remove-installed")
            if exe.starts_with(env::temp_dir())
                && exe
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("GitFlux-uninstall-") =>
        {
            std::thread::sleep(Duration::from_millis(600));
            let result = uninstall(quiet, Path::new(args.get(1).context("无安装目录")?));
            let _=Command::new(PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
            .creation_flags(0x08000000).env("GF_TMP",&exe).args(["-NoProfile","-NonInteractive","-Command","Start-Sleep -Seconds 2; Remove-Item -LiteralPath $env:GF_TMP -ErrorAction SilentlyContinue"]).spawn();
            result
        }
        Some("--apply") if args.len() == 4 => layout.apply(
            &args[1].to_string_lossy(),
            &args[2].to_string_lossy(),
            &args[3].to_string_lossy(),
        ),
        _ => layout.start(&args),
    }
}

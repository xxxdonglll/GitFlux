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
    enums::{HKEY_CURRENT_USER, KEY_WRITE},
};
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
fn shortcut() -> Result<PathBuf> {
    Ok(
        PathBuf::from(env::var_os("APPDATA").context("无法定位开始菜单")?)
            .join(r"Microsoft\Windows\Start Menu\Programs\GitFlux.lnk"),
    )
}
fn register(dir: &Path, v: &str) -> Result<()> {
    let exe = dir.join("GitFlux.exe");
    let shell = PathBuf::from(env::var_os("SystemRoot").context("未找到 Windows")?)
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let link = shortcut()?;
    fs::create_dir_all(link.parent().unwrap())?;
    let status=Command::new(shell).creation_flags(0x08000000)
        .env("GF_LINK",link).env("GF_EXE",&exe)
        .args(["-NoProfile","-NonInteractive","-Command",
        "$ErrorActionPreference='Stop'; $l=(New-Object -ComObject WScript.Shell).CreateShortcut($env:GF_LINK); $l.TargetPath=$env:GF_EXE; $l.WorkingDirectory=[IO.Path]::GetDirectoryName($env:GF_EXE); $l.Save()"]).status()?;
    ensure!(status.success(), "创建开始菜单快捷方式失败");
    let (reg, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(REG)?;
    reg.set_value("DisplayName", &"GitFlux")?;
    reg.set_value("DisplayVersion", &v)?;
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
    Ok(())
}
pub fn refresh_version(dir: &Path, v: &str) -> Result<()> {
    if dir == root()?
        && let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(REG, KEY_WRITE)
    {
        k.set_value("DisplayVersion", &v)?;
    }
    Ok(())
}
fn install(mut exe: File, quiet: bool) -> Result<()> {
    exe.seek(SeekFrom::End(-16))?;
    let mut len = [0; 8];
    exe.read_exact(&mut len)?;
    let n = u64::from_le_bytes(len);
    ensure!(n <= 32768, "安装清单损坏");
    exe.seek(SeekFrom::End(-80 - n as i64))?;
    let mut bytes = vec![0; n as usize];
    let mut sig = [0; 64];
    exe.read_exact(&mut bytes)?;
    exe.read_exact(&mut sig)?;
    let r = Release::parse(&bytes, &sig)?;
    ensure!(r.version == VERSION, "安装版本异常");
    let dir = root()?;
    if !quiet
        && message(
            &format!(
                "安装 GitFlux {} · Windows x64\n\n安装至 {}\n将创建开始菜单快捷方式，仅供当前用户使用。\n\n请先安装 Git for Windows。继续安装吗？",
                r.version,
                dir.display()
            ),
            MB_ICONINFORMATION | MB_YESNO,
        ) != IDYES
    {
        return Ok(());
    }
    fs::create_dir_all(&dir)?;
    regular_dir(&dir)?;
    let layout = Install(dir.clone());
    let l = layout.lock_file()?;
    l.try_lock().context("请关闭 GitFlux 后重试")?;
    ensure!(!dir.join(JOURNAL).try_exists()?, "请先完成上次更新");
    if dir.join("current").try_exists()? {
        ensure!(
            stable(&layout.current()?)? <= stable(&r.version)?,
            "已安装更高版本"
        );
    } else {
        ensure!(
            !dir.join("GitFlux.exe").try_exists()?,
            "目标位置已有其他程序"
        );
    }
    let work = tempfile::tempdir_in(&dir)?;
    let mut zip = tempfile::tempfile_in(work.path())?;
    exe.seek(SeekFrom::End(-80 - n as i64 - r.length as i64))?;
    std::io::copy(&mut exe.take(r.length), &mut zip)?;
    update_core::unpack(zip, &r, work.path())?;
    fs::create_dir_all(dir.join("versions"))?;
    let target = layout.version_dir(&r.version)?;
    if target.try_exists()? {
        regular_dir(&target)?;
        verify_dir(&target, &r.version).context("安装目录已存在损坏的同名版本，请卸载后重试")?;
    } else {
        fs::rename(work.path().join("versions").join(&r.version), &target)?;
    }
    fs::rename(work.path().join("GitFlux.exe"), dir.join("GitFlux.exe"))?;
    atomic(&dir.join("current"), r.version.as_bytes())?;
    register(&dir, &r.version)?;
    drop(l);
    if !quiet
        && message(
            "安装完成。现在启动 GitFlux 吗？",
            MB_ICONINFORMATION | MB_YESNO,
        ) == IDYES
    {
        layout.start(&[])?;
    }
    Ok(())
}
fn uninstall(quiet: bool) -> Result<()> {
    let dir = root()?;
    regular_dir(&dir)?;
    let layout = Install(dir.clone());
    let _ = layout.current()?;
    let lock = layout.lock_file()?;
    wait_lock(&lock)?;
    ensure!(!dir.join(JOURNAL).try_exists()?, "请等待更新完成");
    let versions = dir.join("versions");
    regular_dir(&versions)?;
    // Only delete explicitly managed names, never arbitrary files or user repositories.
    for entry in versions.read_dir()? {
        let p = entry?.path();
        if stable(&p.file_name().unwrap().to_string_lossy()).is_err() || regular_dir(&p).is_err() {
            continue;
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
    let _ = fs::remove_file(shortcut()?);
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
        return install(f, quiet);
    }
    let layout = Install(exe.parent().unwrap().to_path_buf());
    match args.first().and_then(|s| s.to_str()) {
        Some("--uninstall") if layout.0 == root()? => {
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
            cmd.arg("--remove-installed").current_dir(env::temp_dir());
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
            let result = uninstall(quiet);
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

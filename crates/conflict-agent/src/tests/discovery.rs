use super::*;

// Called only in the child process with isolated paths.
pub(super) fn versions(base: &Path, bytes: &[u8; 128]) -> Result<()> {
    let kind = Kind::Codex;
    let mut prefs = AiPreferences::default();
    let desktop = base.join("OpenAI/Codex/bin/build1/codex.exe");
    let second = base.join("OpenAI/Codex/bin/build2/codex.exe");
    fs::create_dir_all(desktop.parent().unwrap())?;
    fs::create_dir_all(second.parent().unwrap())?;
    for (index, file) in [&desktop, &second].into_iter().enumerate() {
        let mut exe = *bytes;
        exe[127] = index as u8 + 1;
        fs::write(file, exe)?;
    }
    let list = kind.candidates(&prefs, None)?;
    ensure!(list.len() == 3);
    let alternative = list.last().unwrap();
    alternative.remember(&mut prefs);
    let selected = kind.detect(&prefs, None)?.unwrap();
    ensure!(selected.path == alternative.path && !selected.trusted(&prefs));
    kind.select(&mut prefs, Some(second.clone()), None);
    ensure!(kind.detect(&prefs, None)?.unwrap().path == second);
    fs::remove_file(second)?;
    let (broken, others) = kind.settings_scan(&prefs, None, &|| false);
    ensure!(broken.is_err() && others.len() == 2);
    ensure!(kind.detect(&prefs, None).unwrap_err().to_string() == i18n::ui().agent_path_missing);
    junctions(base, bytes)
}

fn junctions(base: &Path, bytes: &[u8; 128]) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let cli = base.join("Programs/OpenAI/Codex/bin");
    let current = base.join(".codex/packages/standalone/current");
    let release = base.join(".codex/packages/standalone/releases/0.171.0-x86_64-pc-windows-msvc");
    let bin = release.join("bin");
    let outside = base.join("other");
    fs::create_dir_all(cli.parent().unwrap())?;
    fs::create_dir_all(&bin)?;
    fs::create_dir(&outside)?;
    fs::write(bin.join("codex.exe"), bytes)?;
    fs::write(outside.join("codex.exe"), bytes)?;
    let shell = PathBuf::from(std::env::var_os("SystemRoot").context("SystemRoot")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let link = |alias: &Path, dest: &Path| -> Result<()> {
        let status = std::process::Command::new(&shell).creation_flags(0x08000000)
            .args(["-NoProfile","-NonInteractive","-Command","New-Item -ItemType Junction -Path $env:GF_LINK -Target $env:GF_TARGET -ErrorAction Stop | Out-Null"])
            .env("GF_LINK",alias).env("GF_TARGET",dest).status()?;
        ensure!(status.success());
        Ok(())
    };
    link(&current, &release)?;
    link(&cli, &current.join("bin"))?;
    let mut prefs = AiPreferences::default();
    Kind::Codex.select(&mut prefs, Some(cli.join("codex.exe")), None);
    let p = Kind::Codex.detect(&prefs, None)?.unwrap();
    ensure!(p.path == bin.join("codex.exe") && p.version_label() == "0.171.0" && p.entry_current());
    ensure!(Kind::Codex.detect(&prefs, Some(&release)).is_err());
    fs::remove_dir(&cli)?;
    link(&cli, &outside)?;
    ensure!(!p.entry_current() && Kind::Codex.detect(&prefs, None).is_err());
    fs::remove_dir(cli)?;
    fs::remove_dir(current)?;
    ensure!(
        crate::discovery::resolve(Path::new(r"\\invalid.invalid\blocked\codex.exe"), None).is_err()
    );
    Ok(())
}

#[test]
fn npm_is_data_only_and_trust_covers_runtime_dependencies() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let shim = root.join("dsh.cmd");
    let marker = root.join("must-not-run");
    fs::write(&shim, format!("@echo unsafe > \"{}\"", marker.display()))?;
    let kind = Kind::Dsh;
    let mut prefs = AiPreferences::default();
    kind.select(&mut prefs, Some(shim), None);
    ensure!(kind.detect(&prefs, None).unwrap_err().to_string() == i18n::ui().agent_runtime_missing);
    let base = root.join("node_modules/@deepseek-ai/dsh");
    let entry = base.join("lib/bin.js");
    let dep = base.join("node_modules/example/main.js");
    fs::create_dir_all(entry.parent().unwrap())?;
    fs::create_dir_all(dep.parent().unwrap())?;
    fs::write(&entry, "export function runCli() {}")?;
    fs::write(&dep, "abc")?;
    let manifest = base.join("package.json");
    fs::write(
        &manifest,
        r#"{"name":"@deepseek-ai/dsh","version":"0.2.2-rc.5","bin":{"dsh":"lib/bin.js"}}"#,
    )?;
    let node = root.join("node.exe");
    let mut bytes = [0u8; 128];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 64;
    bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    fs::write(&node, bytes)?;
    ensure!(kind.detect(&prefs, Some(root)).is_err());
    EVENTS.with(|events| events.borrow_mut().clear());
    let p = kind.detect(&prefs, None)?.unwrap();
    ensure!(
        p.is_node() && !p.trusted(&prefs) && p.path == entry && p.version_label() == "0.2.2-rc.5"
    );
    EVENTS.with(|events| assert_eq!(*events.borrow(), ["inspect"]));
    kind.select(&mut prefs, Some(entry), Some(p.approval()));
    let p = Program::verified(kind, &prefs, None)?;
    ensure!(p.native_allowed());
    let private = tempfile::tempdir()?;
    p.stage(private.path(), &|| false)?;
    ensure!(private.path().join("dsh/lib/bin.js").is_file());
    ensure!(!private.path().join("dsh.cmd").exists());
    let changed = p.watch_package()?;
    ensure!(!changed());
    fs::write(&dep, "xyz")?;
    for _ in 0..100 {
        if changed() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    ensure!(changed());
    ensure!(!p.unchanged(&|| false)? && Program::verified(kind, &prefs, None).is_err());
    fs::write(&dep, "abc")?;
    bytes[127] = 1;
    fs::write(node, bytes)?;
    ensure!(!p.unchanged(&|| false)? && Program::verified(kind, &prefs, None).is_err());
    fs::write(
        manifest,
        r#"{"name":"unrelated","version":"1","bin":{"dsh":"lib/bin.js"}}"#,
    )?;
    ensure!(kind.detect(&prefs, None).is_err());
    ensure!(kind.scan(&prefs, None, &|| true).is_err());
    ensure!(!marker.exists());
    Ok(())
}

#[test]
#[ignore = "Local inventory only. Requires installed Codex and DSH, no model or login."]
fn offline_discovery() -> Result<()> {
    for kind in [Kind::Codex, Kind::Dsh] {
        EVENTS.with(|events| events.borrow_mut().clear());
        let programs =
            kind.candidates(&AiPreferences::default(), Some(&std::env::current_dir()?))?;
        ensure!(!programs.is_empty());
        for p in programs {
            println!(
                "{} · {} · signed={} · node={} · {}",
                kind.label(),
                p.version_label(),
                p.signed(),
                p.is_node(),
                p.path.display()
            );
        }
        EVENTS.with(|events| assert!(events.borrow().iter().all(|s| *s == "inspect")));
    }
    Ok(())
}

#[test]
fn desktop_cli_is_staged_with_its_own_runtime() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path();
    let shim = dir.join("resources/runtime/cli/bin/dsh.cmd");
    fs::create_dir_all(shim.parent().unwrap())?;
    fs::write(&shim, "never execute a launcher")?;
    let mut prefs = AiPreferences::default();
    Kind::Dsh.select(&mut prefs, Some(shim), None);
    let mut bytes = [0; 128];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 64;
    bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    fs::write(dir.join("DeepSeek Harness.exe"), bytes)?;
    ensure!(
        Kind::Dsh.detect(&prefs, None).unwrap_err().to_string() == i18n::ui().agent_runtime_missing
    );
    let resources = dir.join("resources/app.asar");
    fs::write(&resources, "synthetic package")?;
    fs::write(dir.join("personal.json"), "should not be staged")?;
    let p = Kind::Dsh.detect(&prefs, None)?.unwrap();
    ensure!(p.is_desktop() && !p.trusted(&prefs) && !p.is_node());
    Kind::Dsh.select(&mut prefs, Some(p.path.clone()), Some(p.approval()));
    let p = Program::verified(Kind::Dsh, &prefs, None)?;
    let stage = tempfile::tempdir()?;
    p.stage(stage.path(), &|| false)?;
    ensure!(stage.path().join("resources/app.asar").exists());
    ensure!(!stage.path().join("personal.json").exists());
    ensure!(
        !stage
            .path()
            .join("resources/runtime/cli/bin/dsh.cmd")
            .exists()
    );
    fs::write(resources, "changed package")?;
    ensure!(Program::verified(Kind::Dsh, &prefs, None).is_err());
    Ok(())
}

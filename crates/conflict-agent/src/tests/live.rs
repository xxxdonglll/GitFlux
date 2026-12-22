//! Manual, billed interoperability test. Files, environment and Git identity are synthetic.
use super::*;
use repo_session::{Cancel, PreviewOptions, Repository};
use std::{process::Command, time::Instant};

#[test]
#[ignore = "Downloads the selected pinned release to an explicitly isolated local profile."]
fn install_selected() -> Result<()> {
    let base = PathBuf::from(std::env::var_os("GITFLUX_TEST_INSTALL").context("test profile")?);
    ensure!(base.is_absolute() && profile()? == base.join("GitFlux/ConflictAgents"));
    let kind = if std::env::var_os("GITFLUX_TEST_DSH").is_some() {
        Kind::Dsh
    } else {
        Kind::Codex
    };
    let ai = AiPreferences::default();
    let path = kind.installed_path()?;
    if !path.exists() {
        ensure!(kind.install(None, &|| true).is_err() && !path.exists());
    }
    let tool = kind.install(None, &|| false)?;
    let created = path.metadata()?.modified()?;
    ensure!(tool.official() && tool.path == path);
    ensure!(Program::verified(kind, &ai, None)?.path == path);
    kind.install(None, &|| false)?;
    ensure!(created == path.metadata()?.modified()?);
    println!(
        "{} {} installed, detected and reused",
        kind.label(),
        kind.version()
    );
    Ok(())
}

#[test]
#[ignore = "Requires explicit opt-in. Check the DSH catalog without sending a prompt."]
fn live_catalog() -> Result<()> {
    let program = live_program()?;
    ensure!(program.kind == Kind::Dsh, "DSH only");
    let account = program.credentials(&|| false)?.identity()?;
    let mut session = Session::start(&program, Mode::Model(&account), &|| false)?;
    let res = session.rpc.dsh_session(&session.workspace(), &|| false)?;
    let options = res["configOptions"].as_array().context("no catalog")?;
    let mut account = false;
    for option in options.iter().filter(|o| o["id"] == "model") {
        for group in option["options"].as_array().context("no options")? {
            if matches!(
                group["group"].as_str(),
                Some("deepseek-account" | "deepseek-official")
            ) {
                account |= group["group"] == "deepseek-account";
                println!("Route {}", group["group"]);
                if let Some(models) = group["options"].as_array() {
                    for m in models {
                        if let Some(name) = m["value"]
                            .as_str()
                            .and_then(|s| serde_json::from_str::<[&str; 2]>(s).ok())
                            .map(|v| v[1])
                            .filter(|n| {
                                n.starts_with("deepseek-")
                                    && n.len() < 64
                                    && n.chars()
                                        .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
                            })
                        {
                            println!("Model {name}");
                        }
                    }
                }
            }
        }
    }
    session.rpc.call(
        "session/close",
        json!({"sessionId":res["sessionId"]}),
        &|| false,
    )?;
    session.close()?;
    ensure!(account, "No signed-in DSH models");
    Ok(())
}

#[test]
#[ignore = "Requires explicit opt-in. Sends only a synthetic two-line conflict to the selected account."]
fn live_conflict() -> Result<()> {
    let program = live_program()?;
    let root = tempfile::tempdir()?;
    let path = root.path().join("临时 merge");
    fs::create_dir(&path)?;
    let git = |args: &[&str]| -> Result<Vec<u8>> {
        let result = Command::new("git")
            .args([
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=NUL",
                "-c",
                "user.name=GitFlux Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .current_dir(&path)
            .output()?;
        ensure!(
            result.status.success() == (args[0] != "merge"),
            "Unexpected Git result for {}",
            args[0]
        );
        Ok(result.stdout)
    };
    let file = path.join("display.ini");
    git(&["init", "-b", "main"])?;
    fs::write(&file, "width=800\nheight=600\n")?;
    git(&["add", "display.ini"])?;
    git(&["commit", "-m", "Set initial dimensions"])?;
    git(&["checkout", "-b", "height"])?;
    fs::write(&file, "width=800\nheight=720\n")?;
    git(&["commit", "-am", "Increase height to 720"])?;
    git(&["checkout", "main"])?;
    fs::write(&file, "width=1280\nheight=600\n")?;
    git(&["commit", "-am", "Increase width to 1280"])?;
    git(&["merge", "height"])?;
    let snapshot = || -> Result<_> {
        Ok((
            git(&["rev-parse", "HEAD"])?,
            git(&["ls-files", "-s"])?,
            fs::read(&file)?,
        ))
    };
    let before = snapshot()?;
    ensure!(
        !git(&["ls-files", "-u"])?.is_empty(),
        "Fixture requires a real conflict"
    );
    let repo = Repository::open(&path, &platform::system_git())?;
    let c = Cancel::default();
    let recovery = Recovery::default();
    let stamp = repo.conflict_stamp(&c)?;
    let status = repo.status(&c)?;
    recovery.open(&path, &program, "synthetic/Git", &stamp, false, &|| false)?;
    let now = Instant::now();
    let source = repo.clone();
    let original = stamp.clone();
    let start = now;
    let agent = Agent::new(
        program.clone(),
        recovery.clone(),
        move || {
            ensure!(
                source.conflict_stamp(&Cancel::default())? == original,
                "Fixture changed"
            );
            Ok(())
        },
        move |event| match event {
            Event::Model(model) => println!("Model {model}, {} ms", start.elapsed().as_millis()),
            Event::Status(_) => println!("Process event, {} ms", start.elapsed().as_millis()),
        },
    );
    let preview = || {
        repo.preview_conflicts(
            &status,
            None,
            PreviewOptions {
                model: &agent,
                access: ai_core::RepoAccess::Git,
                checks: &Default::default(),
                cancel: &c,
                observer: &|_| {},
            },
        )
    };
    let plan = preview();
    let closed = agent.finish();
    ensure!(snapshot()? == before, "Source changed before approval");
    closed?;
    let plan = plan?;
    ensure!(
        plan.can_apply() && plan.skipped().is_empty(),
        "No verified proposal"
    );
    let diff = plan.diff(0, 0).context("No preview")?;
    // Git can retain both desired lines as context and only remove the
    // conflict markers and superseded values. Check the resulting side.
    let right: Vec<_> = diff
        .lines()
        .filter_map(|l| l.strip_prefix(['+', ' ']))
        .filter(|l| !l.starts_with("++ "))
        .collect();
    ensure!(
        right == ["width=1280", "height=720"],
        "Unexpected synthetic result"
    );
    println!(
        "Preview verified. Original HEAD, index stages and worktree unchanged, {} ms",
        now.elapsed().as_millis()
    );
    drop(plan);
    recovery.open(&path, &program, "synthetic/Git", &stamp, true, &|| false)?;
    let cached = preview()?;
    agent.finish()?;
    ensure!(
        cached.diff(0, 0).as_deref() == Some(&diff) && snapshot()? == before,
        "Replay mismatch"
    );
    let mut steps = Vec::new();
    repo.apply_conflict_preview_observed(cached, |round, done| {
        steps.push((round, done));
        recovery.applying(round, done)
    })
    .result?;
    ensure!(
        steps == [(1, false), (1, true)] && git(&["ls-files", "-u"])?.is_empty(),
        "Incorrect replay"
    );
    ensure!(
        fs::read_to_string(file)?.replace("\r\n", "\n") == "width=1280\nheight=720\n",
        "Invalid merge"
    );
    recovery.clear()?;
    println!(
        "{} {} OK. Replayed preview, applied exactly once, no unmerged stages. {} ms",
        program.kind.label(),
        program.kind.version(),
        now.elapsed().as_millis()
    );
    Ok(())
}

#[test]
#[ignore = "Requires a caller-selected real tool. No login, network or model."]
fn redirected_profiles() -> Result<()> {
    let program =
        PathBuf::from(std::env::var_os("GITFLUX_TEST_AGENT").context("select executable")?);
    ensure!(program.is_absolute());
    let scratch = tempfile::tempdir()?;
    let deep = scratch
        .path()
        .join("隔离 用户")
        .join("a".repeat(155))
        .join("b".repeat(155));
    fs::create_dir_all(&deep)?;
    for user in [false, true] {
        let mut child = Command::new(std::env::current_exe()?);
        child
            .args([
                "--exact",
                "tests::offline_handshake",
                "--ignored",
                "--nocapture",
            ])
            .env("LOCALAPPDATA", &deep)
            .env("TEMP", &deep)
            .env("TMP", &deep)
            .env_remove("DEEPSEEK_API_KEY");
        if user {
            child
                .env("USERPROFILE", &deep)
                .env("APPDATA", &deep)
                .env("HOME", &deep);
        }
        let output = child.output()?;
        ensure!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "redirected user={user}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        ensure!(!deep.join("GitFlux/ConflictAgents/runs").exists());
        println!(
            "Redirected user={user}, {} UTF-16 units, handshake and cleanup OK",
            deep.to_string_lossy().encode_utf16().count()
        );
    }
    scratch.close()?;
    Ok(())
}

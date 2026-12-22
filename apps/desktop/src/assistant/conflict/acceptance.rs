//! Explicitly opted-in built-in DeepSeek integration. Never open an existing project.
use super::{
    AiService, Cancel, Kind, PreviewOptions, Program, Repository, Restart, native, provider,
};
use anyhow::{Result, ensure};
use std::{fs, process::Command};

#[test]
#[ignore = "Requires separate opt-in for the built-in DeepSeek key. Uses synthetic content only."]
fn builtin_deepseek_synthetic_only() -> Result<()> {
    ensure!(std::env::var("GITFLUX_TEST_BUILTIN_DEEPSEEK").as_deref() == Ok("synthetic-only"));
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("合成 merge");
    fs::create_dir(&path)?;
    let git = |args: &[&str]| -> Result<Vec<u8>> {
        let out = Command::new("git")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .args([
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=NUL",
                "-c",
                "core.autocrlf=false",
                "-c",
                "user.name=QA",
                "-c",
                "user.email=qa@example.invalid",
            ])
            .args(args)
            .current_dir(&path)
            .output()?;
        ensure!(
            out.status.success() != (args[0] == "merge"),
            "Unexpected status for {}",
            args[0]
        );
        Ok(out.stdout)
    };
    git(&["init", "-b", "main"])?;
    let file = path.join("display.ini");
    fs::write(&file, "width=800\nheight=600\n")?;
    git(&["add", "display.ini"])?;
    git(&["commit", "-m", "Set display size"])?;
    git(&["checkout", "-b", "height"])?;
    fs::write(&file, "width=800\nheight=720\n")?;
    git(&["commit", "-am", "Increase height"])?;
    git(&["checkout", "main"])?;
    fs::write(&file, "width=1280\nheight=600\n")?;
    git(&["add", "display.ini"])?;
    let c = Cancel::default();
    let repo = Repository::open(&path, &native::system_git())?;
    let prefs = native::AiPreferences {
        dsh_path: Some(tmp.path().join("absent.exe")),
        ..Default::default()
    };
    ensure!(Program::verified(Kind::Dsh, &prefs, Some(&path)).is_err());
    let bound = native::credentials::read()?.is_some();
    ensure!(bound, "Missing built-in DeepSeek binding");
    let model = provider(AiService::DeepSeek, &prefs, &c)?;
    let summary = repo.generate_message(&repo.status(&c)?, false, model.as_ref(), &c)?;
    ensure!(!summary.message.trim().is_empty());
    println!("Commit description returned with Agent unavailable");
    drop(model);
    git(&["commit", "-m", "Increase width"])?;
    git(&["merge", "height"])?;
    let before = repo.conflict_stamp(&c)?;
    ensure!(Restart::Retry.route(false, bound, false) == Some(false));
    ensure!(
        Restart::SwitchToBuiltin
            .route(false, bound, false)
            .is_none()
    );
    ensure!(Restart::SwitchToBuiltin.route(false, bound, true) == Some(true));
    let fallback = provider(AiService::DeepSeek, &prefs, &c)?;
    let plan = repo.preview_conflicts(
        &repo.status(&c)?,
        None,
        PreviewOptions {
            model: fallback.as_ref(),
            access: ai_core::RepoAccess::Git,
            checks: &Default::default(),
            cancel: &c,
            observer: &|_| {},
        },
    )?;
    ensure!(repo.conflict_stamp(&c)? == before && plan.can_apply());
    repo.apply_conflict_preview(plan).result?;
    ensure!(git(&["ls-files", "-u"])?.is_empty());
    ensure!(fs::read_to_string(&file)?.replace("\r\n", "\n") == "width=1280\nheight=720\n");
    println!("Confirmed built-in conflict preview, original intact, staged 1280x720");
    Ok(())
}

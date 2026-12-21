//! Reproduce the same workflows against two builds. Only write to a freshly
//! created, private clone. No network, credentials or user checkout required.
use anyhow::{Context, Result, ensure};
use git_model::{Action, Query, SyncRequest};
use repo_session::{Cancel, Repository, Transfer};
use std::{fs, path::Path, process::Command, time::Instant};

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git").current_dir(root).args(args).output()?;
    ensure!(
        out.status.success(),
        "git {} failed: {}",
        args[0],
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

fn write_cases(path: &Path, rounds: usize) -> Result<()> {
    let exe = platform::system_git();
    let repo = Repository::open(path, &exe)?;
    let reference = git_cli::Git::open(path, &exe)?;
    let cancel = Cancel::default();
    let mut state = repo.status(&cancel)?;
    ensure!(
        state.branch == "main" && state.changed_paths == 0,
        "expected clean fixture"
    );
    let file = path.join("assets/0000/item_000001.txt");
    let original = fs::read(&file)?;
    let run = |name: &str, i: usize, action| -> Result<git_model::Status> {
        let start = Instant::now();
        repo.execute(&action)?;
        let write = ms(start);
        let s = repo.status(&cancel)?;
        let total = ms(start);
        ensure!(
            s == git_read::status(&reference, &cancel)?,
            "status mismatch after {name}"
        );
        println!("{name},{i},{write:.3},{:.3},{total:.3}", total - write);
        Ok(s)
    };
    for i in 1..=rounds {
        fs::write(&file, format!("change {i}\n"))?;
        let dirty = repo.status(&cancel)?;
        ensure!(
            dirty.unstaged.len() == 1 && dirty.unstaged[0].path == "assets/0000/item_000001.txt"
        );
        let staged = run("stage", i, Action::Stage(dirty.unstaged))?;
        ensure!(staged.staged.len() == 1 && staged.unstaged.is_empty());
        let unstaged = run("unstage", i, Action::Unstage(staged.staged))?;
        ensure!(unstaged == repo.status(&cancel)? && unstaged.unstaged.len() == 1);
        fs::write(&file, &original)?;
        for branch in ["alternate", "main"] {
            state = run("switch", i, Action::Switch(branch.to_owned()))?;
            ensure!(state.branch == branch && state.changed_paths == 0);
        }
    }
    for i in 1..=rounds {
        fs::write(&file, format!("commit {i}\n"))?;
        let dirty = repo.status(&cancel)?;
        repo.execute(&Action::Stage(dirty.unstaged))?;
        let expected = repo.status(&cancel)?;
        ensure!(expected.staged.len() == 1);
        state = run(
            "commit",
            i,
            Action::Commit {
                message: format!("sample {i}"),
                amend: false,
                expected: expected.into(),
            },
        )?;
        ensure!(state.changed_paths == 0);
    }
    Ok(())
}

fn clone_fixture(source: &Path, target: &Path, head: &str) -> Result<()> {
    ensure!(
        git(source, &["rev-parse", "HEAD"])? == head,
        "expected a generated fixture"
    );
    fs::create_dir(target)?;
    git(
        target,
        &[
            "-c",
            "core.autocrlf=false",
            "clone",
            "-q",
            "--no-hardlinks",
            "--",
            source.to_str().context("fixture path")?,
            ".",
        ],
    )?;
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "tester@example.invalid"),
        ("core.autocrlf", "false"),
        ("core.hooksPath", "disabled-test-hooks"),
        ("gc.auto", "0"),
        ("commit.gpgsign", "false"),
    ] {
        git(target, &["config", key, value])?;
    }
    git(target, &["remote", "remove", "origin"])?;
    Ok(())
}

fn sync_cases(source: &Path, work: &Path, n: usize) -> Result<()> {
    let path = work.join("local");
    clone_fixture(source, &path, "d8d8f8e3a6702949aec8b8b777f150e7dd5ebe36")?;
    git(work, &["init", "--bare", "-b", "main", "upstream.git"])?;
    let remote = work.join("upstream.git");
    git(
        &path,
        &["remote", "add", "origin", remote.to_str().context("path")?],
    )?;
    git(&path, &["push", "-u", "origin", "main"])?;
    let repo = Repository::open(&path, &platform::system_git())?;
    for i in 1..=n {
        for (name, op) in [
            (
                "fetch",
                SyncRequest::Fetch {
                    remote: "origin".into(),
                    tags: false,
                },
            ),
            (
                "pull",
                SyncRequest::Pull {
                    branch: "main".into(),
                    upstream: "origin/main".into(),
                },
            ),
            (
                "push",
                SyncRequest::Push {
                    branch: "main".into(),
                    upstream: "origin/main".into(),
                    lease: false,
                },
            ),
        ] {
            let start = Instant::now();
            let plan = repo.sync_plan(op)?;
            ensure!(Path::new(plan.endpoint()) == remote);
            let prepared = ms(start);
            repo.synchronize(&plan, &Transfer::default())?;
            let total = ms(start);
            ensure!(git(&remote, &["rev-parse", "main"])? == git(&path, &["rev-parse", "HEAD"])?);
            println!(
                "{name},{i},{prepared:.3},{:.3},{total:.3}",
                total - prepared
            );
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let examples = std::path::absolute(args.next().context("generated samples directory")?)?;
    let work = std::path::absolute(args.next().context("new results directory")?)?;
    let n = args
        .next()
        .context("rounds")?
        .to_string_lossy()
        .parse::<usize>()?;
    ensure!(
        std::env::var("GIT_CONFIG_NOSYSTEM").as_deref() == Ok("1")
            && std::env::var("GIT_CONFIG_GLOBAL").as_deref() == Ok("NUL"),
        "isolate Git configuration"
    );
    fs::create_dir(&work)?;
    ensure!((1..=120).contains(&n), "use 1..120 rounds");
    println!("action,run,first_ms,second_ms,total_ms");
    let path = examples.join("million");
    let repo = Repository::open(&path, &platform::system_git())?;
    let c = Cancel::default();
    let q = Query {
        limit: 2000,
        ..Default::default()
    };
    let mut reference = Vec::new();
    for skip in (0..20000).step_by(2000) {
        reference.extend(repo.history(&Query { skip, ..q.clone() }, &c)?.commits);
    }
    ensure!(reference.len() == 20000);
    for i in 1..=n {
        let start = Instant::now();
        let page = repo.history_window(&q, 20000, Some(&reference[19999].id), &c)?;
        let total = ms(start);
        ensure!(page.commits == reference && page.more);
        println!("deep,{i},{total:.3},0,{total:.3}");
    }
    let paths = [examples.join("daily"), examples.join("million-unindexed")];
    let q = Query {
        limit: 200,
        ..Default::default()
    };
    let mut expected = Vec::new();
    for path in &paths {
        let git = git_cli::Git::open(path, &platform::system_git())?;
        expected.push(git_read::history(&git, &q, &c)?);
    }
    let mut tabs = repo_session::TabHistory::default();
    for i in 0..n * 6 + 2 {
        let start = Instant::now();
        let r = Repository::open(&paths[i % 2], &platform::system_git())?;
        r.clear_previews();
        let open = ms(start);
        tabs.restore(&r);
        let result = r.history(&q, &c)?;
        let total = ms(start);
        ensure!(result == expected[i % 2]);
        tabs.remember(&r);
        if i >= 2 {
            println!("reopen,{i},{open:.3},{:.3},{total:.3}", total - open);
        }
    }
    sync_cases(&examples.join("daily"), &work, n)?;
    let large = work.join("large");
    clone_fixture(
        &examples.join("large"),
        &large,
        "3dd9a009e02ff78f6f3b3ce34389190c275e12b8",
    )?;
    git(&large, &["config", "core.fscache", "true"])?;
    git(&large, &["branch", "alternate", "HEAD~1"])?;
    write_cases(&large, n)
}

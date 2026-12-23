use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

fn bytes(path: &Path) -> u64 {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                bytes(&e.path())
            } else {
                e.metadata().map_or(0, |m| m.len())
            }
        })
        .sum()
}
fn scratch() -> Result<u64> {
    let mut total = bytes(&runs::root()?);
    for item in fs::read_dir(std::env::temp_dir())?.flatten() {
        if item
            .file_name()
            .to_string_lossy()
            .starts_with("gitflux-rehearsal-")
            && item.file_type()?.is_dir()
        {
            total += bytes(&item.path());
        }
    }
    Ok(total)
}
#[test]
#[ignore = "Opt-in real Agent. Interrupt a live response and cancel before the second rebase round."]
fn cancel() -> Result<()> {
    let p = live_program()?;
    let account = p.credentials(&|| false)?.identity()?;
    let mut s = Session::start(&p, Mode::Model(&account), &|| false)?;
    let dir = s.dir.path().to_owned();
    let start = Instant::now();
    let got = Mutex::new(None);
    let res = s.rpc.generate(
        &s.workspace(),
        "Return one JSON object with a list of integers from 1 to 80.",
        &|| got.lock().unwrap().is_some(),
        &|| {
            got.lock().unwrap().get_or_insert_with(Instant::now);
        },
        &|_| Ok(()),
    );
    s.close()?;
    let first = got.into_inner().unwrap().context("No model event")?;
    ensure!(res.is_err() && !dir.exists());
    println!(
        "first response {}ms, cancelled and process closed in {}ms",
        first.duration_since(start).as_millis(),
        first.elapsed().as_millis()
    );
    for count in [0, 96] {
        let f = rebase(count)?;
        let before = f.snapshot()?;
        let done = AtomicBool::new(false);
        let base = scratch()?;
        let (out, peak) = std::thread::scope(|scope| {
            let monitor = scope.spawn(|| {
                let mut peak = 0;
                while !done.load(Ordering::Relaxed) {
                    peak = peak.max(scratch().unwrap_or_default());
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                peak.saturating_sub(base)
            });
            let out = f.preview(&p, RepoAccess::Git, 2);
            done.store(true, Ordering::Relaxed);
            (out, monitor.join().unwrap())
        });
        ensure!(out.is_err() && before == f.snapshot()?);
        println!(
            "{count} assets, sampled peak {peak} bytes, remaining {} bytes",
            scratch()?.saturating_sub(base)
        );
    }
    Ok(())
}

#[test]
#[ignore = "Opt-in real Agent. Terminate the test process after a fixed response and recover in another process."]
fn restart() -> Result<()> {
    let p = live_program()?;
    let r = Recovery::default();
    let req = Request {
        instruction: "Reply with exactly {\"gitflux\":\"ok\"}.",
        data: "{}",
    };
    const CHILD: &str = "GITFLUX_TEST_RESTART";
    if let Some(path) = std::env::var_os(CHILD) {
        let root = PathBuf::from(path);
        ensure!(
            root.parent() == Some(std::env::temp_dir().as_path())
                && root
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("gf-restart-")
        );
        r.open(&root, &p, "test", &Default::default(), false, &|| false)?;
        ensure!(r.retry()?);
        let agent = Agent::new(p, r, || Ok(()), |_| {});
        let res = agent.generate(req, &|| false)?;
        ensure!(reply_object(&res.json)? == json!({"gitflux":"ok"}));
        // No destructors: exercise the Job close, lease sweep and persisted reply.
        std::process::exit(71)
    }
    let root = tempfile::Builder::new().prefix("gf-restart-").tempdir()?;
    let child = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "tests::acceptance::resilience::restart",
            "--ignored",
            "--nocapture",
        ])
        .env(CHILD, root.path())
        .status()?;
    ensure!(child.code() == Some(71));
    r.open(root.path(), &p, "test", &Default::default(), true, &|| {
        false
    })?;
    ensure!(!r.retry()?);
    ensure!(
        r.open(
            root.path(),
            &p,
            "test",
            &ai_core::ConflictStamp {
                files: vec![42],
                ..Default::default()
            },
            true,
            &|| false
        )
        .is_err()
    );
    ensure!(r.begin(&req).is_err());
    r.open(root.path(), &p, "test", &Default::default(), true, &|| {
        false
    })?;
    let answer = r.begin(&req)?.context("lost reply")?;
    ensure!(reply_object(&answer.json)? == json!({"gitflux":"ok"}));
    r.clear()?;
    let dir = runs::Run::new(&runs::root()?)?;
    dir.close()?;
    println!(
        "process exit 71, replayed only the matching encrypted reply, retry budget retained, cleanup OK"
    );
    Ok(())
}

/// Restart the real journal reader in a fresh process after each edit. Only
/// the response is synthetic. No native credential, network or Git writes in children.
#[test]
fn restart_rejects_each_changed_input_before_replay() -> Result<()> {
    const CASE: &str = "GITFLUX_RESTART_NEGATIVE";
    if let Ok(case) = std::env::var(CASE) {
        let root = std::env::current_dir()?;
        ensure!(root.file_name().is_some_and(|x| x == "合成 Project"));
        ensure!(
            root.parent()
                == Some(PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).as_path())
        );
        let repo = Repository::open(&root, &platform::system_git())?;
        let stamp = repo.conflict_stamp(&Cancel::default())?;
        let r = Recovery::default();
        let t = i18n::ui();
        let program = Program {
            runtime: crate::discovery::Runtime {
                alternate: true,
                ..Default::default()
            },
            kind: if case == "provider" {
                Kind::Codex
            } else {
                Kind::Dsh
            },
            path: root.join("unused.exe"),
            direct: false,
            fingerprint: "synthetic".into(),
        };
        let input = fs::read_to_string(root.join("export.py"))?;
        let attempt = || {
            r.open(&root, &program, "workspace", &stamp, true, &|| false)?;
            r.begin(&Request {
                instruction: "dependency",
                data: &input,
            })
        };
        if case == "save" {
            ensure!(attempt()?.is_none());
            r.complete(&Response {
                json: "{}".into(),
                tokens: None,
            })?;
        } else if case == "restore" {
            ensure!(attempt()?.is_some());
            r.clear()?;
        } else {
            let expected = match case.as_str() {
                "index" => t.agent_changed_index,
                "head" => t.agent_changed_head,
                "message" => t.agent_changed_message,
                "file" => t.agent_changed_files,
                "script" => t.agent_changed_inputs,
                "provider" => t.agent_changed_tool,
                "account" => t.agent_account_changed,
                _ => bail!("unknown test case"),
            };
            let error = attempt().err().context("unexpected replay")?;
            ensure!(error.to_string() == expected, "{case}: {error}");
        }
        // Preserve the original encrypted record for the next child.
        std::process::exit(73);
    }
    let f = scoped_fixture()?;
    f.write("export.py", "print(1)")?;
    let probe = |case: &str| -> Result<()> {
        let before = f.snapshot()?;
        let child = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "tests::acceptance::resilience::restart_rejects_each_changed_input_before_replay",
                "--nocapture",
            ])
            .current_dir(&f.path)
            .env(CASE, case)
            .env(
                "DEEPSEEK_API_KEY",
                if case == "account" {
                    "second-synthetic-login"
                } else {
                    "first-synthetic-login"
                },
            )
            .env("LOCALAPPDATA", f._root.path())
            .status()?;
        ensure!(
            child.code() == Some(73) && before == f.snapshot()?,
            "child failed: {case}"
        );
        Ok(())
    };
    probe("save")?;
    for case in ["account", "provider"] {
        probe(case)?;
    }
    for (name, case) in [
        ("conf.ini", "file"),
        ("export.py", "script"),
        (".git/MERGE_MSG", "message"),
        (".git/HEAD", "head"),
    ] {
        let p = f.path.join(name);
        let original = fs::read(&p)?;
        let revision = if case == "head" {
            f.git(&["rev-parse", "HEAD^"])?
        } else {
            b"updated by user\n".to_vec()
        };
        fs::write(&p, revision)?;
        probe(case)?;
        fs::write(&p, original)?;
    }
    let index = f.path.join(".git/index");
    let old = fs::read(&index)?;
    f.git(&["add", "export.py"])?;
    probe("index")?;
    fs::write(index, old)?;
    probe("restore")
}

use super::*;
use ai_core::RepoAccess;

fn seed(f: &Fixture, module: bool, link: bool) {
    let p = f.repo.path();
    git(p, &["config", "core.symlinks", "false"]);
    if module {
        let id = git(p, &["rev-parse", "HEAD"]);
        git(
            p,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                "160000",
                &id,
                "Server/config",
            ],
        );
        fs::create_dir_all(p.join("Server/config")).unwrap();
    }
    if link {
        fs::write(p.join("shared"), "../outside").unwrap();
        let id = git(p, &["hash-object", "-w", "shared"]);
        git(
            p,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                "120000",
                &id,
                "shared",
            ],
        );
    }
    if link || module {
        git(p, &["commit", "-m", "add protected paths"]);
        git(p, &["push", "team", "main"]);
        git(&f.peer, &["pull", "--ff-only"]);
    }
}
fn native(
    f: &Fixture,
    access: RepoAccess,
    run: impl FnOnce(&Path) -> anyhow::Result<String>,
) -> anyhow::Result<ConflictPreview> {
    let root = tempfile::tempdir()?;
    let c = Cancel::default();
    f.repo.preview_native(
        &f.repo.status(&c)?,
        f.repo.active_pull().as_deref(),
        repo_session::NativePreviewOptions {
            workspace: &root.path().join("work"),
            access,
            cancel: &c,
            checks: &Default::default(),
            observer: &|_| {},
            resume: false,
        },
        run,
    )
}

fn resolve_base(dir: &Path) -> anyhow::Result<String> {
    fs::write(dir.join("base"), "combined\n")?;
    git(dir, &["add", "base"]);
    Ok(native_report("base", &["restored both edits"]))
}

fn restore_case(module: bool, link: bool) {
    let f = fixture();
    seed(&f, module, link);
    let p = f.repo.path();
    change(&f.peer, "server\n");
    send(&f);
    fs::write(p.join("base"), "disk\n").unwrap();
    assert!(run(&f.repo, pull()).is_err());
    assert_eq!(git(p, &["diff", "--name-only", "--diff-filter=U"]), "base");
    let before = snapshot(&f);
    let called = std::cell::Cell::new(false);
    let result = native(&f, RepoAccess::Git, |dir| {
        called.set(true);
        assert!(!dir.join("shared").is_symlink());
        resolve_base(dir)
    });
    assert_eq!(snapshot(&f), before);
    let plan = result.unwrap_or_else(|e| panic!("agent called={} · {e:#}", called.get()));
    assert!(called.get() && plan.can_apply(), "{:?}", plan.skipped());
    let alt = preview(&f, &Fake(|_: &str| answer("combined")), &Cancel::default()).unwrap();
    assert!(alt.can_apply());
    drop(alt);
    assert_eq!(snapshot(&f), before);
    f.repo
        .apply_conflict_preview_with_recovery(plan, "", true, |_, _| Ok(()))
        .result
        .unwrap();
    assert_eq!(fs::read(p.join("base")).unwrap(), b"combined\n");
    if link {
        assert_eq!(fs::read(p.join("shared")).unwrap(), b"../outside");
        assert!(git(p, &["ls-files", "-s", "shared"]).starts_with("120000 "));
    }
    assert!(!f.repo.pull_pending());
}
#[test]
fn restore_control() {
    restore_case(false, false)
}
#[test]
fn restore_unmapped_module() {
    restore_case(true, false)
}
#[test]
fn restore_text_link() {
    restore_case(false, true)
}
#[test]
fn restore_both() {
    restore_case(true, true)
}

fn restore_fixture() -> Fixture {
    let f = fixture();
    seed(&f, true, true);
    change(&f.peer, "server\n");
    send(&f);
    fs::write(f.repo.path().join("base"), "disk\n").unwrap();
    assert!(run(&f.repo, pull()).is_err());
    f
}

fn mixed(f: &Fixture) {
    use std::{io::Write, process::Stdio};
    let p = f.repo.path();
    let mut rows = String::new();
    for (name, mode) in [("Server/config", "160000"), ("shared", "120000")] {
        rows += &format!("0 {}\t{name}\n", "0".repeat(40));
        for stage in 1..=3 {
            let id = if mode == "160000" {
                git(p, &["rev-parse", &format!("HEAD~{}", stage - 1)])
            } else {
                git(p, &["rev-parse", &format!(":{stage}:base")])
            };
            rows += &format!("{mode} {id} {stage}\t{name}\n");
        }
    }
    let mut child = Command::new("git")
        .args(["update-index", "--index-info"])
        .current_dir(p)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(rows.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}
#[test]
fn mixed_round_keeps_three_stages_of_each_manual_path() {
    let f = fixture();
    let p = f.repo.path();
    for name in ["other", "third", "side"] {
        commit(p, name);
    }
    seed(&f, true, true);
    for name in ["other", "third", "base"] {
        fs::write(f.peer.join(name), "server\n").unwrap();
        fs::write(p.join(name), "local\n").unwrap();
    }
    git(&f.peer, &["commit", "-am", "three edits"]);
    send(&f);
    fs::write(p.join("side"), b"staged layer").unwrap();
    git(p, &["add", "side"]);
    fs::write(p.join("side"), b"unstaged layer").unwrap();
    assert!(run(&f.repo, pull()).is_err());
    let side_index = git(p, &["ls-files", "-s", "--", "side"]);
    mixed(&f);
    let nested = p.join("Server/config/internal");
    fs::write(&nested, b"do not copy").unwrap();
    let before = snapshot(&f);
    let manual = git(p, &["ls-files", "-u", "--", "shared", "Server/config"]);
    assert_eq!(manual.lines().count(), 6);
    let built_in = preview(&f, &Fake(|_: &str| answer("combined")), &Cancel::default()).unwrap();
    assert_eq!(built_in.skipped().len(), 2, "{:?}", built_in.skipped());
    let plan = native(&f, RepoAccess::All, |dir| {
        assert!(!dir.join("Server/config/internal").exists());
        let mut files = vec![];
        for name in ["base", "other", "third"] {
            fs::write(dir.join(name), "combined\n")?;
            git(dir, &["add", name]);
            files.push(serde_json::json!({
                "round": 1, "path": name, "points": [decision("restored both edits")]
            }));
        }
        Ok(serde_json::json!({"files": files}).to_string())
    })
    .unwrap();
    assert_eq!(plan.files().count(), 3, "{:?}", plan.skipped());
    assert_eq!(plan.skipped().len(), 2);
    assert_eq!(snapshot(&f), before);
    f.repo
        .apply_conflict_preview_with_recovery(plan, "before", true, |_, _| Ok(()))
        .result
        .unwrap();
    assert_eq!(git(p, &["ls-files", "-u"]), manual);
    assert_eq!(fs::read(&nested).unwrap(), b"do not copy");
    assert_eq!(git(p, &["ls-files", "-s", "--", "side"]), side_index);
    assert_eq!(fs::read(p.join("side")).unwrap(), b"unstaged layer");
    assert!(f.repo.pull_pending());
    let rest = native(&f, RepoAccess::Workspace, |_| {
        panic!("no editable conflicts")
    })
    .unwrap();
    assert!(!rest.can_apply());
    assert_eq!(rest.skipped().len(), 2);
    let groups = f.repo.recovery_groups().unwrap();
    assert_eq!(groups[0].points.len(), 1);
    let repo = Repository::open(p, Path::new("git")).unwrap();
    let back = repo.plan_recovery(&groups[0].id, 0, "").unwrap();
    assert!(back.reason.is_none(), "{:?}", back.reason);
    assert_eq!(repo.restore_recovery(&back, "").unwrap(), "before");
    assert_eq!(snapshot(&f), before);
    assert_eq!(fs::read(&nested).unwrap(), b"do not copy");
    let backup = repo
        .recovery_groups()
        .unwrap()
        .into_iter()
        .find(|g| g.backup)
        .unwrap();
    let after = repo.plan_recovery(&backup.id, 0, "before").unwrap();
    repo.restore_recovery(&after, "before").unwrap();
    assert_eq!(git(p, &["ls-files", "-u"]), manual);
    // The user chooses HEAD for both protected conflicts. Changing the
    // gitlink stages rules out restoring the old scene over this decision.
    git(p, &["restore", "--staged", "--", "Server/config", "shared"]);
    let blocked = repo.plan_recovery(&groups[0].id, 0, "").unwrap();
    assert!(blocked.reason.unwrap().contains("Server/config"));
    repo.resume_pull().unwrap();
    assert!(!repo.pull_pending());
    assert_eq!(git(p, &["show", ":side"]), "staged layer");
    assert_eq!(fs::read(p.join("side")).unwrap(), b"unstaged layer");
    assert_eq!(fs::read(&nested).unwrap(), b"do not copy");
}

#[test]
fn protected_paths_reject_changes_and_stale_text_links() {
    let f = restore_fixture();
    let before = snapshot(&f);
    for attack in 0..4 {
        let plan = native(&f, RepoAccess::Workspace, |dir| {
            let answer = resolve_base(dir)?;
            match attack {
                0 => {
                    git(dir, &["update-index", "--force-remove", "Server/config"]);
                }
                1 => fs::write(dir.join("Server/config/addition"), "new")?,
                2 => fs::write(dir.join("shared"), "wrong")?,
                _ => {
                    git(dir, &["update-index", "--force-remove", "Server/config"]);
                    fs::write(dir.join("Server/config/addition"), "new")?;
                    git(dir, &["add", "Server/config/addition"]);
                }
            }
            Ok(answer)
        })
        .unwrap();
        assert!(!plan.can_apply(), "{attack}");
        assert!(plan.skipped()[0].1.contains(i18n::ui().ai_protected_path));
        assert_eq!(snapshot(&f), before);
    }
    let plan = native(&f, RepoAccess::Git, resolve_base).unwrap();
    fs::write(f.repo.path().join("shared"), "local edit").unwrap();
    assert!(f.repo.apply_conflict_preview(plan).result.is_err());
    assert_eq!(snapshot(&f), before);
    assert!(f.repo.recovery_groups().unwrap().is_empty());
}

#[test]
fn protected_paths_survive_replayed_commits() {
    let f = fixture();
    seed(&f, true, true);
    let p = f.repo.path();
    change(p, "local one\n");
    change(p, "local two\n");
    change(&f.peer, "incoming\n");
    send(&f);
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    let d = f.repo.preview_pull_rebase(d, &Cancel::default()).unwrap();
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    let before = snapshot(&f);
    let calls = Mutex::new(0);
    let builtin = preview(
        &f,
        &Fake(|_: &str| {
            let mut count = calls.lock().unwrap();
            *count += 1;
            answer(&format!("combined {}", *count))
        }),
        &Cancel::default(),
    )
    .unwrap();
    assert_eq!(builtin.rounds(), 2, "{:?}", builtin.skipped());
    let plan = native(&f, RepoAccess::Git, |dir| {
        for i in 1..=2 {
            fs::write(dir.join("base"), format!("combined {i}\n"))?;
            git(dir, &["add", "base"]);
            let res = Command::new("git")
                .current_dir(dir)
                .args(["-c", "core.editor=true", "rebase", "--continue"])
                .output()?;
            assert_eq!(
                res.status.success(),
                i == 2,
                "{}",
                String::from_utf8_lossy(&res.stderr)
            );
            assert!(!dir.join("shared").is_symlink());
        }
        Ok(native_report(
            "base",
            &["combined first edit", "combined second edit"],
        ))
    })
    .unwrap();
    assert_eq!(plan.rounds(), 2, "{:?}", plan.skipped());
    assert_eq!(snapshot(&f), before);
    f.repo
        .apply_conflict_preview_with_recovery(plan, "", true, |_, _| Ok(()))
        .result
        .unwrap();
    assert!(!f.repo.pull_pending());
    assert_eq!(f.repo.recovery_groups().unwrap()[0].points.len(), 1);
    assert_eq!(fs::read(p.join("shared")).unwrap(), b"../outside");
}

fn finish_reopened_pull_and_restore_backup(p: &Path, draft: &str) {
    let repo = Repository::open(p, Path::new("git")).unwrap();
    let backup = repo
        .recovery_groups()
        .unwrap()
        .into_iter()
        .find(|g| g.backup)
        .unwrap();
    // The safety backup belongs to the state after the original pull
    // finished. It cannot replace a newly reopened, unresolved pull.
    assert!(repo.pull_pending());
    let blocked = repo.plan_recovery(&backup.id, 0, draft).unwrap();
    assert_eq!(blocked.reason.as_deref(), Some(i18n::ui().recovery_other));
    fs::write(p.join("base"), "resolved manually\n").unwrap();
    git(p, &["add", "base"]);
    repo.resume_pull().unwrap();
    assert!(!repo.pull_pending());
    let undo = repo.plan_recovery(&backup.id, 0, draft).unwrap();
    assert_eq!(undo.reason, None);
    repo.restore_recovery(&undo, draft).unwrap();
    assert_eq!(fs::read(p.join("base")).unwrap(), b"combined\n");
}

#[test]
#[cfg_attr(
    windows,
    ignore = "requires Windows permission to create real symbolic links"
)]
fn real_link_round_trip_including_dangling_and_external_targets() {
    #[cfg(unix)]
    use std::os::unix::fs::{symlink as symlink_file, symlink as symlink_dir};
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let f = restore_fixture();
    let p = f.repo.path();
    let outside = f._tmp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let target = outside.join("private");
    fs::write(&target, "keep").unwrap();
    // An exclusive handle makes an accidental read or write fail on Windows.
    #[cfg(windows)]
    let lock = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::File::options()
            .read(true)
            .share_mode(0)
            .open(&target)
            .unwrap()
    };
    git(p, &["config", "core.symlinks", "true"]);
    fs::remove_file(p.join("shared")).unwrap();
    symlink_dir(&outside, p.join("shared")).unwrap();
    symlink_file(&target, p.join("external-file")).unwrap();
    symlink_file("../does-not-exist", p.join("dangling")).unwrap();
    let saved = fs::read_link(p.join("shared")).unwrap();
    let plan = native(&f, RepoAccess::All, |dir| {
        assert!(!dir.join("shared").is_symlink());
        assert!(!dir.join("external-file").is_symlink());
        assert!(!dir.join("dangling").is_symlink());
        resolve_base(dir)
    })
    .unwrap();
    f.repo
        .apply_conflict_preview_with_recovery(plan, "links", true, |_, _| Ok(()))
        .result
        .unwrap();
    let id = f.repo.recovery_groups().unwrap().remove(0).id;
    fs::remove_file(p.join("external-file")).unwrap();
    fs::remove_file(p.join("dangling")).unwrap();
    #[cfg(windows)]
    fs::remove_dir(p.join("shared")).unwrap();
    #[cfg(unix)]
    fs::remove_file(p.join("shared")).unwrap();
    fs::write(p.join("shared"), "text replacement").unwrap();
    let repo = Repository::open(p, Path::new("git")).unwrap();
    let plan = repo.plan_recovery(&id, 0, "").unwrap();
    assert_eq!(plan.links_to_restore().count(), 3);
    assert!(
        repo.recovery_diff(&plan, "dangling")
            .unwrap()
            .contains("does-not-exist")
    );
    repo.restore_recovery(&plan, "").unwrap();
    assert_eq!(fs::read_link(p.join("shared")).unwrap(), saved);
    assert_eq!(
        fs::read_link(p.join("dangling")).unwrap(),
        Path::new("../does-not-exist")
    );
    finish_reopened_pull_and_restore_backup(p, "links");
    assert_eq!(fs::read(p.join("shared")).unwrap(), b"text replacement");
    assert!(!p.join("dangling").is_symlink());
    #[cfg(windows)]
    drop(lock);
    assert_eq!(fs::read(target).unwrap(), b"keep");
    assert_eq!(fs::read_dir(outside).unwrap().count(), 1);
}

#[test]
fn missing_module_and_text_link_restore_without_touching_external_file() {
    let f = restore_fixture();
    let p = f.repo.path();
    fs::remove_dir(p.join("Server/config")).unwrap();
    let outside = f._tmp.path().join("outside");
    fs::write(&outside, b"secret sentinel").unwrap();
    #[cfg(windows)]
    let guard = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::File::options()
            .read(true)
            .share_mode(0)
            .open(&outside)
            .unwrap()
    };
    let plan = native(&f, RepoAccess::Workspace, resolve_base).unwrap();
    f.repo
        .apply_conflict_preview_with_recovery(plan, "saved", true, |_, _| Ok(()))
        .result
        .unwrap();
    let id = f.repo.recovery_groups().unwrap()[0].id.clone();
    fs::write(p.join("shared"), "new link text").unwrap();
    let repo = Repository::open(p, Path::new("git")).unwrap();
    let plan = repo.plan_recovery(&id, 0, "").unwrap();
    assert!(plan.links_to_restore().next().is_none());
    assert!(
        repo.recovery_diff(&plan, "shared")
            .unwrap()
            .contains("../outside")
    );
    repo.restore_recovery(&plan, "").unwrap();
    assert_eq!(fs::read(p.join("shared")).unwrap(), b"../outside");
    assert!(!p.join("shared").is_symlink());
    assert!(git(p, &["ls-files", "-s", "shared"]).starts_with("120000 "));
    assert!(!p.join("Server/config").exists());
    finish_reopened_pull_and_restore_backup(p, "saved");
    assert_eq!(fs::read(p.join("shared")).unwrap(), b"new link text");
    assert!(!p.join("shared").is_symlink());
    #[cfg(windows)]
    drop(guard);
    assert_eq!(fs::read(outside).unwrap(), b"secret sentinel");
}

#[test]
fn checked_out_module_is_not_copied_even_with_all_access() {
    let f = restore_fixture();
    let p = f.repo.path();
    let module = p.join("Server/config");
    git(&module, &["init", "-b", "main"]);
    configure(&module);
    commit(&module, "internal");
    let original = git(p, &["ls-files", "-s", "Server/config"]);
    let plan = native(&f, RepoAccess::All, |dir| {
        assert!(fs::read_dir(dir.join("Server/config"))?.next().is_none());
        resolve_base(dir)
    })
    .unwrap();
    f.repo.apply_conflict_preview(plan).result.unwrap();
    assert_eq!(git(p, &["ls-files", "-s", "Server/config"]), original);
    assert_eq!(fs::read(module.join("internal")).unwrap(), b"internal");
    assert!(f.repo.recovery_groups().unwrap().is_empty());
}

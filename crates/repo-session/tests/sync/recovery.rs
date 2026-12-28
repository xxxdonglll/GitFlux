use super::*;
use git_model::Action;
use repo_session::PreviewOptions;

fn preview(repo: &Repository, model: &dyn ModelProvider) -> repo_session::ConflictPreview {
    repo.preview_conflicts(
        &repo.status(&Cancel::default()).unwrap(),
        repo.active_pull().as_deref(),
        PreviewOptions {
            access: Default::default(),
            model,
            checks: &Default::default(),
            cancel: &Cancel::default(),
            observer: &|_| {},
        },
    )
    .unwrap()
}

fn confirm(repo: &Repository, model: &dyn ModelProvider, draft: &str) {
    let plan = preview(repo, model);
    repo.apply_conflict_preview_with_recovery(plan, draft, true, |_, _| Ok(()))
        .result
        .unwrap();
}

fn finish(repo: &Repository, draft: &str) {
    let n = std::sync::atomic::AtomicUsize::new(0);
    confirm(
        repo,
        &Fake(|_: &str| {
            answer(&format!(
                "joined {}\n",
                n.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            ))
        }),
        draft,
    );
}

fn finish_merge(f: &Fixture) {
    confirm(
        &f.repo,
        &Fake(|s: &str| {
            answer(if s.contains("margin=5") {
                "width=40;height=30;margin=5;"
            } else {
                "width=40;height=30;margin=1;"
            })
        }),
        "",
    );
}
fn reopen(f: &Fixture) -> Repository {
    Repository::open(f.repo.path(), Path::new("git")).unwrap()
}

#[test]
fn merge_reopens_with_real_stages_and_preserves_later_work() {
    let f = two_stage_fixture();
    let p = f.repo.path();
    let unmerged = git(p, &["ls-files", "-u"]);
    let conflict = fs::read(p.join("base")).unwrap();
    let msg = fs::read(p.join(".git/MERGE_MSG")).unwrap();
    finish_merge(&f);
    assert!(!f.repo.pull_pending());
    commit(p, "earlier");
    let earlier = git(p, &["rev-parse", "HEAD"]);
    commit(p, "later");
    let later = git(p, &["rev-parse", "HEAD"]);
    fs::remove_file(p.join("earlier")).unwrap();
    fs::write(p.join("临时 文件.bytes"), [0, 255, 34]).unwrap();
    fs::write(p.join("later"), "staged").unwrap();
    git(p, &["add", "later"]);
    fs::write(p.join("later"), "dirty").unwrap();
    git(p, &["gc", "--prune=now"]);
    let repo = reopen(&f);
    let groups = repo.recovery_groups().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].points.len(), 1);
    let plan = repo.plan_recovery(&groups[0].id, 0, "draft").unwrap();
    assert_eq!(plan.reason, None);
    assert!(plan.commits.contains(&earlier));
    assert!(plan.commits.contains(&later));
    assert!(repo.recovery_diff(&plan, "base").unwrap().contains("width"));
    repo.restore_recovery(&plan, "draft").unwrap();
    assert_eq!(unmerged, git(p, &["ls-files", "-u"]));
    assert_eq!(conflict, fs::read(p.join("base")).unwrap());
    assert_eq!(msg, fs::read(p.join(".git/MERGE_MSG")).unwrap());
    assert!(
        repo.refs(&Cancel::default())
            .unwrap()
            .backups
            .contains(&later)
    );
    assert!(!p.join("临时 文件.bytes").exists());
    assert_eq!(
        git(p, &["rev-parse", &format!("refs/gitflux/undo/{later}^")]),
        earlier
    );
    repo.execute(&Action::Abort("merge".into())).unwrap();
    assert!(!repo.pull_pending());
    let safety = repo
        .recovery_groups()
        .unwrap()
        .into_iter()
        .find(|g| g.backup)
        .unwrap();
    let plan = repo.plan_recovery(&safety.id, 0, "").unwrap();
    assert_eq!(plan.reason, None);
    assert_eq!(repo.restore_recovery(&plan, "").unwrap(), "draft");
    assert!(!p.join("earlier").exists());
    assert_eq!(git(p, &["show", ":earlier"]), "earlier");
    assert_eq!(git(p, &["show", ":later"]), "staged");
    assert_eq!(fs::read_to_string(p.join("later")).unwrap(), "dirty");
    assert_eq!(fs::read(p.join("临时 文件.bytes")).unwrap(), [0, 255, 34]);
}
#[test]
fn rebase_reopens_and_can_continue() {
    let f = fixture();
    let p = f.repo.path();
    change(p, "one\n");
    change(p, "two\n");
    change(&f.peer, "server\n");
    send(&f);
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    let d = f.repo.preview_pull_rebase(d, &Cancel::default()).unwrap();
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    let before = git(p, &["ls-files", "-su"]);
    let head = git(p, &["rev-parse", "HEAD"]);
    finish(&f.repo, "manual");
    let repo = reopen(&f);
    let g = repo.recovery_groups().unwrap().remove(0);
    let plan = repo.plan_recovery(&g.id, 0, "").unwrap();
    assert_eq!(plan.reason, None);
    assert_eq!(repo.restore_recovery(&plan, "").unwrap(), "manual");
    assert_eq!(before, git(p, &["ls-files", "-su"]));
    assert_eq!(head, git(p, &["rev-parse", "HEAD"]));
    assert_eq!(
        repo.status(&Cancel::default())
            .unwrap()
            .operation
            .as_deref(),
        Some("rebase")
    );
    finish(&repo, "again");
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
    assert_eq!(git(p, &["rev-list", "--count", "team/main..HEAD"]), "2");
    assert_eq!(
        repo.recovery_groups()
            .unwrap()
            .into_iter()
            .find(|v| v.id == g.id)
            .unwrap()
            .points
            .len(),
        2
    );
}
#[test]
fn restored_local_conflict_can_be_finished_without_reapplying_the_stash() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("base"), "previous").unwrap();
    git(p, &["stash", "push"]);
    let stash = git(p, &["rev-parse", "stash"]);
    fs::write(p.join("base"), "mine\n").unwrap();
    change(&f.peer, "server\n");
    send(&f);
    assert!(run(&f.repo, pull()).is_err());
    let head = git(p, &["rev-parse", "HEAD"]);
    let stages = git(p, &["ls-files", "-u"]);
    let data = fs::read(p.join("base")).unwrap();
    finish(&f.repo, "work");
    let repo = reopen(&f);
    let g = repo.recovery_groups().unwrap().remove(0);
    let plan = repo.plan_recovery(&g.id, 0, "").unwrap();
    assert!(plan.commits.is_empty());
    assert_eq!(g.points[0].phase, "work");
    assert_eq!(repo.restore_recovery(&plan, "").unwrap(), "work");
    assert_eq!(stages, git(p, &["ls-files", "-u"]));
    assert_eq!(data, fs::read(p.join("base")).unwrap());
    assert_eq!(head, git(p, &["rev-parse", "HEAD"]));
    fs::write(p.join("base"), "manual\n").unwrap();
    git(p, &["add", "base"]);
    repo.resume_pull().unwrap();
    assert!(!repo.pull_pending());
    assert_eq!(fs::read(p.join("base")).unwrap(), b"manual\n");
    assert_eq!(git(p, &["show", ":base"]), "server");
    assert_eq!(head, git(p, &["rev-parse", "HEAD"]));
    assert_eq!(git(p, &["rev-parse", "stash"]), stash);
}

// A pre-upgrade record written independently of the current snapshot writer.
fn legacy_group(f: &Fixture, id: &str, paths: &[&str]) {
    let p = f.repo.path();
    let dir = p.join(".git/gitflux-recovery").join(id);
    fs::create_dir_all(&dir).unwrap();
    let mut files = serde_json::json!({});
    for path in paths {
        let bytes = fs::read(p.join(path)).unwrap();
        let hash = checksum(&bytes);
        fs::write(dir.join(&hash), bytes).unwrap();
        files[path] = serde_json::json!({"id":hash,"private":true,"crlf":false,"executable":false});
    }
    let head = git(p, &["rev-parse", "HEAD"]);
    let point = serde_json::to_vec(&serde_json::json!({
        "head":head,"tip":head,"detached":false,"index":git(p,&["ls-files","--stage","-z"]),
        "files":files,"state":{},"pull":null,"draft":""
    }))
    .unwrap();
    fs::write(dir.join("0.json"), &point).unwrap();
    let endpoints = git_cli::Git::open(p, Path::new("git"))
        .unwrap()
        .recovery_endpoints()
        .unwrap();
    let group = serde_json::to_vec(&serde_json::json!({
        "id":id,"branch":"main","backup":false,"published":false,"visible":true,
        "points":[{"time":1,"phase":"pull","checksum":checksum(&point)}],
        "original":head,"target":git(&f.peer,&["rev-parse","HEAD"]),"results":[],
        "endpoints":checksum(&serde_json::to_vec(&endpoints).unwrap())
    }))
    .unwrap();
    fs::write(
        dir.join("record"),
        [checksum(&group).as_bytes(), b"\n", &group].concat(),
    )
    .unwrap();
}

#[test]
fn legacy_pull_start_preserves_exact_bytes_and_stale_preview_is_safe() {
    let f = fixture();
    let p = f.repo.path();
    let first = git(p, &["rev-parse", "HEAD"]);
    fs::write(p.join("空 文件.cs"), "").unwrap();
    fs::write(p.join(".git/info/exclude"), "base\nignored.tmp\n").unwrap();
    fs::write(p.join("ignored.tmp"), "untracked ignored").unwrap();
    fs::write(p.join("base"), "stage\r\n").unwrap();
    git(p, &["add", "base"]);
    let index = git(p, &["ls-files", "-s"]);
    fs::write(p.join("base"), "work\r\n").unwrap();
    fs::write(p.join("新建.xlsx"), [0, 123, 255]).unwrap();
    change(&f.peer, "remote");
    send(&f);
    legacy_group(&f, "100", &["base", "空 文件.cs", "新建.xlsx"]);
    assert!(run(&f.repo, pull()).is_err());
    // Tracked files matched by info/exclude must still be backed up. Resolve manually
    // so this test does not require making such a path available to the model.
    fs::write(p.join("base"), "manual").unwrap();
    git(p, &["add", "base"]);
    f.repo.resume_pull().unwrap();
    let g = f.repo.recovery_groups().unwrap().remove(0);
    assert_eq!(g.points.len(), 1);
    assert_eq!(g.points[0].phase, "pull");
    let plan = f.repo.plan_recovery(&g.id, 0, "").unwrap();
    assert_eq!(plan.reason, None);
    fs::write(p.join("ignored.tmp"), "ignored edit").unwrap();
    fs::remove_file(p.join("空 文件.cs")).unwrap();
    fs::write(p.join("新建.xlsx"), "new").unwrap();
    assert!(f.repo.restore_recovery(&plan, "").is_err());
    assert_eq!(fs::read(p.join("新建.xlsx")).unwrap(), b"new");
    let plan = f.repo.plan_recovery(&g.id, 0, "").unwrap();
    f.repo.restore_recovery(&plan, "").unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), first);
    assert_eq!(git(p, &["ls-files", "-s"]), index);
    assert_eq!(fs::read(p.join("base")).unwrap(), b"work\r\n");
    assert_eq!(fs::read(p.join("新建.xlsx")).unwrap(), [0, 123, 255]);
    assert!(fs::read(p.join("空 文件.cs")).unwrap().is_empty());
    assert_eq!(fs::read(p.join("ignored.tmp")).unwrap(), b"ignored edit");
    assert_eq!(
        git(p, &["rev-parse", "team/main"]),
        git(&f.peer, &["rev-parse", "HEAD"])
    );
    assert!(!f.repo.pull_pending());
}
#[test]
fn pushed_or_unknown_are_read_only() {
    let f = two_stage_fixture();
    let p = f.repo.path();
    finish_merge(&f);
    let g = f.repo.recovery_groups().unwrap().remove(0);
    let before = git(p, &["status", "--porcelain"]);
    let plan = f.repo.plan_recovery(&g.id, 0, "").unwrap();
    assert_eq!(plan.reason, None);
    // Keep the configured endpoint identical but make its repository unavailable.
    let offline = f._tmp.path().join("offline.git");
    fs::rename(&f.bare, &offline).unwrap();
    let readonly = f.repo.plan_recovery(&g.id, 0, "").unwrap();
    assert_eq!(
        readonly.reason.as_deref(),
        Some(i18n::ui().recovery_unknown)
    );
    assert!(!f.repo.recovery_diff(&readonly, "base").unwrap().is_empty());
    assert!(f.repo.restore_recovery(&plan, "").is_err());
    assert_eq!(git(p, &["status", "--porcelain"]), before);
    fs::rename(&offline, &f.bare).unwrap();
    git(p, &["remote", "set-url", "team", "not-available"]);
    assert!(f.repo.plan_recovery(&g.id, 0, "").unwrap().reason.is_some());
    assert!(f.repo.restore_recovery(&plan, "").is_err());
    git(p, &["remote", "set-url", "team", f.bare.to_str().unwrap()]);
    run(&f.repo, push(false)).unwrap();
    for i in 0..g.points.len() {
        let mut locked = f.repo.plan_recovery(&g.id, i, "").unwrap();
        assert_eq!(
            locked.reason.as_deref(),
            Some(i18n::ui().recovery_published)
        );
        locked.reason = None;
        assert!(f.repo.restore_recovery(&locked, "").is_err());
    }
    assert_eq!(git(p, &["status", "--porcelain"]), before);
}

#[test]
fn receipt_failure_does_not_report_a_successful_push_as_failed() {
    let f = fixture();
    let p = f.repo.path();
    commit(p, "next");
    fs::create_dir(p.join(".git/gitflux-pushed")).unwrap();
    let SyncOutcome::Complete(message) = run(&f.repo, push(false)).unwrap() else {
        panic!("push did not finish");
    };
    assert!(message.contains(i18n::ui().recovery_push_warning));
    assert_eq!(
        git(&f.bare, &["rev-parse", "main"]),
        git(p, &["rev-parse", "HEAD"])
    );
}

fn confirm_prefix(enabled: bool) -> (Fixture, String) {
    let f = fixture();
    let p = f.repo.path();
    for value in ["one\n", "two\n", "three\n"] {
        change(p, value);
    }
    change(&f.peer, "upstream\n");
    send(&f);
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    let d = f.repo.preview_pull_rebase(d, &Cancel::default()).unwrap();
    assert!(
        f.repo
            .integrate_with_draft(&d, Integration::Rebase, "initial draft")
            .is_err()
    );
    let c = Cancel::default();
    let first = git(p, &["ls-files", "-u"]);
    let tmp = tempfile::tempdir().unwrap();
    let plan = f
        .repo
        .preview_native(
            &f.repo.status(&c).unwrap(),
            f.repo.active_pull().as_deref(),
            repo_session::NativePreviewOptions {
                workspace: &tmp.path().join("trial"),
                access: Default::default(),
                cancel: &c,
                observer: &|_| {},
                checks: &Default::default(),
                resume: false,
            },
            |dir| {
                for n in 1..=2 {
                    fs::write(dir.join("base"), format!("solved-{n}\n"))?;
                    git(dir, &["add", "base"]);
                    let cont = Command::new("git")
                        .args(["-c", "core.editor=true", "rebase", "--continue"])
                        .current_dir(dir)
                        .output()?;
                    assert!(!cont.status.success());
                }
                Ok(native_report(
                    "base",
                    &["first round", "second round", "third round"],
                ))
            },
        )
        .unwrap();
    assert_eq!(plan.completed_prefix(), Some(2));
    assert!(plan.uses_recovery_setting());
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    f.repo
        .apply_conflict_preview_with_recovery(plan, "first", enabled, |_, _| Ok(()))
        .result
        .unwrap();
    (f, first)
}

#[test]
fn separate_confirmations_keep_both_rebase_positions() {
    let (f, first) = confirm_prefix(true);
    let p = f.repo.path();
    let third = git(p, &["ls-files", "-u"]);
    let head = git(p, &["rev-parse", "HEAD"]);
    assert_ne!(first, third);
    // Simulate a write failure on the second confirmation without touching the earlier point.
    let prior = f.repo.recovery_groups().unwrap();
    let blocked = p
        .join(".git/gitflux-recovery")
        .join(&prior[0].id)
        .join(format!("{}.json", prior[0].points.len()));
    fs::create_dir(&blocked).unwrap();
    assert_eq!(prior[0].points.len(), 1);
    let retry = preview(&f.repo, &Fake(|_: &str| answer("third attempt")));
    let failed = f
        .repo
        .apply_conflict_preview_with_recovery(retry, "third", true, |_, _| {
            panic!("journal advanced")
        });
    assert!(failed.result.is_err() && failed.draft.is_empty());
    assert_eq!(f.repo.recovery_groups().unwrap(), prior);
    assert_eq!(git(p, &["ls-files", "-u"]), third);
    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
    fs::remove_dir(&blocked).unwrap();
    // Also fail the final atomic record replace, after the new Git refs were pinned.
    #[cfg(windows)]
    let failed = {
        use std::os::windows::fs::OpenOptionsExt;
        let record = blocked.with_file_name("record");
        let guard = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(record)
            .unwrap();
        let refs = git(p, &["for-each-ref", "refs/gitflux/recovery"]);
        let report = f.repo.apply_conflict_preview_with_recovery(
            *failed.retry_preview.unwrap(),
            "third",
            true,
            |_, _| panic!("journal advanced"),
        );
        drop(guard);
        assert!(report.result.is_err() && report.draft.is_empty());
        assert_eq!(f.repo.recovery_groups().unwrap(), prior);
        assert_eq!(git(p, &["for-each-ref", "refs/gitflux/recovery"]), refs);
        assert_eq!(git(p, &["ls-files", "-u"]), third);
        report
    };
    f.repo
        .apply_conflict_preview_with_recovery(
            *failed.retry_preview.unwrap(),
            "third",
            true,
            |_, _| Ok(()),
        )
        .result
        .unwrap();
    let repo = reopen(&f);
    let groups = repo.recovery_groups().unwrap();
    assert_eq!(groups.len(), 1);
    let g = &groups[0];
    assert_eq!(g.points.len(), 2);
    for (n, msg) in [(1, "third"), (0, "first")] {
        let preview = repo.plan_recovery(&g.id, n, "").unwrap();
        assert_eq!(preview.reason, None);
        assert_eq!(repo.restore_recovery(&preview, "").unwrap(), msg);
        if n == 1 {
            assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
            assert_eq!(git(p, &["ls-files", "-u"]), third);
        } else {
            assert_eq!(git(p, &["ls-files", "-u"]), first);
        }
    }
}

#[test]
fn retains_three_groups_and_checks_removal_before_saving() {
    let f = fixture();
    let p = f.repo.path();
    assert_eq!(f.repo.recovery_limit().unwrap(), 3);
    for i in 1..=4 {
        fs::write(p.join("base"), format!("local-{i}")).unwrap();
        change(&f.peer, &format!("remote-{i}"));
        send(&f);
        assert!(run(&f.repo, pull()).is_err());
        finish(&f.repo, "");
        assert_eq!(f.repo.recovery_groups().unwrap().len(), i.min(3));
    }
    let groups = f.repo.recovery_groups().unwrap();
    let policy = f.repo.plan_retention(1).unwrap();
    let earlier = f.repo.plan_recovery(&groups[2].id, 0, "").unwrap();
    assert_eq!(earlier.reason, None);
    assert!(earlier.commits.is_empty());
    assert_eq!(policy.remove, groups[1..]);
    assert_eq!(f.repo.recovery_groups().unwrap(), groups);
    let unknown = p
        .join(".git/gitflux-recovery")
        .join(&groups[2].id)
        .join("foreign");
    fs::write(&unknown, "not owned by GitFlux").unwrap();
    assert!(
        f.repo
            .apply_retention(f.repo.plan_retention(1).unwrap())
            .is_err()
    );
    assert_eq!(f.repo.recovery_limit().unwrap(), 3);
    assert_eq!(f.repo.recovery_groups().unwrap(), groups);
    assert_eq!(fs::read(&unknown).unwrap(), b"not owned by GitFlux");
    fs::remove_file(unknown).unwrap();
    let plan = f.repo.plan_recovery(&groups[0].id, 0, "").unwrap();
    f.repo.restore_recovery(&plan, "").unwrap();
    // Restoring an AI point reopens the active pull. A stale deletion plan is unsafe.
    assert!(f.repo.apply_retention(policy).is_err());
    fs::write(p.join("base"), "manual").unwrap();
    git(p, &["add", "base"]);
    f.repo.resume_pull().unwrap();
    f.repo
        .apply_retention(f.repo.plan_retention(1).unwrap())
        .unwrap();
    let repo = reopen(&f);
    assert_eq!(repo.recovery_limit().unwrap(), 1);
    let groups = repo.recovery_groups().unwrap();
    assert_eq!(groups.len(), 2);
    assert!(!groups[0].backup);
    assert!(groups[1].backup);
    assert_eq!(
        repo.plan_recovery(&groups[1].id, 0, "").unwrap().reason,
        None
    );
    repo.apply_retention(repo.plan_retention(5).unwrap())
        .unwrap();
    assert_eq!(reopen(&f).recovery_limit().unwrap(), 5);
    assert_eq!(fixture().repo.recovery_limit().unwrap(), 3);
    assert!(repo.plan_retention(0).is_err());
}

#[test]
fn branches_keep_separate_groups_and_defer_eviction_until_completion() {
    let f = fixture();
    let p = f.repo.path();
    f.repo
        .apply_retention(f.repo.plan_retention(1).unwrap())
        .unwrap();
    let mut last_main = String::new();
    let mut topic = String::new();
    for (step, branch) in ["main", "topic", "main"].into_iter().enumerate() {
        if step == 1 {
            git(p, &["switch", "-c", "topic", "--track", "team/main"]);
        } else if step == 2 {
            git(p, &["switch", "main"]);
        }
        fs::write(p.join("base"), format!("local-{step}")).unwrap();
        change(&f.peer, &format!("remote-{step}"));
        send(&f);
        assert!(
            run(
                &f.repo,
                Pull {
                    branch: branch.into(),
                    upstream: "team/main".into()
                }
            )
            .is_err()
        );
        let id = f.repo.active_pull().unwrap();
        let groups = f.repo.recovery_groups().unwrap();
        assert!(groups.iter().all(|g| g.id != id));
        if step == 2 {
            assert_eq!(groups.len(), 2);
            assert!(groups.iter().any(|g| g.id == last_main));
            assert!(f.repo.plan_retention(1).unwrap().remove.is_empty());
        }
        confirm(
            &f.repo,
            &Fake(|_: &str| answer(&format!("remote-{step}"))),
            "",
        );
        assert!(
            f.repo
                .recovery_groups()
                .unwrap()
                .iter()
                .any(|g| g.id == id && g.branch == branch)
        );
        git(p, &["restore", "--worktree", "--", "base"]);
        if branch == "main" {
            last_main = id;
        } else {
            topic = id;
        }
    }
    let groups = reopen(&f).recovery_groups().unwrap();
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().any(|g| g.id == last_main));
    assert!(groups.iter().any(|g| g.id == topic));
    assert!(f.repo.plan_recovery(&topic, 0, "").is_err());
    git(p, &["switch", "topic"]);
    assert_eq!(f.repo.plan_recovery(&topic, 0, "").unwrap().reason, None);
}

#[cfg(windows)]
#[test]
fn windows_locked_file_stops_before_backup_or_replacement() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("base"), "mine").unwrap();
    change(&f.peer, "server");
    send(&f);
    assert!(run(&f.repo, pull()).is_err());
    finish(&f.repo, "");
    let groups = f.repo.recovery_groups().unwrap();
    let plan = f.repo.plan_recovery(&groups[0].id, 0, "").unwrap();
    let path = p.join("base");
    let original = fs::read(&path).unwrap();
    let head = git(p, &["rev-parse", "HEAD"]);
    let index = git(p, &["ls-files", "-s"]);
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(f.repo.restore_recovery(&plan, "").is_err());
    drop(handle);
    assert_eq!(fs::read(path).unwrap(), original);
    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(p, &["ls-files", "-s"]), index);
    assert_eq!(f.repo.recovery_groups().unwrap(), groups);
    assert!(!f.repo.recovery_interrupted());
}

#[test]
fn ignored_collision_and_corrupt_backup_do_not_write() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("local.tmp"), "original").unwrap();
    fs::write(p.join("base"), "local").unwrap();
    change(&f.peer, "remote");
    send(&f);
    assert!(run(&f.repo, pull()).is_err());
    finish(&f.repo, "");
    let g = f.repo.recovery_groups().unwrap().remove(0);
    fs::write(p.join(".git/info/exclude"), "local.tmp\n").unwrap();
    fs::write(p.join("local.tmp"), "ignored").unwrap();
    let plan = f.repo.plan_recovery(&g.id, 0, "").unwrap();
    assert!(plan.reason.unwrap().contains("local.tmp"));
    assert_eq!(fs::read(p.join("local.tmp")).unwrap(), b"ignored");
    fs::write(p.join(".git/info/exclude"), "").unwrap();
    let plan = f.repo.plan_recovery(&g.id, 0, "").unwrap();
    assert_eq!(plan.reason, None);
    fs::write(
        p.join(".git/gitflux-recovery").join(&g.id).join("0.json"),
        "bad",
    )
    .unwrap();
    let head = git(p, &["rev-parse", "HEAD"]);
    assert!(f.repo.restore_recovery(&plan, "").is_err());
    assert_eq!(head, git(p, &["rev-parse", "HEAD"]));
    assert_eq!(fs::read(p.join("local.tmp")).unwrap(), b"ignored");
}

#[test]
fn external_push_on_another_branch_remains_read_only_after_remote_moves() {
    let f = two_stage_fixture();
    let p = f.repo.path();
    finish_merge(&f);
    let g = f.repo.recovery_groups().unwrap().remove(0);
    git(
        p,
        &["push", f.bare.to_str().unwrap(), "HEAD:refs/heads/other"],
    );
    git(&f.peer, &["fetch", "origin"]);
    git(&f.peer, &["switch", "other"]);
    commit(&f.peer, "next");
    send_other(&f);
    assert_eq!(
        f.repo
            .plan_recovery(&g.id, 0, "")
            .unwrap()
            .reason
            .as_deref(),
        Some(i18n::ui().recovery_published)
    );
    git(&f.peer, &["push", "origin", "--delete", "other"]);
    assert_eq!(
        reopen(&f)
            .plan_recovery(&g.id, 0, "")
            .unwrap()
            .reason
            .as_deref(),
        Some(i18n::ui().recovery_published)
    );
}
fn send_other(f: &Fixture) {
    git(&f.peer, &["push", "origin", "other"]);
}

fn checksum(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}
#[test]
fn interrupted_write_checks_actual_state_and_never_replays() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("base"), "local").unwrap();
    change(&f.peer, "remote");
    send(&f);
    assert!(run(&f.repo, pull()).is_err());
    finish(&f.repo, "");
    let g = f.repo.recovery_groups().unwrap().remove(0);
    let plan = f.repo.plan_recovery(&g.id, 0, "").unwrap();
    f.repo.restore_recovery(&plan, "").unwrap();
    let safety = f
        .repo
        .recovery_groups()
        .unwrap()
        .into_iter()
        .find(|v| v.backup)
        .unwrap();
    let intent=serde_json::to_vec(&serde_json::json!({"group":g.id,"point":0,"backup":safety.id,"index_hash":checksum(b"prepared-index")})).unwrap();
    let marker = p.join(".git/gitflux-restore.json");
    let lock = p.join(".git/index.lock");
    let record = [checksum(&intent).as_bytes(), b"\n", &intent].concat();
    fs::write(&marker, &record).unwrap();
    fs::write(&lock, b"external-git").unwrap();
    let repo = reopen(&f);
    assert!(repo.check_recovery().is_err());
    assert_eq!(fs::read(&lock).unwrap(), b"external-git");
    fs::write(&lock, b"prepared-index").unwrap();
    repo.check_recovery().unwrap();
    assert!(!marker.exists() && !lock.exists());
    fs::write(&marker, record).unwrap();
    fs::write(p.join("base"), "user edit after crash").unwrap();
    let repo = reopen(&f);
    assert!(repo.check_recovery().is_err());
    assert_eq!(repo.recovery_groups().unwrap().len(), 2);
    let review = repo.plan_recovery(&g.id, 0, "").unwrap();
    assert!(review.reason.is_some());
    assert!(repo.restore_recovery(&review, "").is_err());
    assert_eq!(fs::read(p.join("base")).unwrap(), b"user edit after crash");
    assert!(marker.exists());
    let safety_review = repo.plan_recovery(&safety.id, 0, "").unwrap();
    assert!(safety_review.interrupted_backup);
    repo.keep_interrupted_state(&safety_review, "").unwrap();
    assert!(!marker.exists());
    assert_eq!(fs::read(p.join("base")).unwrap(), b"user edit after crash");
    assert_eq!(repo.recovery_groups().unwrap().len(), 2);
}

#[test]
fn clean_pull_large_files_and_recovery_footprint() {
    use std::time::Instant;
    let f = fixture();
    let p = f.repo.path();
    let heavy = std::env::var_os("GITFLUX_RECOVERY_BENCH").is_some();
    let count = if heavy { 2000 } else { 50 };
    let size = if heavy { 32 * 1024 * 1024 } else { 1024 * 1024 };
    let large = vec![0u8; size];
    fs::write(f.peer.join("large.bytes"), &large).unwrap();
    for i in 0..count {
        fs::write(
            f.peer.join(format!("source-{i}.cs")),
            format!("// foo {i}\n"),
        )
        .unwrap();
    }
    git(&f.peer, &["add", "."]);
    git(&f.peer, &["commit", "-m", "files"]);
    send(&f);
    run(&f.repo, pull()).unwrap();
    let control = f._tmp.path().join("control");
    git(f._tmp.path(), &["clone", "shared.git", "control"]);
    configure(&control);
    change(&f.peer, "update");
    send(&f);
    let start = Instant::now();
    git(&control, &["pull", "--ff-only", "origin", "main"]);
    let raw = start.elapsed();
    let start = Instant::now();
    run(&f.repo, pull()).unwrap();
    let ordinary = start.elapsed();
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    assert!(git(p, &["for-each-ref", "refs/gitflux/recovery"]).is_empty());
    fs::write(p.join("base"), "conflict").unwrap();
    change(&f.peer, "remote");
    send(&f);
    let start = Instant::now();
    assert!(run(&f.repo, pull()).is_err());
    let capture = start.elapsed();
    finish(&f.repo, "");
    let g = f.repo.recovery_groups().unwrap().remove(0);
    let saved: u64 = fs::read_dir(p.join(".git/gitflux-recovery").join(&g.id))
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    assert!(saved < size as u64);
    let start = Instant::now();
    let plan = f.repo.plan_recovery(&g.id, 0, "").unwrap();
    let preview = start.elapsed();
    let start = Instant::now();
    f.repo.restore_recovery(&plan, "").unwrap();
    let restore = start.elapsed();
    assert_eq!(fs::read(p.join("large.bytes")).unwrap(), large);
    eprintln!(
        "Recovery benchmark: files={count} binary={size} raw_git={raw:?} clean={ordinary:?} conflict={capture:?} preview={preview:?} restore={restore:?} group_bytes={saved}"
    );
}

#[test]
fn changing_setting_only_affects_the_next_confirmation() {
    for first_enabled in [true, false] {
        let (f, first) = confirm_prefix(first_enabled);
        let p = f.repo.path();
        let third = git(p, &["ls-files", "-u"]);
        let before = f.repo.recovery_groups().unwrap();
        assert_eq!(before.len(), usize::from(first_enabled));
        let repo = reopen(&f);
        let plan = preview(&repo, &Fake(|_: &str| answer("third")));
        assert!(plan.uses_recovery_setting());
        repo.apply_conflict_preview_with_recovery(plan, "third", !first_enabled, |_, _| Ok(()))
            .result
            .unwrap();
        let groups = repo.recovery_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].points.len(), 1);
        if first_enabled {
            assert_eq!(groups[0].points, before[0].points);
        }
        let restore = repo.plan_recovery(&groups[0].id, 0, "").unwrap();
        let draft = repo.restore_recovery(&restore, "").unwrap();
        let expected = if first_enabled {
            ("first", first)
        } else {
            ("third", third)
        };
        assert_eq!((draft.as_str(), git(p, &["ls-files", "-u"])), expected);
    }
}

fn local_conflict() -> Fixture {
    let f = fixture();
    fs::write(f.repo.path().join("base"), "local").unwrap();
    change(&f.peer, "remote");
    send(&f);
    assert!(run(&f.repo, pull()).is_err());
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    f
}

#[test]
fn first_point_pin_failure_retains_preview_and_allows_retry_or_manual_completion() {
    for manual in [false, true] {
        let f = local_conflict();
        let p = f.repo.path();
        let id = f.repo.active_pull().unwrap();
        let path = p.join(".git/refs/gitflux/recovery").join(&id);
        fs::create_dir_all(&path).unwrap();
        let obstacle = path.join("p0");
        fs::write(&obstacle, "blocked").unwrap();
        let plan = preview(&f.repo, &Fake(|_: &str| answer("merged")));
        let index = git(p, &["ls-files", "-s"]);
        let bytes = fs::read(p.join("base")).unwrap();
        let report = f
            .repo
            .apply_conflict_preview_with_recovery(plan, "draft", true, |_, _| {
                panic!("write started")
            });
        assert!(report.result.is_err() && report.draft.is_empty());
        assert_eq!(git(p, &["ls-files", "-s"]), index);
        assert_eq!(fs::read(p.join("base")).unwrap(), bytes);
        assert!(f.repo.recovery_groups().unwrap().is_empty());
        assert!(!p.join(".git/gitflux-recovery").join(&id).exists());
        fs::remove_file(obstacle).unwrap();
        let plan = *report.retry_preview.unwrap();
        if manual {
            drop(plan);
            fs::write(p.join("base"), "manual").unwrap();
            git(p, &["add", "base"]);
            f.repo.resume_pull().unwrap();
            assert!(f.repo.recovery_groups().unwrap().is_empty());
        } else {
            f.repo
                .apply_conflict_preview_with_recovery(plan, "draft", true, |_, _| Ok(()))
                .result
                .unwrap();
            let groups = f.repo.recovery_groups().unwrap();
            assert_eq!(groups.len(), 1);
            assert_eq!(groups[0].points.len(), 1);
            assert_eq!(groups[0].points[0].phase, "work");
        }
        assert!(!f.repo.pull_pending());
    }
}

#[cfg(windows)]
#[test]
fn locked_untracked_file_only_blocks_opt_in_and_retry_rejects_stale_input() {
    use std::os::windows::fs::OpenOptionsExt;
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("base"), "local").unwrap();
    fs::write(p.join("private.bytes"), "locked").unwrap();
    change(&f.peer, "remote");
    send(&f);
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(p.join("private.bytes"))
        .unwrap();
    assert!(run(&f.repo, pull()).is_err());
    assert!(f.repo.pull_pending());
    drop(lock);
    let plan = preview(&f.repo, &Fake(|_: &str| answer("merged")));
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(p.join("private.bytes"))
        .unwrap();
    let report = f
        .repo
        .apply_conflict_preview_with_recovery(plan, "draft", true, |_, _| panic!("write started"));
    assert!(format!("{:#}", report.result.unwrap_err()).contains("private.bytes"));
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    drop(lock);
    fs::write(p.join("base"), "user edit").unwrap();
    let stale = f.repo.apply_conflict_preview_with_recovery(
        *report.retry_preview.unwrap(),
        "draft",
        false,
        |_, _| panic!("stale"),
    );
    assert!(stale.result.is_err() && stale.retry_preview.is_none());
    assert_eq!(fs::read(p.join("base")).unwrap(), b"user edit");
}

#[test]
fn interrupted_restore_blocks_even_when_disabled() {
    let f = local_conflict();
    let p = f.repo.path();
    let plan = preview(&f.repo, &Fake(|_: &str| answer("merged")));
    let index = git(p, &["ls-files", "-s"]);
    fs::write(p.join(".git/gitflux-restore.json"), "unverified").unwrap();
    let result = f.repo.apply_conflict_preview(plan);
    assert!(result.result.is_err() && result.retry_preview.is_none());
    assert_eq!(git(p, &["ls-files", "-s"]), index);
    assert!(f.repo.recovery_groups().unwrap().is_empty());
}

#[test]
fn old_pull_journals_still_checkpoint_with_or_without_an_existing_group() {
    for existing in [false, true] {
        let f = local_conflict();
        let id = f.repo.active_pull().unwrap();
        let journal = f.repo.path().join(".git/gitflux-pull.json");
        let mut old: serde_json::Value =
            serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
        assert_eq!(
            old.as_object_mut().unwrap().remove("configurable_recovery"),
            Some(true.into())
        );
        fs::write(&journal, serde_json::to_vec(&old).unwrap()).unwrap();
        if existing {
            legacy_group(&f, &id, &["base"]);
        }
        let repo = reopen(&f);
        let plan = preview(&repo, &Fake(|_: &str| answer("merged")));
        assert!(!plan.uses_recovery_setting() && plan.needs_recovery(false));
        repo.apply_conflict_preview(plan).result.unwrap();
        let groups = repo.recovery_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].points.len(), 1 + usize::from(existing));
        assert_eq!(groups[0].points.last().unwrap().phase, "work");
    }
}

#[test]
fn confirming_only_the_text_file_saves_the_entire_pull_conflict() {
    let f = fixture();
    let p = f.repo.path();
    for (root, n) in [(p, 1), (&*f.peer, 2)] {
        fs::write(root.join("asset.bytes"), [0, n]).unwrap();
        fs::write(root.join("base"), format!("side {n}\n")).unwrap();
        git(root, &["add", "base", "asset.bytes"]);
        git(root, &["commit", "-m", "parallel"]);
    }
    send(&f);
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    assert!(f.repo.integrate(&d, Integration::Merge).is_err());
    let stages = git(p, &["ls-files", "-u"]);
    let binary = git(p, &["ls-files", "-u", "--", "asset.bytes"]);
    let plan = preview(&f.repo, &Fake(|_: &str| answer("merged")));
    assert_eq!(plan.files().count(), 1);
    assert_eq!(plan.skipped().len(), 1);
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    f.repo
        .apply_conflict_preview_with_recovery(plan, "before partial", true, |_, _| Ok(()))
        .result
        .unwrap();
    assert_eq!(git(p, &["ls-files", "-u"]), binary);
    assert_eq!(git(p, &["show", ":base"]), "merged");
    git(p, &["add", "asset.bytes"]);
    git(p, &["commit", "--no-edit"]);
    f.repo.resume_pull().unwrap();
    let groups = f.repo.recovery_groups().unwrap();
    assert_eq!(groups[0].points.len(), 1);
    let restore = f.repo.plan_recovery(&groups[0].id, 0, "").unwrap();
    assert_eq!(
        f.repo.restore_recovery(&restore, "").unwrap(),
        "before partial"
    );
    assert_eq!(git(p, &["ls-files", "-u"]), stages);
}

#[test]
fn legacy_and_new_points_share_publication_guards() {
    let f = fixture();
    let p = f.repo.path();
    change(&f.peer, "upstream");
    send(&f);
    legacy_group(&f, "101", &["base"]);
    run(&f.repo, pull()).unwrap();
    commit(p, "private");
    let allowed = f.repo.plan_recovery("101", 0, "").unwrap();
    assert_eq!(allowed.reason, None);
    let offline = f._tmp.path().join("offline.git");
    fs::rename(&f.bare, &offline).unwrap();
    let denied = f.repo.plan_recovery("101", 0, "").unwrap();
    assert_eq!(denied.reason.as_deref(), Some(i18n::ui().recovery_unknown));
    assert!(!f.repo.recovery_diff(&denied, "base").unwrap().is_empty());
    fs::rename(&offline, &f.bare).unwrap();
    run(&f.repo, push(false)).unwrap();
    let denied = reopen(&f).plan_recovery("101", 0, "").unwrap();
    assert_eq!(
        denied.reason.as_deref(),
        Some(i18n::ui().recovery_published)
    );
    assert!(f.repo.restore_recovery(&allowed, "").is_err());
}

// Simulate a point from a machine allowed to create symlinks. This exercises
// parsing, diff, confirmation and preflight even on a locked-down Windows host.
#[test]
fn external_link_preflight_before_any_replacement() {
    let f = fixture();
    let p = f.repo.path();
    let outside = f._tmp.path().join("outside-test");
    fs::write(&outside, "private target content").unwrap();
    // legacy_group stores a private copy. A file identical to its index blob
    // would be recaptured as a Git object instead, obscuring the link check.
    fs::write(p.join("base"), "saved work").unwrap();
    legacy_group(&f, "123", &["base"]);
    let dir = p.join(".git/gitflux-recovery/123");
    let mut point: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("0.json")).unwrap()).unwrap();
    point["files"]["ext"] = serde_json::json!({"target":outside.as_os_str(),"directory":false});
    point["files"]["missing-dir"] = serde_json::json!({"target":std::ffi::OsString::from("../not-there"),"directory":cfg!(windows)});
    let data = serde_json::to_vec(&point).unwrap();
    fs::write(dir.join("0.json"), &data).unwrap();
    let mut group: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("record")).unwrap()[65..]).unwrap();
    group["points"][0]["checksum"] = checksum(&data).into();
    let record = serde_json::to_vec(&group).unwrap();
    fs::write(
        dir.join("record"),
        [checksum(&record).as_bytes(), b"\n", &record].concat(),
    )
    .unwrap();
    fs::write(p.join("base"), "local unsaved").unwrap();
    let old_index = git(p, &["ls-files", "-s"]);
    let head = git(p, &["rev-parse", "HEAD"]);
    let repo = reopen(&f);
    let plan = repo.plan_recovery("123", 0, "").unwrap();
    assert!(plan.reason.is_none(), "{:?}", plan.reason);
    let links = plan.links_to_restore().collect::<Vec<_>>();
    assert_eq!(links.len(), 2);
    assert!(links[0].1.contains("outside-test"));
    assert!(links[1].1.contains("not-there"));
    let diff = repo.recovery_diff(&plan, "ext").unwrap();
    assert!(diff.contains("outside-test") && !diff.contains("private target content"));
    #[cfg(windows)]
    let denied = std::os::windows::fs::symlink_file(&outside, f._tmp.path().join("probe"))
        .is_err_and(|e| e.raw_os_error() == Some(1314));
    #[cfg(not(windows))]
    let denied = false;
    let result = repo.restore_recovery(&plan, "");
    if denied {
        let reason = format!("{:#}", result.unwrap_err());
        assert!(
            reason.contains("ext") && reason.contains(i18n::ui().recovery_link_failed),
            "{reason}"
        );
        assert_eq!(fs::read(p.join("base")).unwrap(), b"local unsaved");
        assert_eq!(git(p, &["ls-files", "-s"]), old_index);
        assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
        assert!(!repo.recovery_interrupted());
        assert_eq!(repo.recovery_groups().unwrap().len(), 1);
    } else {
        result.unwrap();
        assert_eq!(fs::read(p.join("base")).unwrap(), b"saved work");
        assert_eq!(fs::read_link(p.join("ext")).unwrap(), outside);
        assert_eq!(
            fs::read_link(p.join("missing-dir")).unwrap(),
            Path::new("../not-there")
        );
        assert!(p.join("ext").is_symlink());
        assert!(p.join("missing-dir").is_symlink());
        assert!(
            repo.plan_recovery("123", 0, "")
                .unwrap()
                .links_to_restore()
                .next()
                .is_none()
        );
    }
    assert_eq!(fs::read(outside).unwrap(), b"private target content");
}

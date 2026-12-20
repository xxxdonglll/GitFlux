use super::*;
use ai_core::{ModelProvider, Request, Response, Stop};
use std::sync::Mutex;
struct Fake<F>(F);
impl<F: Fn(&str) -> String + Sync + Send> ModelProvider for Fake<F> {
    fn generate(&self, q: Request<'_>, _: &Stop<'_>) -> anyhow::Result<Response> {
        Ok(Response {
            json: (self.0)(q.data),
            tokens: None,
        })
    }
}
fn answer(s: &str) -> String {
    serde_json::json!({"answers":[{"id":1,"text":s}]}).to_string()
}
fn subject() -> String {
    serde_json::json!({"title":"更新功能","body":"只包含暂存内容"}).to_string()
}
fn change(path: &Path, text: &str) {
    fs::write(path.join("base"), text).unwrap();
    git(path, &["commit", "-am", text]);
}
fn send(f: &Fixture) {
    git(&f.peer, &["push", "origin", "main"]);
}
fn solve(f: &Fixture, model: &dyn ModelProvider) -> anyhow::Result<String> {
    let id = f.repo.active_pull().unwrap();
    f.repo.solve_pull(&id, model, &Cancel::default(), |_| {})
}
#[test]
fn only_staged_secrets_excluded_and_stale_answers_discarded() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("base"), "STAGED").unwrap();
    fs::write(p.join(".env.local"), "PRIVATE").unwrap();
    git(p, &["add", "-f", "base", ".env.local"]);
    fs::write(p.join("base"), "UNSTAGED").unwrap();
    let c = Cancel::default();
    let status = f.repo.status(&c).unwrap();
    let out = f
        .repo
        .generate_message(
            &status,
            false,
            &Fake(|input: &str| {
                assert!(
                    input.contains("STAGED")
                        && !input.contains("UNSTAGED")
                        && !input.contains("PRIVATE")
                );
                fs::write(p.join("base"), "STILL UNSTAGED").unwrap();
                subject()
            }),
            &c,
        )
        .unwrap();
    assert_eq!(out.omitted.len(), 1);
    assert_eq!(out.message, "更新功能\n\n只包含暂存内容");
    assert!(
        f.repo
            .generate_message(
                &status,
                false,
                &Fake(|_: &str| {
                    git(p, &["add", "base"]);
                    subject()
                }),
                &c
            )
            .is_err()
    );
}
#[test]
fn initial_and_amended_root_use_empty_tree() {
    let root = tempfile::tempdir().unwrap();
    let repo = Repository::create(&root.path().join("repo"), Path::new("git"), None).unwrap();
    let p = repo.path();
    configure(p);
    fs::write(p.join("new"), "index_v1\n").unwrap();
    git(p, &["add", "new"]);
    for amend in [false, true] {
        let c = Cancel::default();
        repo.generate_message(
            &repo.status(&c).unwrap(),
            amend,
            &Fake(|data: &str| {
                assert!(data.contains("+index_v1"));
                subject()
            }),
            &c,
        )
        .unwrap();
        if !amend {
            git(p, &["commit", "-m", "root"]);
        }
    }
}
#[test]
fn fast_forward_restores_both_layers_without_touching_stash_stack() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("base"), "previous").unwrap();
    git(p, &["stash", "push"]);
    let prior = git(p, &["rev-parse", "stash"]);
    fs::write(p.join("base"), "index").unwrap();
    git(p, &["add", "base"]);
    fs::write(p.join("base"), "disk").unwrap();
    commit(&f.peer, "other");
    send(&f);
    run(&f.repo, pull()).unwrap();
    assert_eq!(git(p, &["show", ":base"]), "index");
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "disk");
    assert_eq!(git(p, &["rev-parse", "stash"]), prior);
    assert!(!f.repo.pull_pending());
}
#[test]
fn only_restore_conflict_no_extra_commit_and_reload() {
    let f = fixture();
    let p = f.repo.path();
    change(&f.peer, "server\n");
    send(&f);
    fs::write(p.join("base"), "disk\n").unwrap();
    assert!(run(&f.repo, pull()).is_err());
    let head = git(p, &["rev-parse", "HEAD"]);
    assert_eq!(git(&f.peer, &["rev-parse", "HEAD"]), head);
    let reopened = Repository::open(p, Path::new("git")).unwrap();
    let id = reopened.active_pull().unwrap();
    reopened
        .solve_pull(
            &id,
            &Fake(|s: &str| {
                assert!(s.contains("server") && s.contains("disk"));
                answer("combined")
            }),
            &Cancel::default(),
            |_| {},
        )
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(p, &["show", ":base"]), "server");
    assert_eq!(
        fs::read_to_string(p.join("base")).unwrap().trim(),
        "combined"
    );
    assert!(git(p, &["ls-files", "-u"]).is_empty());
    assert!(!f.repo.pull_pending());

    // A second pull must require fresh consent, even for the same file, model and branch.
    git(p, &["add", "base"]);
    change(&f.peer, "server version two\n");
    send(&f);
    assert!(run(&f.repo, pull()).is_err());
    let next = f.repo.active_pull().unwrap();
    assert_ne!(id, next);
    let untouched = fs::read(p.join("base")).unwrap();
    let never = Fake(|_: &str| panic!("old consent must not reach a model"));
    assert!(
        f.repo
            .solve_pull(&id, &never, &Cancel::default(), |_| {})
            .is_err()
    );
    assert_eq!(fs::read(p.join("base")).unwrap(), untouched);
    solve(&f, &Fake(|_: &str| answer("second combined"))).unwrap();
    assert_eq!(git(p, &["show", "HEAD:base"]), "server version two");
    assert_eq!(git(p, &["show", ":base"]), "second combined");
    assert!(git(p, &["diff", "--name-only"]).is_empty());
    assert!(!f.repo.pull_pending());
}
#[test]
fn two_phase_one_click_does_not_commit_dirty_content() {
    let f = fixture();
    let p = f.repo.path();
    change(p, "local\n");
    change(&f.peer, "remote\n");
    send(&f);
    fs::write(p.join("base"), "speed\n").unwrap();
    fs::write(p.join("UI.cs"), "fix\n").unwrap();
    git(p, &["add", "base", "UI.cs"]);
    fs::write(p.join("base"), "speed and log\n").unwrap();
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    assert!(f.repo.integrate(&d, Integration::Merge).is_err());
    let calls = Mutex::new(0);
    let msg = solve(
        &f,
        &Fake(|data: &str| {
            let mut count = calls.lock().unwrap();
            *count += 1;
            if *count == 1 {
                assert!(
                    !data.contains("speed") && data.contains("local") && data.contains("remote")
                );
                answer("combined")
            } else {
                assert!(data.contains("speed and log"));
                answer("combined speed and log")
            }
        }),
    )
    .unwrap();
    assert_eq!(*calls.lock().unwrap(), 2);
    assert!(msg.contains("退回未暂存"));
    assert_eq!(git(p, &["show", "HEAD:base"]), "combined");
    assert_eq!(git(p, &["show", ":base"]), "combined");
    assert_eq!(git(p, &["show", ":UI.cs"]), "fix");
    assert_eq!(
        fs::read_to_string(p.join("base")).unwrap().trim(),
        "combined speed and log"
    );
    let c = Cancel::default();
    f.repo
        .generate_message(
            &f.repo.status(&c).unwrap(),
            false,
            &Fake(|s: &str| {
                assert!(s.contains("UI.cs") && !s.contains("speed"));
                subject()
            }),
            &c,
        )
        .unwrap();
    assert!(!f.repo.pull_pending());
}
#[test]
fn two_rebase_rounds_and_cancellation() {
    let f = fixture();
    let p = f.repo.path();
    change(p, "first\n");
    change(p, "second\n");
    change(&f.peer, "remote\n");
    send(&f);
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    let d = f.repo.preview_pull_rebase(d, &Cancel::default()).unwrap();
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    let c = Cancel::default();
    let id = f.repo.active_pull().unwrap();
    let before = fs::read(p.join("base")).unwrap();
    assert!(
        f.repo
            .solve_pull(
                &id,
                &Fake(|_: &str| {
                    c.cancel();
                    answer("bad")
                }),
                &c,
                |_| {}
            )
            .is_err()
    );
    assert_eq!(fs::read(p.join("base")).unwrap(), before);
    let calls = Mutex::new(0);
    solve(
        &f,
        &Fake(|s: &str| {
            let mut i = calls.lock().unwrap();
            *i += 1;
            if *i == 1 {
                assert!(s.contains("first"));
                answer("part one")
            } else {
                assert!(s.contains("second") && s.contains("part one"));
                answer("done")
            }
        }),
    )
    .unwrap();
    assert_eq!(*calls.lock().unwrap(), 2);
    assert_eq!(git(p, &["show", "HEAD:base"]), "done");
    assert_eq!(git(p, &["rev-parse", "HEAD~2"]), d.fetched());
}
#[test]
fn external_edit_during_request_is_preserved() {
    let (f, _, _) = conflicted_pull();
    let p = f.repo.path();
    assert!(
        solve(
            &f,
            &Fake(|_: &str| {
                fs::write(p.join("base"), "manual").unwrap();
                answer("stale")
            })
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "manual");
    assert!(f.repo.pull_pending());
}
#[test]
fn unrelated_staging_is_not_included_in_merge() {
    let (f, _, _) = conflicted_pull();
    let p = f.repo.path();
    let old = git(p, &["rev-parse", "HEAD"]);
    let disk = fs::read(p.join("base")).unwrap();
    assert!(
        solve(
            &f,
            &Fake(|_: &str| {
                fs::write(p.join("unrelated.txt"), "extra").unwrap();
                git(p, &["add", "unrelated.txt"]);
                answer("must not apply")
            })
        )
        .is_err()
    );
    assert_eq!(disk, fs::read(p.join("base")).unwrap());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), old);
    assert_eq!(git(p, &["show", ":unrelated.txt"]), "extra");
}
#[test]
fn normal_partial_stage_after_conflicted_history() {
    let f = fixture();
    let p = f.repo.path();
    let lines = |first: &str, speed: &str, log: &str| {
        format!("{first}\na\nb\nc\nd\ne\n{speed}\nf\ng\nh\ni\nj\n{log}\n")
    };
    change(p, &lines("local", "old", "no log"));
    change(&f.peer, &lines("remote", "old", "no log"));
    send(&f);
    fs::write(p.join("base"), lines("local", "new", "no log")).unwrap();
    git(p, &["add", "base"]);
    fs::write(p.join("base"), lines("local", "new", "debug")).unwrap();
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    assert!(f.repo.integrate(&d, Integration::Merge).is_err());
    solve(
        &f,
        &Fake(|data: &str| {
            assert!(!data.contains("debug"));
            answer(&lines("merged", "old", "no log"))
        }),
    )
    .unwrap();
    assert_eq!(
        git(p, &["show", "HEAD:base"]),
        lines("merged", "old", "no log").trim()
    );
    assert_eq!(
        git(p, &["show", ":base"]),
        lines("merged", "new", "no log").trim()
    );
    assert_eq!(
        fs::read_to_string(p.join("base"))
            .unwrap()
            .replace("\r\n", "\n"),
        lines("merged", "new", "debug")
    );
    let c = Cancel::default();
    f.repo
        .generate_message(
            &f.repo.status(&c).unwrap(),
            false,
            &Fake(|s: &str| {
                assert!(s.contains("+new") && !s.contains("debug"));
                subject()
            }),
            &c,
        )
        .unwrap();
}
#[test]
fn ignored_collision_and_dirty_abort_preserve_work() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join(".git/info/exclude"), "ignored.txt\n").unwrap();
    fs::write(p.join("ignored.txt"), "mine").unwrap();
    commit(&f.peer, "ignored.txt");
    send(&f);
    fs::write(p.join("base"), "dirty").unwrap();
    assert!(run(&f.repo, pull()).is_err());
    assert_eq!(fs::read_to_string(p.join("ignored.txt")).unwrap(), "mine");
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "dirty");
    assert!(!f.repo.pull_pending());
}
#[test]
fn abort_after_reopening_restores_automatic_stash() {
    let f = fixture();
    let p = f.repo.path();
    change(p, "my commit");
    change(&f.peer, "their commit");
    send(&f);
    fs::write(p.join("base"), "my draft").unwrap();
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    assert!(f.repo.integrate(&d, Integration::Merge).is_err());
    let reopened = Repository::open(p, Path::new("git")).unwrap();
    let file = p.join(".git/MERGE_HEAD");
    let expected = fs::read(&file).unwrap();
    fs::write(&file, format!("{}\n", git(p, &["rev-parse", "HEAD^"]))).unwrap();
    assert!(
        reopened
            .execute(&git_model::Action::Abort("merge".into()))
            .is_err()
    );
    assert!(reopened.pull_pending());
    fs::write(file, expected).unwrap();
    reopened
        .execute(&git_model::Action::Abort("merge".into()))
        .unwrap();
    assert_eq!(git(p, &["show", "HEAD:base"]), "my commit");
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "my draft");
    assert!(!reopened.pull_pending());
}

// Recreate a stopped process using only Git objects and the on-disk journal.
fn interrupted(f: &Fixture, phase: &str, applied: bool) -> (String, String) {
    let p = f.repo.path();
    let old = git(p, &["rev-parse", "HEAD"]);
    fs::write(p.join("base"), "index").unwrap();
    git(p, &["add", "base"]);
    fs::write(p.join("base"), "work").unwrap();
    let stash = git(p, &["stash", "create"]);
    let id = "123456789";
    git(
        p,
        &["update-ref", &format!("refs/gitflux/pull/{id}/base"), &old],
    );
    git(
        p,
        &[
            "update-ref",
            &format!("refs/gitflux/pull/{id}/work"),
            &stash,
        ],
    );
    if phase != "Protect" {
        git(
            p,
            &[
                "restore",
                "--staged",
                "--worktree",
                "--source=HEAD",
                "--",
                "base",
            ],
        );
    }
    let completed = matches!(phase, "Applying" | "Index");
    if applied {
        git(p, &["stash", "apply", &stash]);
    }
    let journal = serde_json::json!({"id":id,"branch":"main","original":old,"target":old,"stash":stash,"phase":phase,
    "integrated":completed.then_some(&old),"operation_head":null,"staged":[],"rebase":false});
    fs::write(p.join(".git/gitflux-pull.json"), journal.to_string()).unwrap();
    (id.to_string(), stash)
}
#[test]
fn journal_recovery_verifies_each_layer_before_cleanup() {
    for phase in ["Protect", "Integrate", "Applying", "Index"] {
        let f = fixture();
        let p = f.repo.path();
        interrupted(&f, phase, matches!(phase, "Applying" | "Index"));
        let reopened = Repository::open(p, Path::new("git")).unwrap();
        reopened.resume_pull().unwrap();
        assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "work");
        assert_eq!(git(p, &["show", ":base"]), "index");
        assert!(!reopened.pull_pending());
        assert!(reopened.resume_pull().is_err());
    }
}
#[test]
fn uncertain_restore_never_reapplies_and_can_be_kept_as_stash() {
    let f = fixture();
    let p = f.repo.path();
    let (id, stash) = interrupted(&f, "Applying", false);
    fs::write(p.join("base"), "external").unwrap();
    assert!(f.repo.resume_pull().is_err());
    assert!(f.repo.pull_pending());
    assert!(f.repo.keep_pull_backup("another").is_err());
    f.repo.keep_pull_backup(&id).unwrap();
    assert_eq!(git(p, &["rev-parse", "stash"]), stash);
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "external");
    assert!(!f.repo.pull_pending());
}
#[test]
fn invalid_model_cannot_change_index_or_disk() {
    let (f, _, _) = conflicted_pull();
    let p = f.repo.path();
    let index = git(p, &["ls-files", "--stage"]);
    let before = fs::read(p.join("base")).unwrap();
    let result = solve(
        &f,
        &Fake(|_: &str| r#"{"answers":[{"id":1,"text":"x","path":"../outside"}]}"#.into()),
    );
    assert!(result.is_err());
    assert_eq!(git(p, &["ls-files", "--stage"]), index);
    assert_eq!(fs::read(p.join("base")).unwrap(), before);
}

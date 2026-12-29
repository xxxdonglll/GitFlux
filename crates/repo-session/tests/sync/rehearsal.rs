use super::*;
use repo_session::{ConflictPreview, PreviewOptions};
#[cfg(windows)]
#[path = "artifacts.rs"]
mod artifacts;
#[path = "one_click.rs"]
mod one_click;
#[path = "special.rs"]
mod special;
fn preview(f: &Fixture, model: &dyn ModelProvider, c: &Cancel) -> anyhow::Result<ConflictPreview> {
    f.repo.preview_conflicts(
        &f.repo.status(c)?,
        f.repo.active_pull().as_deref(),
        PreviewOptions {
            access: Default::default(),
            model,
            checks: &Default::default(),
            cancel: c,
            observer: &|_| {},
        },
    )
}
fn snapshot(f: &Fixture) -> (String, String, Vec<u8>, Vec<u8>) {
    let p = f.repo.path();
    (
        git(p, &["rev-parse", "HEAD"]),
        git(p, &["ls-files", "-s"]),
        fs::read(p.join("base")).unwrap(),
        fs::read(p.join(".git/gitflux-pull.json")).unwrap(),
    )
}
fn rebase() -> Fixture {
    let f = fixture();
    change(f.repo.path(), "first\n");
    change(f.repo.path(), "second\n");
    change(&f.peer, "remote\n");
    send(&f);
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    let d = f.repo.preview_pull_rebase(d, &Cancel::default()).unwrap();
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    f
}
#[test]
fn two_round_confirmation() {
    let f = rebase();
    let before = snapshot(&f);
    let calls = Mutex::new(0);
    let preview = preview(
        &f,
        &Fake(|_: &str| {
            assert_eq!(snapshot(&f), before);
            let mut n = calls.lock().unwrap();
            *n += 1;
            answer(if *n == 1 { "one" } else { "two" })
        }),
        &Cancel::default(),
    )
    .unwrap();
    assert_eq!(preview.rounds(), 2);
    assert!(preview.diff(0, 0).unwrap().contains("+one"));
    assert_eq!(snapshot(&f), before);
    let mut events = vec![];
    f.repo
        .apply_conflict_preview_observed(preview, |round, done| {
            events.push((round, done));
            Ok(())
        })
        .result
        .unwrap();
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    assert_eq!(events, [(1, false), (1, true), (2, false), (2, true)]);
    assert_eq!(git(f.repo.path(), &["show", "HEAD:base"]), "two");
    assert_eq!(*calls.lock().unwrap(), 2);
}
#[test]
fn stopped_second_round_preserves_first() {
    let f = rebase();
    let c = Cancel::default();
    let before = snapshot(&f);
    let calls = Mutex::new(0);
    let result = preview(
        &f,
        &Fake(|_: &str| {
            let mut n = calls.lock().unwrap();
            *n += 1;
            if *n == 2 {
                c.cancel()
            }
            answer("one")
        }),
        &c,
    );
    assert!(result.is_err());
    assert_eq!(*calls.lock().unwrap(), 2);
    assert_eq!(snapshot(&f), before);
}
#[test]
fn restore_and_discard() {
    let f = two_stage_fixture();
    let before = snapshot(&f);
    let model = Fake(|s: &str| {
        answer(if s.contains("margin=5") {
            "width=40;height=30;margin=5;"
        } else {
            "width=40;height=30;margin=1;"
        })
    });
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert_eq!(plan.rounds(), 2);
    assert!(plan.uses_recovery_setting());
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    drop(plan);
    assert_eq!(snapshot(&f), before);
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    f.repo.apply_conflict_preview(plan).result.unwrap();
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    assert!(!f.repo.pull_pending());
    assert!(
        fs::read_to_string(f.repo.path().join("base"))
            .unwrap()
            .contains("margin=5")
    );
}
#[test]
fn stale_preview_protects_manual_changes() {
    let f = two_stage_fixture();
    let before = snapshot(&f);
    let plan = preview(&f, &Fake(|_: &str| answer("merged")), &Cancel::default()).unwrap();
    let p = f.repo.path();
    fs::write(p.join("base"), "manual").unwrap();
    assert!(f.repo.apply_conflict_preview(plan).result.is_err());
    assert_eq!(git(p, &["ls-files", "-s"]), before.1);
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "manual");
}

#[test]
fn commit_exploration_obeys_all_three_scopes_and_exclusions() {
    use ai_core::{
        RepoAccess::*,
        rules::{Action, CommitRules, Rule},
    };
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("caller.cs"), "ProbeName index-version\n").unwrap();
    fs::write(p.join("private.cs"), "ProbeName blocked-rule\n").unwrap();
    fs::write(p.join("hidden.cs"), "ProbeName internal-note\n").unwrap();
    fs::write(
        p.join("credentials.txt"),
        "ProbeName token=private-fixture\n",
    )
    .unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "caller introduced"]);
    fs::write(p.join("caller.cs"), "ProbeName disk-version\n").unwrap();
    fs::write(p.join("scratch.cs"), "ProbeName untracked-version\n").unwrap();
    fs::write(p.join(".git/info/exclude"), "ignored.cs\n").unwrap();
    fs::write(p.join("ignored.cs"), "ProbeName ignored-version\n").unwrap();
    fs::write(p.join("base"), "staged-evidence\n").unwrap();
    git(p, &["add", "base"]);
    let c = Cancel::default();
    let status = f.repo.status(&c).unwrap();
    for (access, full, key) in [
        (Git, false, "ProbeName"),
        (Workspace, false, "ProbeName"),
        (All, true, "ProbeName"),
        (Git, true, "history:caller.cs"),
        (Git, false, "branch:main:caller.cs"),
        (Git, true, "branches"),
    ] {
        let mut rules = CommitRules {
            full_analysis: full,
            ..Default::default()
        };
        for (pattern, content) in [
            ("private.cs", false),
            ("internal-note", true),
            ("token=", true),
        ] {
            rules.rules.push(Rule {
                pattern: pattern.into(),
                content,
                enabled: true,
                action: Action::Exclude,
            });
        }
        let prepared = f.repo.prepare_message(&status, false, &rules, &c).unwrap();
        let mut job = ai::Analysis::new(prepared).unwrap();
        let calls = Mutex::new(0);
        let model = Fake(|s: &str| {
            let mut n = calls.lock().unwrap();
            *n += 1;
            assert!(s.contains("staged-evidence"));
            assert!(
                !s.contains("internal-note")
                    && !s.contains("blocked-rule")
                    && !s.contains("private-fixture")
            );
            if *n == 1 {
                return serde_json::json!({"repository":key}).to_string();
            }
            if key.starts_with("history:") {
                assert!(s.contains("caller introduced"));
            } else if key == "branches" {
                assert!(s.contains("main"));
            } else if key.starts_with("branch:") {
                assert!(s.contains("index-version"));
                assert!(!s.contains("disk-version"));
            } else {
                assert_eq!(s.contains("index-version"), access == Git, "{s}");
                assert_eq!(s.contains("disk-version"), access != Git, "{s}");
                assert_eq!(s.contains("untracked-version"), access != Git, "{s}");
                assert_eq!(s.contains("ignored-version"), access == All, "{s}");
            }
            subject()
        });
        let out = f
            .repo
            .analyze_message(&mut job, access, &model, &c, &mut |_| {})
            .unwrap();
        assert_eq!(out.requests, 2);
        assert_eq!(out.report.len(), 1);
        assert_eq!(out.report[0].path, "base");
    }
}

#[test]
fn feedback_and_extra_edits_are_previewed_without_staging_manual_work() {
    let f = fixture();
    let p = f.repo.path();
    git(p, &["switch", "-c", "topic"]);
    change(p, "fn PartnerOpen() { remote(); }\n");
    git(p, &["switch", "main"]);
    change(p, "fn PartnerOpen() { local(); }\n");
    let merged = Command::new("git")
        .current_dir(p)
        .args(["merge", "topic"])
        .output()
        .unwrap();
    assert!(!merged.status.success());
    fs::write(p.join("ui.txt"), "manual\nPartnerOpen();\n").unwrap();
    let c = Cancel::default();
    let feedback = Mutex::new(vec![]);
    let model = caller_fix();
    let before = git(p, &["ls-files", "-s"]);
    let plan = f
        .repo
        .preview_conflicts(
            &f.repo.status(&c).unwrap(),
            None,
            PreviewOptions {
                access: ai_core::RepoAccess::Workspace,
                model: &model,
                checks: &Default::default(),
                cancel: &c,
                observer: &|event| {
                    if let repo_session::ConflictActivity::File(ai::FileProgress::Feedback(s)) =
                        event
                    {
                        feedback.lock().unwrap().push(s)
                    }
                },
            },
        )
        .unwrap();
    assert_eq!(feedback.into_inner().unwrap(), ["Checking UI"]);
    assert_eq!(plan.files().count(), 2);
    assert_eq!(git(p, &["ls-files", "-s"]), before);
    assert!(plan.diff(0, 1).unwrap().contains("+PartnerOpen(id);"));
    assert!(
        fs::read_to_string(p.join("ui.txt"))
            .unwrap()
            .contains("PartnerOpen();")
    );
    f.repo.apply_conflict_preview(plan).result.unwrap();
    assert_eq!(
        fs::read_to_string(p.join("ui.txt")).unwrap(),
        "manual\nPartnerOpen(id);\n"
    );
    assert_eq!(git(p, &["diff", "--cached", "--name-only"]), "base");
}

#[test]
fn manual_rebase_advances_only_after_confirmation() {
    let f = fixture();
    let p = f.repo.path();
    git(p, &["switch", "-c", "topic"]);
    change(p, "incoming\n");
    git(p, &["switch", "main"]);
    change(p, "first\n");
    change(p, "second\n");
    let result = Command::new("git")
        .current_dir(p)
        .args(["rebase", "topic"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let head = git(p, &["rev-parse", "HEAD"]);
    let index = git(p, &["ls-files", "-s"]);
    let model = Fake(|s: &str| {
        answer(if s.contains("second") {
            "merged-two"
        } else {
            "merged-one"
        })
    });
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert_eq!(plan.rounds(), 2);
    assert_eq!(head, git(p, &["rev-parse", "HEAD"]));
    assert_eq!(index, git(p, &["ls-files", "-s"]));
    f.repo.apply_conflict_preview(plan).result.unwrap();
    assert_eq!(git(p, &["show", "HEAD:base"]), "merged-two");
    assert_eq!(git(p, &["branch", "--show-current"]), "main");
}
#[test]
fn failed_later_round_does_not_advance_source_or_change_message() {
    let f = rebase();
    let p = f.repo.path();
    let original = snapshot(&f);
    let msg = fs::read(p.join(".git/rebase-merge/message")).unwrap();
    let calls = Mutex::new(0);
    let model = Fake(|_: &str| {
        let mut n = calls.lock().unwrap();
        *n += 1;
        if *n == 1 {
            answer("trial")
        } else {
            serde_json::json!({"answers":[{"id":1,"text":null,"reason":"requires input"}]})
                .to_string()
        }
    });
    let partial = preview(&f, &model, &Cancel::default()).unwrap();
    assert_eq!(partial.skipped().len(), 1);
    assert_eq!(partial.files().count(), 1);
    assert_eq!(*calls.lock().unwrap(), 2);
    assert_eq!(snapshot(&f), original);
    assert_eq!(msg, fs::read(p.join(".git/rebase-merge/message")).unwrap());
    f.repo.apply_conflict_preview(partial).result.unwrap();
    assert_eq!(f.repo.status(&Cancel::default()).unwrap().conflicts, 1);
    assert_eq!(git(p, &["show", "HEAD:base"]), "trial");
}
fn caller_fix() -> impl ModelProvider {
    let calls = Mutex::new(0);
    Fake(move |s: &str| {
        let mut n = calls.lock().unwrap();
        *n += 1;
        match *n {
            1 => serde_json::json!({"search":"PartnerOpen","progress":"Checking UI"}),
            2 => {
                let v: serde_json::Value = serde_json::from_str(s).unwrap();
                let r = &v["related"]["results"][0];
                assert_eq!(r["path"], "ui.txt");
                assert_eq!(r["editable"], true);
                serde_json::json!({
                    "answers": [{
                        "id": 1, "text": "fn PartnerOpen(id) { local(); remote(); }",
                        "decision": decision("保留校验并传递分页参数")
                    }],
                    "edits": [{
                        "source": 1, "file": r["file"], "symbol": "PartnerOpen",
                        "old": "PartnerOpen();", "new": "PartnerOpen(id);"
                    }]
                })
            }
            3 => serde_json::json!({"ok":true,"reason":"Checks passed"}),
            _ => panic!(),
        }
        .to_string()
    })
}

#[test]
fn rebase_carries_the_related_fix_with_an_auto_merged_caller() {
    let f = fixture();
    let p = f.repo.path();
    git(p, &["switch", "-c", "topic"]);
    change(p, "fn PartnerOpen() { remote(); }\n");
    git(p, &["switch", "main"]);
    fs::write(p.join("ui.txt"), "PartnerOpen();\n").unwrap();
    git(p, &["add", "ui.txt"]);
    change(p, "fn PartnerOpen() { local(); }\n");
    let result = Command::new("git")
        .current_dir(p)
        .args(["rebase", "topic"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let plan = preview(&f, &caller_fix(), &Cancel::default()).unwrap();
    assert_eq!(plan.files().count(), 2);
    assert_eq!(git(p, &["show", ":ui.txt"]), "PartnerOpen();");
    assert!(plan.diff(0, 1).unwrap().contains("+PartnerOpen(id);"));
    f.repo.apply_conflict_preview(plan).result.unwrap();
    assert_eq!(git(p, &["show", "HEAD:ui.txt"]), "PartnerOpen(id);");
    assert!(git(p, &["status", "--porcelain"]).is_empty());
}

#[test]
fn agent_stamp_and_failed_intent_protect_the_original() {
    let f = rebase();
    let c = Cancel::default();
    let before = snapshot(&f);
    let stamp = f.repo.conflict_stamp(&c).unwrap();
    let calls = Mutex::new(0);
    let result = preview(
        &f,
        &Fake(|_: &str| {
            let mut n = calls.lock().unwrap();
            *n += 1;
            answer(if *n == 1 {
                "combined first"
            } else {
                "combined second"
            })
        }),
        &c,
    )
    .unwrap();
    assert_eq!(result.rounds(), 2);
    let mut observed = Vec::new();
    let report = f
        .repo
        .apply_conflict_preview_observed(result, |round, done| {
            observed.push((round, done));
            anyhow::bail!("simulated failed journal")
        });
    assert_eq!(observed, [(1, false)]);
    assert!(report.result.is_err() && report.retry_preview.is_none());
    assert!(report.draft.is_empty());
    assert_eq!(before, snapshot(&f));
    assert_eq!(stamp, f.repo.conflict_stamp(&c).unwrap());
    fs::write(f.repo.path().join("base"), "user edit").unwrap();
    assert_ne!(stamp, f.repo.conflict_stamp(&c).unwrap());
}

#[test]
fn failed_acknowledgement_cannot_repeat_an_advanced_round() {
    let f = rebase();
    let c = Cancel::default();
    let p = f.repo.path();
    let entry = snapshot(&f);
    // Replaying exactly the same text in both rounds would make the
    // second commit empty, stopping the rehearsal before fault injection.
    let model = Fake(|data: &str| {
        answer(if data.contains("second") {
            "joined again"
        } else {
            "joined"
        })
    });
    let first = preview(&f, &model, &c).unwrap();
    let duplicate = preview(&f, &model, &c).unwrap();
    let mut events = vec![];
    let report = f.repo.apply_conflict_preview_observed(first, |n, done| {
        events.push((n, done));
        if done {
            return Err(std::io::Error::from_raw_os_error(112).into());
        }
        Ok(())
    });
    assert!(report.result.is_err() && report.retry_preview.is_none());
    assert_eq!(events, [(1, false), (1, true)]);
    let after = snapshot(&f);
    assert_ne!(after.0, entry.0);
    assert_eq!(git(p, &["show", "HEAD:base"]), "joined");
    assert!(!git(p, &["ls-files", "-u"]).is_empty());
    assert!(f.repo.apply_conflict_preview(duplicate).result.is_err());
    assert_eq!(after, snapshot(&f));
}

#[test]
fn rebase_stamp_tracks_head_index_messages_and_conflicts() {
    let f = rebase();
    let c = Cancel::default();
    let p = f.repo.path();
    let get = || f.repo.conflict_stamp(&c).unwrap();
    let before = get();
    for file in ["base", ".git/rebase-merge/message", ".git/MERGE_MSG"] {
        let name = p.join(file);
        let previous = fs::read(&name).ok();
        fs::write(&name, "edit made after interruption").unwrap();
        assert_ne!(get(), before);
        if let Some(data) = previous {
            fs::write(&name, data).unwrap()
        } else {
            fs::remove_file(&name).unwrap()
        }
        assert_eq!(get(), before);
    }
    let head = p.join(".git/HEAD");
    let previous = fs::read(&head).unwrap();
    fs::write(&head, format!("{}\n", git(p, &["rev-parse", "HEAD^"]))).unwrap();
    assert_ne!(get(), before);
    fs::write(&head, previous).unwrap();
    assert_eq!(get(), before);
    fs::write(p.join("export.py"), "print(1)").unwrap();
    git(p, &["add", "export.py"]);
    assert_ne!(get(), before);
    let next = get();
    fs::write(p.join("export.py"), "print(2)").unwrap();
    git(p, &["add", "export.py"]);
    assert_ne!(get(), next);
}

#[test]
fn native_agent_advances_independent_rebase_then_confirms_only_verified_rounds() {
    for (finish, alter) in [(false, false), (true, false), (true, true)] {
        let f = fixture();
        let p = f.repo.path();
        for value in ["first\n", "second\n", "third\n"] {
            change(p, value);
        }
        change(&f.peer, "remote\n");
        send(&f);
        let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
            panic!()
        };
        let d = f.repo.preview_pull_rebase(d, &Cancel::default()).unwrap();
        assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
        let before = snapshot(&f);
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("预演 副本");
        let c = Cancel::default();
        let preview = f
            .repo
            .preview_native(
                &f.repo.status(&c).unwrap(),
                f.repo.active_pull().as_deref(),
                repo_session::NativePreviewOptions {
                    workspace: &workspace,
                    access: Default::default(),
                    cancel: &c,
                    observer: &|_| {},
                    checks: &Default::default(),
                    resume: false,
                },
                |dir| {
                    let count = if finish { 3 } else { 2 };
                    for i in 1..=count {
                        fs::write(dir.join("base"), format!("resolved-{i}\n"))?;
                        git(dir, &["add", "base"]);
                        let out = std::process::Command::new("git")
                            .args(["-c", "core.editor=true", "rebase", "--continue"])
                            .current_dir(dir)
                            .output()?;
                        assert_eq!(
                            out.status.success(),
                            i == 3,
                            "{}",
                            String::from_utf8_lossy(&out.stderr)
                        );
                        assert_eq!(snapshot(&f), before);
                    }
                    if alter {
                        git(dir, &["commit", "--amend", "-m", "different operation"]);
                    }
                    Ok(native_report(
                        "base",
                        &["first round", "second round", "third round"],
                    ))
                },
            )
            .unwrap();
        assert_eq!(snapshot(&f), before);
        let finish = finish && !alter;
        for (i, _, _, _, note) in preview.files() {
            assert!(note.contains(["first", "second", "third"][i]), "{note}");
        }
        assert_eq!(
            preview.completed_prefix(),
            if finish { None } else { Some(2) }
        );
        assert_eq!(preview.rounds(), 3);
        let mut events = vec![];
        f.repo
            .apply_conflict_preview_observed(preview, |i, done| {
                events.push((i, done));
                Ok(())
            })
            .result
            .unwrap();
        assert_eq!(events.len(), if finish { 6 } else { 4 });
        assert_eq!(
            git(p, &["show", "HEAD:base"]),
            if finish { "resolved-3" } else { "resolved-2" }
        );
        assert_eq!(f.repo.status(&c).unwrap().conflicts, usize::from(!finish));
    }
}

#[test]
fn native_agent_scope_rehearses_only_visible_layers_and_detects_changed_dependencies() {
    use ai_core::RepoAccess::*;
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("dep.txt"), "committed\n").unwrap();
    fs::write(p.join(".gitignore"), "secret.tmp\n").unwrap();
    git(p, &["add", "dep.txt", ".gitignore"]);
    git(p, &["commit", "-m", "context"]);
    git(p, &["switch", "-c", "topic"]);
    change(p, "remote\n");
    git(p, &["switch", "main"]);
    change(p, "local\n");
    assert!(
        !Command::new("git")
            .args(["merge", "topic"])
            .current_dir(p)
            .output()
            .unwrap()
            .status
            .success()
    );
    fs::write(p.join("dep.txt"), "staged\n").unwrap();
    git(p, &["add", "dep.txt"]);
    fs::write(p.join("dep.txt"), "disk\n").unwrap();
    fs::write(p.join("new.txt"), "new").unwrap();
    fs::write(p.join("secret.tmp"), "ignored").unwrap();
    let c = Cancel::default();
    for access in [Git, Workspace, All] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("preview");
        let plan = f
            .repo
            .preview_native(
                &f.repo.status(&c).unwrap(),
                None,
                repo_session::NativePreviewOptions {
                    workspace: &dir,
                    access,
                    cancel: &c,
                    checks: &Default::default(),
                    observer: &|_| {},
                    resume: false,
                },
                |root| {
                    fn measure(path: &std::path::Path) -> u64 {
                        fs::read_dir(path)
                            .unwrap()
                            .map(|item| {
                                let entry = item.unwrap();
                                let m = entry.metadata().unwrap();
                                if m.is_file() {
                                    m.len()
                                } else {
                                    measure(&entry.path())
                                }
                            })
                            .sum()
                    }
                    println!("agent copy {access:?} {} logical bytes", measure(root));
                    assert_eq!(git(root, &["show", ":dep.txt"]), "staged");
                    assert_eq!(
                        fs::read_to_string(root.join("dep.txt"))?.trim(),
                        if access == Git { "staged" } else { "disk" }
                    );
                    assert_eq!(root.join("new.txt").exists(), access != Git);
                    assert_eq!(root.join("secret.tmp").exists(), access == All);
                    fs::write(root.join("base"), "both\n")?;
                    git(root, &["add", "base"]);
                    Ok(native_report(
                        "base",
                        &["replace local and remote placeholders with both"],
                    ))
                },
            )
            .unwrap();
        assert!(plan.can_apply(), "{:?}", plan.skipped());
        if access == All {
            fs::write(p.join("new.txt"), "changed").unwrap();
            assert!(f.repo.apply_conflict_preview(plan).result.is_err());
        }
        assert_eq!(git(p, &["show", ":dep.txt"]), "staged");
        assert_eq!(fs::read_to_string(p.join("dep.txt")).unwrap(), "disk\n");
        assert_eq!(f.repo.status(&c).unwrap().conflicts, 1);
    }
}

#[test]
fn native_agent_restores_unstaged_layer_without_duplicate_commit() {
    let f = fixture();
    let p = f.repo.path();
    change(&f.peer, "server\n");
    send(&f);
    fs::write(p.join("base"), "disk\n").unwrap();
    assert!(run(&f.repo, pull()).is_err());
    let head = git(p, &["rev-parse", "HEAD"]);
    let c = Cancel::default();
    let root = tempfile::tempdir().unwrap();
    let plan = f
        .repo
        .preview_native(
            &f.repo.status(&c).unwrap(),
            f.repo.active_pull().as_deref(),
            repo_session::NativePreviewOptions {
                workspace: &root.path().join("workspace"),
                access: Default::default(),
                cancel: &c,
                checks: &Default::default(),
                observer: &|_| {},
                resume: false,
            },
            |dir| {
                fs::write(dir.join("base"), "combined\n")?;
                git(dir, &["add", "base"]);
                Ok(native_report("base", &["restored both edits"]))
            },
        )
        .unwrap();
    assert!(plan.can_apply(), "{:?}", plan.skipped());
    f.repo.apply_conflict_preview(plan).result.unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(p, &["show", ":base"]), "server");
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "combined\n");
    assert!(!f.repo.pull_pending());
}

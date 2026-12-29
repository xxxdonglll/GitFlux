//! The desktop policy is exercised against real Git indexes and operation
//! files, with synthetic responses and no agent credentials.
use super::*;
use repo_session::{CommitPolicy::ManualMerge, NativePreviewOptions};

fn desktop(f: &Fixture, model: &dyn ModelProvider) -> ConflictPreview {
    let c = Cancel::default();
    f.repo
        .preview_conflicts_with_policy(
            &f.repo.status(&c).unwrap(),
            f.repo.active_pull().as_deref(),
            PreviewOptions {
                access: Default::default(),
                model,
                checks: &Default::default(),
                cancel: &c,
                observer: &|_| {},
            },
            ManualMerge,
        )
        .unwrap()
}

fn agent(f: &Fixture, run: impl FnOnce(&Path) -> anyhow::Result<String>) -> ConflictPreview {
    let dir = tempfile::tempdir().unwrap();
    let c = Cancel::default();
    f.repo
        .preview_native_with_policy(
            &f.repo.status(&c).unwrap(),
            f.repo.active_pull().as_deref(),
            NativePreviewOptions {
                workspace: &dir.path().join("copy"),
                access: Default::default(),
                checks: &Default::default(),
                cancel: &c,
                observer: &|_| {},
                resume: false,
            },
            ManualMerge,
            run,
        )
        .unwrap()
}

#[test]
fn pull_merge_waits_for_user_commit_then_restores_unstaged_draft() {
    let f = two_stage_fixture();
    let p = f.repo.path();
    let before = snapshot(&f);
    let remote = git(&f.bare, &["rev-parse", "main"]);
    let plan = desktop(&f, &Fake(|_: &str| answer("width=40;height=30;margin=1;")));
    assert!(plan.can_auto_apply());
    assert_eq!(plan.rounds(), 1);
    assert_eq!(snapshot(&f), before);
    let report = f.repo.apply_conflict_preview(plan);
    let result = report.result.unwrap();
    assert!(result.contains(i18n::ui().ai_ready_merge));
    assert!(report.draft.is_empty());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), before.0);
    assert!(p.join(".git/MERGE_HEAD").is_file());
    assert_eq!(git(p, &["show", ":base"]), "width=40;height=30;margin=1;");
    assert!(f.repo.pull_pending());
    let state = f.repo.status(&Cancel::default()).unwrap();
    let message = f.repo.resolution_message(&state).unwrap();
    assert!(message.text().contains("- 先校验再分页"));
    assert!(!message.text().contains("增加校验"));
    let edited = format!("{}\n\nmanual note", message.text());
    // The manual commit succeeds and applying the stashed edit then conflicts.
    assert!(
        f.repo
            .continue_with_message(&state, &message, &edited)
            .is_err()
    );
    let head = git(p, &["rev-parse", "HEAD"]);
    assert_ne!(before.0, head);
    assert!(git(p, &["log", "-1", "--format=%B"]).contains("manual note"));
    let restore = agent(&f, |dir| {
        fs::write(dir.join("base"), "width=40;height=30;margin=5;\n")?;
        git(dir, &["add", "base"]);
        Ok(native_report("base", &["保留本地边距 5"]))
    });
    assert!(restore.can_auto_apply(), "{:?}", restore.skipped());
    let report = f.repo.apply_conflict_preview(restore);
    report.result.unwrap();
    assert_eq!(report.draft, ["- 保留本地边距 5"]);
    let text = repo_session::append_resolutions("用户原文", &report.draft);
    assert!(text.starts_with("用户原文") && text.ends_with("保留本地边距 5"));
    assert_eq!(repo_session::append_resolutions(&text, &report.draft), text);
    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(p, &["show", ":base"]), "width=40;height=30;margin=1;");
    assert!(
        fs::read_to_string(p.join("base"))
            .unwrap()
            .contains("margin=5")
    );
    assert!(!f.repo.pull_pending());
    assert_eq!(git(&f.bare, &["rev-parse", "main"]), remote);
}

#[test]
fn agent_partial_merge_applies_only_solved_paths_and_explains_the_rest() {
    let f = fixture();
    let p = f.repo.path();
    commit(p, "other");
    git(p, &["switch", "-c", "topic"]);
    fs::write(p.join("other"), "topic").unwrap();
    change(p, "topic\n");
    git(p, &["switch", "main"]);
    fs::write(p.join("other"), "local").unwrap();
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
    let head = git(p, &["rev-parse", "HEAD"]);
    let manual = git(p, &["ls-files", "-u", "other"]);
    assert_eq!(manual.lines().count(), 3);
    let none = agent(&f, |_| Ok(serde_json::json!({"files":[]}).to_string()));
    assert!(!none.can_auto_apply() && !none.can_apply());
    let plan = agent(&f, |dir| {
        fs::write(dir.join("base"), "both\n")?;
        git(dir, &["add", "base"]);
        Ok(serde_json::json!({"files":[
            {"round":1, "path":"base", "points":[decision("保留校验和分页")]},
            {"round":1, "path":"other", "note":"需要决定默认值"}
        ]})
        .to_string())
    });
    assert!(plan.can_auto_apply());
    let report = f.repo.apply_conflict_preview(plan);
    let result = report.result.unwrap();
    assert!(
        result.contains("other") && result.contains("需要决定默认值"),
        "{result}"
    );
    assert!(report.draft.is_empty());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(p, &["ls-files", "-u"]), manual);
    assert_eq!(git(p, &["show", ":base"]), "both");
    let message = fs::read_to_string(p.join(".git/MERGE_MSG")).unwrap();
    assert!(message.contains("保留校验和分页") && !message.contains("需要决定默认值"));
}

#[test]
fn full_and_partial_rebases_wait_for_a_single_batch_confirmation() {
    for partial in [false, true] {
        let f = rebase();
        let before = snapshot(&f);
        let n = Mutex::new(0);
        let plan = desktop(
            &f,
            &Fake(|_: &str| {
                let mut count = n.lock().unwrap();
                *count += 1;
                match *count {
                1 => answer("one"),
                _ if partial => serde_json::json!({"answers":[{"id":1,"text":null,"reason":"requires input"}]}).to_string(),
                _ => answer("two")
            }
            }),
        );
        assert!(plan.is_rebase() && plan.can_apply() && !plan.can_auto_apply());
        assert_eq!(plan.rounds(), 2);
        assert_eq!(snapshot(&f), before);
        let report =
            f.repo
                .apply_conflict_preview_with_recovery(plan, "draft", true, |_, _| Ok(()));
        report.result.unwrap();
        assert!(report.draft.is_empty());
        assert_eq!(f.repo.recovery_groups().unwrap()[0].points.len(), 1);
        assert_eq!(
            f.repo.status(&Cancel::default()).unwrap().conflicts,
            usize::from(partial)
        );
        let p = f.repo.path();
        assert_eq!(
            git(p, &["show", "HEAD:base"]),
            if partial { "one" } else { "two" }
        );
        let history = git(p, &["log", "team/main..HEAD", "--format=%B"]);
        assert_eq!(
            history.matches("- 先校验再分页").count(),
            if partial { 1 } else { 2 }
        );
        assert!(!history.contains("分页计数错误"));
    }
}

#[test]
fn backup_failure_holds_preview_and_rechecks_before_retry() {
    let f = two_stage_fixture();
    let p = f.repo.path();
    let before = snapshot(&f);
    let plan = agent(&f, |dir| {
        fs::write(dir.join("base"), "width=40;height=30;margin=1;\n")?;
        git(dir, &["add", "base"]);
        Ok(native_report("base", &["合并宽高"]))
    });
    assert!(plan.can_auto_apply());
    let root = p
        .join(".git/refs/gitflux/recovery")
        .join(f.repo.active_pull().unwrap());
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("p0"), "blocked").unwrap();
    let report = f
        .repo
        .apply_conflict_preview_with_recovery(plan, "draft", true, |_, _| panic!("write started"));
    assert!(report.result.is_err() && report.draft.is_empty());
    assert_eq!(snapshot(&f), before);
    fs::remove_file(root.join("p0")).unwrap();
    fs::write(p.join("base"), "manual edit").unwrap();
    let retry = f
        .repo
        .apply_conflict_preview(*report.retry_preview.unwrap());
    assert!(retry.result.is_err());
    assert_eq!(fs::read(p.join("base")).unwrap(), b"manual edit");
    assert_eq!(git(p, &["ls-files", "-s"]), before.1);
}

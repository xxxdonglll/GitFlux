use super::*;

fn conflicted(op: &str) -> Fixture {
    let f = fixture();
    let p = f.repo.path();
    git(p, &["config", "merge.conflictStyle", "merge"]);
    git(p, &["switch", "-c", "topic"]);
    change(p, "topic\n");
    if op != "revert" {
        git(p, &["switch", "main"]);
    } else {
        git(p, &["switch", "-c", "undo"]);
    }
    change(p, "main\n");
    let result = Command::new("git")
        .current_dir(p)
        .args([op, "topic"])
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(
        f.repo
            .status(&Cancel::default())
            .unwrap()
            .operation
            .as_deref(),
        Some(op)
    );
    f
}

fn manual(f: &Fixture, model: &dyn ModelProvider) -> repo_session::ConflictReport {
    let c = Cancel::default();
    f.repo.solve_conflicts(
        &f.repo.status(&c).unwrap(),
        None,
        model,
        &c,
        |_| {},
        &Default::default(),
    )
}

fn resolved(_: &str) -> String {
    serde_json::json!({"answers":[{"id":1,"text":"both","reason":"保留主线的校验并采用新的分页规则"}]}).to_string()
}

#[test]
fn manual_operations_wait_for_user_and_include_the_edited_explanation() {
    for op in ["merge", "rebase", "cherry-pick", "revert"] {
        let f = conflicted(op);
        let p = f.repo.path();
        let before = git(p, &["rev-parse", "HEAD"]);
        let report = manual(&f, &Fake(resolved));
        report.result.unwrap_or_else(|e| panic!("{op}: {e:#}"));
        assert!(report.draft.is_empty());
        assert_eq!(git(p, &["rev-parse", "HEAD"]), before);
        assert_eq!(git(p, &["show", ":base"]), "both");
        assert!(!f.repo.pull_pending());
        let status = f.repo.status(&Cancel::default()).unwrap();
        assert_eq!(status.operation.as_deref(), Some(op));
        assert_eq!(status.conflicts, 0);
        let message = f.repo.resolution_message(&status).unwrap();
        assert!(
            message
                .text()
                .contains("- base　合并双方改动，保留主线的校验并采用新的分页规则")
        );
        assert!(!message.text().contains("# Conflicts:"));
        let edited = message.text().replace("新的分页规则", "新的分页规则和排序");
        f.repo
            .continue_with_message(&status, &message, &edited)
            .unwrap_or_else(|e| panic!("{op}: {e:#}"));
        let log = git(p, &["log", "-1", "--format=%B"]);
        assert_eq!(log, edited, "{op}");
        assert_eq!(log.matches("冲突解决").count(), 1);
        assert!(
            f.repo
                .status(&Cancel::default())
                .unwrap()
                .operation
                .is_none()
        );
    }
}

#[test]
fn partial_results_only_describe_staged_files_and_retry_adds_one_entry() {
    let f = fixture();
    let p = f.repo.path();
    commit(p, "other");
    for branch in ["topic", "main"] {
        if branch == "topic" {
            git(p, &["switch", "-c", branch]);
        } else {
            git(p, &["switch", branch]);
        }
        fs::write(p.join("other"), format!("{branch} changes\n")).unwrap();
        change(p, &format!("{branch}\n"));
    }
    let result = Command::new("git")
        .current_dir(p)
        .args(["merge", "topic"])
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    assert!(!result.status.success());
    manual(
        &f,
        &Fake(|_: &str| {
            serde_json::json!({"answers":[
                {"id":1,"file":1,"text":"both","reason":"合入双方校验"},
                {"id":1,"file":2,"text":null,"reason":"待人工核对"}
            ]})
            .to_string()
        }),
    )
    .result
    .unwrap();
    let msg = fs::read_to_string(p.join(".git/MERGE_MSG")).unwrap();
    assert!(msg.contains("- base　") && !msg.contains("- other　") && !msg.contains("待人工核对"));
    let s = f.repo.status(&Cancel::default()).unwrap();
    assert_eq!(s.unmerged[0].path, "other");
    assert_eq!(s.conflicts, 1);
    manual(&f, &Fake(resolved)).result.unwrap();
    let s = f.repo.status(&Cancel::default()).unwrap();
    let msg = f.repo.resolution_message(&s).unwrap();
    for item in ["冲突解决", "- base　", "- other　"] {
        assert_eq!(msg.text().matches(item).count(), 1);
    }
}

#[test]
fn stash_stays_available_and_only_updates_the_current_draft() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("base"), "stashed\n").unwrap();
    git(p, &["stash", "push"]);
    change(p, "current\n");
    let head = git(p, &["rev-parse", "HEAD"]);
    let stash = git(p, &["rev-parse", "stash"]);
    let result = Command::new("git")
        .current_dir(p)
        .args(["stash", "apply"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    fs::write(p.join("other"), "unrelated\n").unwrap();
    git(p, &["add", "other"]);
    let report = manual(&f, &Fake(resolved));
    report.result.unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(p, &["rev-parse", "stash"]), stash);
    assert_eq!(git(p, &["show", ":other"]), "unrelated");
    assert_eq!(git(p, &["show", ":base"]), "both");
    assert_eq!(report.draft.len(), 1);
    let draft = repo_session::append_resolutions("已有手写草稿", &report.draft);
    assert!(draft.starts_with("已有手写草稿\n\n冲突解决\n- base"));
    assert!(draft.contains("保留主线的校验"));
    assert_eq!(
        repo_session::append_resolutions(&draft, &report.draft),
        draft
    );
}

#[test]
fn external_message_or_index_changes_prevent_stale_results() {
    let f = conflicted("merge");
    let p = f.repo.path();
    let path = p.join(".git/MERGE_MSG");
    let before = fs::read(p.join("base")).unwrap();
    let report = manual(
        &f,
        &Fake(|data: &str| {
            fs::write(&path, "外部编辑\n").unwrap();
            resolved(data)
        }),
    );
    assert!(report.result.is_err());
    assert!(report.draft.is_empty());
    assert_eq!(fs::read(p.join("base")).unwrap(), before);
    assert_eq!(fs::read_to_string(path).unwrap(), "外部编辑\n");
    manual(&f, &Fake(resolved)).result.unwrap();
    let status = f.repo.status(&Cancel::default()).unwrap();
    let message = f.repo.resolution_message(&status).unwrap();
    fs::write(p.join("other"), "do not commit\n").unwrap();
    git(p, &["add", "other"]);
    assert!(
        f.repo
            .continue_with_message(&status, &message, message.text())
            .is_err()
    );
    assert_eq!(git(p, &["show", ":other"]), "do not commit");
}

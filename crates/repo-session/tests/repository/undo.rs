use super::*;

fn head(g: &Repository) -> String {
    git(g.path(), &["rev-parse", "HEAD"]).trim().to_owned()
}

#[test]
fn consecutive_undo_through_root_keeps_partial_changes_and_recommits() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    assert!(g.plan_undo(&c).is_err());
    put(&g, "a", "a", "首次提交");
    put(&g, "b", "b", "第二次");
    put(&g, "c", "c", "第三次\n\n附加说明");
    fs::write(g.path().join("d"), "index").unwrap();
    g.execute(&StageAll).unwrap();
    fs::write(g.path().join("d"), "disk").unwrap();
    let tree = git(g.path(), &["write-tree"]);
    for (n, message) in ["第三次\n\n附加说明", "第二次", "首次提交"]
        .iter()
        .enumerate()
    {
        let plan = g.plan_undo(&c).unwrap();
        assert_eq!(plan.message, *message);
        assert_eq!(plan.head, head(&g));
        assert_eq!(plan.parents.is_empty(), n == 2);
        let action = Undo(plan.clone().into());
        g.execute(&action).unwrap();
        let status = g.status(&c).unwrap();
        assert_eq!(status.branch, "main");
        assert_eq!(status.head.as_ref(), plan.parents.first());
        assert_eq!(status.staged.len(), n + 2);
        assert_eq!(status.unstaged.len(), 1);
        assert_eq!(git(g.path(), &["write-tree"]), tree);
        assert_eq!(fs::read_to_string(g.path().join("d")).unwrap(), "disk");
        assert!(g.refs(&c).unwrap().backups.contains(&plan.head));
        assert!(g.execute(&action).is_err());
    }
    assert!(g.plan_undo(&c).is_err());
    assert_eq!(
        git(g.path(), &["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/main"
    );
    commit(&g, "重建首次提交");
    assert!(g.plan_undo(&c).unwrap().parents.is_empty());
    assert_eq!(git(g.path(), &["rev-parse", "HEAD^{tree}"]), tree);
}

#[test]
fn merge_undo_uses_first_parent_and_preserves_resolution() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    put(&g, "file", "base", "base");
    g.execute(&NewBranch("topic".into())).unwrap();
    put(&g, "file", "topic", "topic");
    let topic = head(&g);
    g.execute(&Switch("main".into())).unwrap();
    put(&g, "file", "main", "main");
    let main = head(&g);
    assert!(g.execute(&Merge("topic".into())).is_err());
    assert!(g.plan_undo(&c).is_err());
    fs::write(g.path().join("file"), "resolved").unwrap();
    git(g.path(), &["add", "file"]);
    assert!(g.plan_undo(&c).is_err());
    git(g.path(), &["commit", "-m", "完成合并"]);
    let plan = g.plan_undo(&c).unwrap();
    assert_eq!(plan.parents, [main.clone(), topic.clone()]);
    g.execute(&Undo(plan.into())).unwrap();
    assert_eq!(head(&g), main);
    assert_eq!(git(g.path(), &["rev-parse", "topic"]).trim(), topic);
    assert_eq!(git(g.path(), &["show", ":file"]), "resolved");
    assert_eq!(
        fs::read_to_string(g.path().join("file")).unwrap(),
        "resolved"
    );
    assert_eq!(g.plan_undo(&c).unwrap().message, "main");
}

#[test]
fn no_upstream_rechecks_branch_tip_and_all_known_remotes() {
    let (_tmp, g) = ahead_fixture();
    let c = Cancel::default();
    git(g.path(), &["branch", "--unset-upstream"]);
    assert!(g.plan_undo(&c).is_err());
    put(&g, "x", "content", "local");
    let plan = g.plan_undo(&c).unwrap();
    assert!(g.local_history(&c).is_err());
    let action = Undo(plan.clone().into());
    g.execute(&NewBranch("other".into())).unwrap();
    assert!(g.execute(&action).is_err());
    put(&g, "y", "other", "descendant");
    g.execute(&Switch("main".into())).unwrap();
    git(
        g.path(),
        &["update-ref", "refs/remotes/second/topic", "other"],
    );
    assert!(g.plan_undo(&c).is_err());
    assert!(g.execute(&action).is_err());
    assert_eq!(head(&g), plan.head);
    assert!(g.refs(&c).unwrap().backups.is_empty());
    git(g.path(), &["update-ref", "-d", "refs/remotes/second/topic"]);
    g.execute(&action).unwrap();
    assert!(g.plan_undo(&c).is_err());
}

#[test]
fn conflicting_backup_or_stale_target_leaves_branch_untouched() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    put(&g, "a", "a", "A");
    let stale = g.plan_undo(&c).unwrap();
    put(&g, "b", "b", "B");
    let plan = g.plan_undo(&c).unwrap();
    assert!(g.execute(&Undo(stale.into())).is_err());
    let backup = format!("refs/gitflux/undo/{}", plan.head);
    git(g.path(), &["update-ref", &backup, "HEAD^"]);
    let action = Undo(plan.clone().into());
    assert!(g.execute(&action).is_err());
    assert_eq!(head(&g), plan.head);
    assert_eq!(
        git(g.path(), &["rev-parse", &backup]).trim(),
        plan.parents[0]
    );
    git(g.path(), &["update-ref", &backup, "HEAD"]);
    g.execute(&action).unwrap();
    assert_eq!(head(&g), plan.parents[0]);
    git(g.path(), &["switch", "--detach"]);
    assert!(g.plan_undo(&c).is_err());
}

#[test]
fn shallow_boundary_cannot_be_mistaken_for_an_initial_commit() {
    let (_tmp, g) = sample();
    put(&g, "a", "a", "A");
    put(&g, "b", "b", "B");
    let tip = head(&g);
    fs::write(g.path().join(".git/shallow"), format!("{tip}\n")).unwrap();
    assert!(g.plan_undo(&Cancel::default()).is_err());
    assert_eq!(head(&g), tip);
}

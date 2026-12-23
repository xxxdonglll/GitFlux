use super::*;

fn head(g: &Repository) -> String {
    git(g.path(), &["rev-parse", "HEAD"]).trim().to_owned()
}

fn backup(g: &Repository, n: usize) -> String {
    put(g, "tracked", &n.to_string(), &format!("备份 {n}"));
    let id = head(g);
    git(
        g.path(),
        &["update-ref", &format!("refs/gitflux/undo/{id}"), &id],
    );
    id
}

fn delete_backups(g: &Repository, expected: Vec<String>) -> git_model::Action {
    DeleteBackups {
        repository: g.path().to_owned(),
        expected,
    }
}

#[test]
fn history_backups_delete_one_then_clear_only_the_confirmed_refs() {
    let (_tmp, g) = sample();
    let p = g.path();
    let c = Cancel::default();
    let ids: Vec<_> = (0..6).map(|n| backup(&g, n)).collect();
    for name in [
        "refs/gitflux/recovery/test/results/saved",
        "refs/gitflux/pull/test",
        "refs/remotes/origin/topic",
        "refs/tags/saved",
        "refs/heads/recovered",
    ] {
        git(p, &["update-ref", name, &ids[2]]);
    }
    git(p, &["pack-refs", "--all"]);
    fs::write(p.join("tracked"), "staged").unwrap();
    git(p, &["add", "tracked"]);
    fs::write(p.join("tracked"), "worktree").unwrap();
    fs::write(p.join("new"), "untracked").unwrap();
    let protected = || {
        git(
            p,
            &[
                "for-each-ref",
                "refs/heads",
                "refs/tags",
                "refs/remotes",
                "refs/gitflux/recovery",
                "refs/gitflux/pull",
            ],
        )
    };
    let before = protected();
    assert_eq!(g.refs(&c).unwrap().backups.len(), 6);
    g.execute(&delete_backups(&g, vec![ids[2].clone()]))
        .unwrap();
    let remaining = g.refs(&c).unwrap().backups;
    assert_eq!(remaining.len(), 5);
    assert!(!remaining.contains(&ids[2]));
    g.execute(&delete_backups(&g, remaining)).unwrap();
    assert!(g.refs(&c).unwrap().backups.is_empty());
    assert_eq!(protected(), before);
    assert_eq!(head(&g), ids[5]);
    assert_eq!(git(p, &["show", ":tracked"]), "staged");
    assert_eq!(fs::read_to_string(p.join("tracked")).unwrap(), "worktree");
    assert_eq!(fs::read_to_string(p.join("new")).unwrap(), "untracked");
}

#[test]
fn history_backups_reject_changed_targets_and_never_sweep_new_entries() {
    let (_tmp, g) = sample();
    let p = g.path();
    let first = backup(&g, 1);
    let second = backup(&g, 2);
    let confirmed = delete_backups(&g, vec![first.clone(), second.clone()]);
    let later = backup(&g, 3);
    let name = format!("refs/gitflux/undo/{second}");
    let exists = || {
        assert_eq!(
            git(p, &["rev-parse", &format!("refs/gitflux/undo/{first}")]).trim(),
            first
        )
    };
    git(p, &["update-ref", &name, &later]);
    assert!(g.execute(&confirmed).is_err());
    exists();
    git(p, &["update-ref", "-d", &name]);
    assert!(g.execute(&confirmed).is_err());
    exists();
    git(p, &["update-ref", "refs/heads/alias", &second]);
    git(p, &["symbolic-ref", &name, "refs/heads/alias"]);
    assert!(
        !g.refs(&Cancel::default())
            .unwrap()
            .backups
            .contains(&second)
    );
    assert!(g.execute(&confirmed).is_err());
    exists();
    assert_eq!(git(p, &["rev-parse", "alias"]).trim(), second);
    git(p, &["update-ref", "--no-deref", &name, &second]);
    g.execute(&confirmed).unwrap();
    assert_eq!(g.refs(&Cancel::default()).unwrap().backups, [later]);
}

#[test]
fn history_backups_reject_wrong_repository_invalid_ids_and_locked_batch() {
    let (_tmp, g) = sample();
    let (_other_tmp, other) = sample();
    let first = backup(&g, 1);
    let second = backup(&g, 2);
    let ids = vec![first.clone(), second.clone()];
    assert!(g.execute(&delete_backups(&other, ids.clone())).is_err());
    for invalid in [
        vec![],
        vec![first.clone(), first.clone()],
        vec![first.clone(), format!("{second}\ndelete refs/heads/main")],
    ] {
        assert!(g.execute(&delete_backups(&g, invalid)).is_err());
    }
    let lock = g
        .path()
        .join(format!(".git/refs/gitflux/undo/{second}.lock"));
    fs::write(lock, "").unwrap();
    assert!(g.execute(&delete_backups(&g, ids)).is_err());
    assert_eq!(g.refs(&Cancel::default()).unwrap().backups.len(), 2);
    assert_eq!(head(&g), second);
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

use super::{commit, git, sample};
use git_model::{
    Action, Change, Side,
    WorktreeAction::{self, DeleteUntracked, Discard},
};
use repo_session::{Cancel, Repository, WorktreePlan};
use std::{fs, sync::Arc, time::SystemTime};

fn prepare(repo: &Repository, action: WorktreeAction) -> WorktreePlan {
    let status = Arc::new(repo.status(&Cancel::default()).unwrap());
    let files = status
        .unstaged
        .iter()
        .filter(|f| action.accepts(f))
        .cloned()
        .collect();
    repo.prepare_worktree(action, files, status, SystemTime::now())
        .unwrap()
}

#[test]
fn discard_restores_exact_paths_from_index_including_binary_and_missing_files() {
    let (_tmp, repo) = sample();
    let root = repo.path();
    let a = root.join("甲 [x].json");
    let sibling = root.join("甲 x.json");
    let binary = root.join("data.bin");
    let removed = root.join("removed.txt");
    fs::write(&a, "A").unwrap();
    fs::write(&sibling, "base").unwrap();
    fs::write(&binary, [0, 255, 0]).unwrap();
    fs::write(&removed, "original").unwrap();
    repo.execute(&Action::StageAll).unwrap();
    commit(&repo, "base");
    fs::write(&a, "B").unwrap();
    fs::write(root.join("only-staged"), "staged").unwrap();
    repo.execute(&Action::StageAll).unwrap();
    fs::write(&a, "C").unwrap();
    fs::write(&sibling, "keep").unwrap();
    fs::write(&binary, [0, 1]).unwrap();
    fs::remove_file(&removed).unwrap();
    fs::write(root.join("new.txt"), "new").unwrap();
    let status = Arc::new(repo.status(&Cancel::default()).unwrap());
    let files = status
        .unstaged
        .iter()
        .filter(|f| Discard.accepts(f) && f.path != "甲 x.json")
        .cloned()
        .collect();
    let plan = repo
        .prepare_worktree(Discard, files, status.clone(), SystemTime::now())
        .unwrap();
    assert_eq!(plan.files().len(), 3);
    repo.execute_worktree(&plan).unwrap();
    assert_eq!(fs::read(&a).unwrap(), b"B");
    assert_eq!(git(root, &["show", ":甲 [x].json"]), "B");
    assert_eq!(fs::read(&binary).unwrap(), [0, 255, 0]);
    assert_eq!(fs::read(&removed).unwrap(), b"original");
    assert_eq!(fs::read(&sibling).unwrap(), b"keep");
    assert_eq!(fs::read(root.join("new.txt")).unwrap(), b"new");
    assert!(status.same_commit_target(&repo.status(&Cancel::default()).unwrap()));
}

#[test]
fn delete_confirms_only_the_selected_untracked_files_and_cancel_is_read_only() {
    let (_tmp, repo) = sample();
    let root = repo.path();
    fs::write(root.join(".gitignore"), "*.private\n").unwrap();
    fs::write(root.join("tracked"), "original").unwrap();
    repo.execute(&Action::StageAll).unwrap();
    fs::write(root.join("tracked"), "modified").unwrap();
    fs::write(root.join("keep.private"), "ignored").unwrap();
    fs::create_dir(root.join("dir")).unwrap();
    let paths = ["dir/中文 [x].xlsx", "dir/-second.txt"].map(|p| root.join(p));
    for path in &paths {
        fs::write(path, [0, 42]).unwrap();
    }
    drop(prepare(&repo, DeleteUntracked));
    drop(prepare(&repo, Discard));
    assert!(paths.iter().all(|p| p.is_file()));
    let plan = prepare(&repo, DeleteUntracked);
    assert_eq!(plan.files().len(), 2);
    fs::write(root.join("dir/later"), "later").unwrap();
    repo.execute_worktree(&plan).unwrap();
    assert!(paths.iter().all(|p| !p.exists()));
    assert_eq!(fs::read(root.join("dir/later")).unwrap(), b"later");
    assert_eq!(fs::read(root.join("tracked")).unwrap(), b"modified");
    assert_eq!(fs::read(root.join("keep.private")).unwrap(), b"ignored");
    repo.execute_worktree(&prepare(&repo, DeleteUntracked))
        .unwrap();
    assert!(!root.join("dir/later").exists());
    assert!(root.join("dir").is_dir());
}

#[test]
fn stale_deletion_rejects_the_whole_batch_before_touching_the_first_file() {
    let (_tmp, repo) = sample();
    let root = repo.path();
    let a = root.join("a");
    let b = root.join("b");
    fs::write(&a, "first").unwrap();
    fs::write(&b, "second").unwrap();
    let plan = prepare(&repo, DeleteUntracked);
    fs::write(&b, "edited").unwrap();
    assert!(repo.execute_worktree(&plan).is_err());
    assert!(a.exists());
    let plan = prepare(&repo, DeleteUntracked);
    fs::write(root.join(".gitignore"), "b\n").unwrap();
    assert!(repo.execute_worktree(&plan).is_err());
    assert!(a.exists());
    fs::remove_file(root.join(".gitignore")).unwrap();
    let plan = prepare(&repo, DeleteUntracked);
    git(root, &["add", "b"]);
    assert!(repo.execute_worktree(&plan).is_err());
    assert_eq!(fs::read(&b).unwrap(), b"edited");
    assert!(a.exists());
}

#[test]
fn discard_rechecks_index_and_worktree_even_if_status_codes_do_not_change() {
    let (_tmp, repo) = sample();
    let path = repo.path().join("a");
    fs::write(&path, "B").unwrap();
    repo.execute(&Action::StageAll).unwrap();
    fs::write(&path, "C").unwrap();
    let plan = prepare(&repo, Discard);
    fs::write(&path, "D").unwrap();
    assert!(repo.execute_worktree(&plan).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"D");
    repo.execute(&Action::StageAll).unwrap();
    fs::write(&path, "C").unwrap();
    assert!(repo.execute_worktree(&plan).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"C");
    repo.execute_worktree(&prepare(&repo, Discard)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"D");
}

#[test]
fn reject_directories_conflicts_and_unsafe_or_wrong_kind_paths() {
    let (_tmp, repo) = sample();
    fs::create_dir(repo.path().join("dir")).unwrap();
    for (path, code, action) in [
        ("dir", '?', DeleteUntracked),
        ("../outside", '?', DeleteUntracked),
        (".git/config", '?', DeleteUntracked),
        ("dir", 'U', Discard),
        ("dir", '?', Discard),
        ("dir", 'M', DeleteUntracked),
    ] {
        let file = Change::from_path(path.into(), code, Side::Worktree);
        let status = git_model::Status {
            unstaged: vec![file.clone()],
            ..Default::default()
        };
        assert!(
            repo.prepare_worktree(action, vec![file], status.into(), SystemTime::now())
                .is_err()
        );
    }
    assert!(repo.path().join("dir").is_dir());
    assert!(repo.path().join(".git/config").exists());
}

#[cfg(windows)]
#[test]
fn delete_reports_locked_file_and_stops_before_remaining_paths() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_tmp, repo) = sample();
    for path in ["a", "b", "c"] {
        fs::write(repo.path().join(path), "new").unwrap();
    }
    let plan = prepare(&repo, DeleteUntracked);
    let _locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(repo.path().join("b"))
        .unwrap();
    let err = repo.execute_worktree(&plan).unwrap_err();
    assert!(err.to_string().contains("删除 b 失败"), "{err:#}");
    assert!(!repo.path().join("a").exists());
    assert!(repo.path().join("b").is_file());
    assert!(repo.path().join("c").is_file());
}

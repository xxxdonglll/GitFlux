use git_model::{Change, Side};
use repo_session::{Cancel, Identity, Repository, Scope, Transfer};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap().trim_end().into()
}
fn init(p: &Path) -> Repository {
    let r = Repository::create(p, Path::new("git"), None).unwrap();
    for (k, v) in [
        ("user.name", "Test"),
        ("user.email", "test@example.invalid"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(p, &["config", "--local", k, v]);
    }
    r
}
fn commit(p: &Path, name: &str, text: &str) -> String {
    fs::write(p.join(name), text).unwrap();
    git(p, &["add", "--", name]);
    git(p, &["commit", "-m", text]);
    git(p, &["rev-parse", "HEAD"])
}
#[test]
fn isolated_identity() {
    // Keep even concurrent tests independent of the user's global configuration.
    let tmp = tempfile::tempdir().unwrap();
    if std::env::var_os("GITFLUX_CONFIG_CHILD").is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "isolated_identity", "--nocapture"])
            .env("GITFLUX_CONFIG_CHILD", "1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", tmp.path())
            .env("USERPROFILE", tmp.path())
            .env("GIT_CONFIG_GLOBAL", tmp.path().join(".gitconfig"))
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let global = std::env::var_os("GIT_CONFIG_GLOBAL").unwrap();
    assert_eq!(
        Path::new(&global).parent().unwrap(),
        Path::new(&std::env::var_os("HOME").unwrap())
    );
    let repo = init(&tmp.path().join("项目 A"));
    let local = repo.identity(Some(Scope::Local)).unwrap();
    let empty = Identity::default();
    let shared = Identity {
        name: "全局 QA".into(),
        email: "qa@example.invalid".into(),
    };
    repo.set_identity(Scope::Global, &empty, &shared).unwrap();
    let before = fs::read(&global).unwrap();
    assert_eq!(repo.identity(None).unwrap(), local);
    let repo_only = Identity {
        name: "成员 1".into(),
        email: String::new(),
    };
    repo.set_identity(Scope::Local, &local, &repo_only).unwrap();
    assert_eq!(
        repo.identity(None).unwrap(),
        Identity {
            name: repo_only.name.clone(),
            email: shared.email.clone()
        }
    );
    assert!(repo.set_identity(Scope::Local, &local, &empty).is_err());
    repo.set_identity(Scope::Local, &repo_only, &empty).unwrap();
    assert_eq!(repo.identity(None).unwrap(), shared);
    assert_eq!(fs::read(global).unwrap(), before);
}

#[test]
fn automated_fetch_requires_pinned_address_and_never_moves_head() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("项目");
    let repo = init(&p);
    let local = commit(&p, "f", "local");
    let server = tmp.path().join("远端 1");
    let _server = init(&server);
    let expected = commit(&server, "f", "server");
    let url = server.to_str().unwrap();
    git(&p, &["remote", "add", "origin", url]);
    assert!(
        repo.auto_fetch("origin", "different", &Transfer::background())
            .is_err()
    );
    assert!(git(&p, &["for-each-ref", "refs/remotes"]).is_empty());
    repo.auto_fetch("origin", url, &Transfer::background())
        .unwrap();
    assert_eq!(git(&p, &["rev-parse", "origin/main"]), expected);
    assert_eq!(git(&p, &["rev-parse", "HEAD"]), local);
    assert_eq!(fs::read_to_string(p.join("f")).unwrap(), "local");
}

#[test]
fn tool_inputs_are_exact_and_stale_merge_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("中文 工程");
    let repo = init(&p);
    let name = "a & b.txt";
    let base = commit(&p, name, "base");
    git(&p, &["branch", "other"]);
    let local = commit(&p, name, "local");
    fs::write(p.join(name), "index").unwrap();
    git(&p, &["add", "--", name]);
    fs::write(p.join(name), "working").unwrap();
    for (side, a, b) in [
        (Side::Worktree, "index", "working"),
        (Side::Index, "local", "index"),
        (Side::Commit, "base", "local"),
    ] {
        let input = repo
            .compare_inputs(
                &Change::from_path(name.into(), 'M', side),
                &local,
                Some(&base),
            )
            .unwrap();
        let path = input.files[0].clone();
        assert_eq!(fs::read_to_string(&path).unwrap(), a);
        assert_eq!(fs::read_to_string(&input.files[1]).unwrap(), b);
        drop(input);
        assert!(!path.exists());
    }
    git(&p, &["restore", "--staged", "--worktree", "--", name]);
    git(&p, &["switch", "other"]);
    commit(&p, name, "remote");
    git(&p, &["switch", "main"]);
    assert!(
        !Command::new("git")
            .current_dir(&p)
            .args(["merge", "other"])
            .output()
            .unwrap()
            .status
            .success()
    );
    let conflict = repo.status(&Cancel::default()).unwrap().unmerged.remove(0);
    let input = repo.merge_inputs(&conflict).unwrap();
    assert_eq!(
        input
            .files
            .iter()
            .map(|p| fs::read_to_string(p).unwrap())
            .collect::<Vec<_>>(),
        ["base", "local", "remote"]
    );
    fs::write(p.join(name), "merged").unwrap();
    assert_eq!(repo.status(&Cancel::default()).unwrap().conflicts, 1);
    git(&p, &["add", "--", name]);
    assert!(repo.merge_inputs(&conflict).is_err());
}

#[test]
fn large_preview_is_bounded_before_diff_and_external_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("preview");
    let repo = init(&p);
    commit(&p, "scene.asset", "small");
    fs::File::create(p.join("scene.asset"))
        .unwrap()
        .set_len(64 * 1024 * 1024)
        .unwrap();
    let change = Change::from_path("scene.asset".into(), 'M', Side::Worktree);
    let summary = repo.diff(&change, "", &Cancel::default()).unwrap();
    assert!(summary.len() < 240 && summary.contains("67108864") && summary.contains("asset"));
    assert!(repo.compare_inputs(&change, "", None).is_err());
}
#[test]
fn first_page_observes_external_changes_and_cancel() {
    use git_model::Query;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("history");
    let repo = init(&dir);
    let git_repo = git_cli::Git::open(&dir, Path::new("git")).unwrap();
    let token = Cancel::default();
    let q = Query {
        limit: 100,
        ..Default::default()
    };
    let compare = |query: &Query| {
        let actual = repo.history(query, &token).unwrap();
        assert_eq!(actual, git_read::history(&git_repo, query, &token).unwrap());
        actual
    };
    commit(&dir, "foo", "one");
    let first = compare(&q);
    assert_eq!(first, compare(&q));
    git(&dir, &["tag", "v1"]);
    assert_ne!(first, compare(&q));
    git(&dir, &["pack-refs", "--all"]);
    let packed = compare(&q);
    git(&dir, &["tag", "-d", "v1"]);
    assert_ne!(packed, compare(&q));
    git(&dir, &["switch", "-c", "feature/new"]);
    compare(&q);
    commit(&dir, "foo", "two");
    assert_eq!(compare(&q).commits.len(), 2);
    for query in [
        Query {
            first_parent: true,
            ..q.clone()
        },
        Query {
            revision: "HEAD".into(),
            ..q.clone()
        },
        Query {
            search: "one".into(),
            ..q.clone()
        },
        Query {
            skip: 1,
            ..q.clone()
        },
        Query {
            author: "nobody".into(),
            ..q.clone()
        },
    ] {
        compare(&query);
    }
    repo.clear_previews();
    compare(&q);
    token.cancel();
    assert!(repo.history(&q, &token).is_err());
}

#[test]
fn unstage_refresh_keeps_external_changes_and_untracked_files() {
    use git_model::Action;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("unstage");
    let repo = init(&dir);
    commit(&dir, "a", "base a");
    commit(&dir, "b", "base b");
    let token = Cancel::default();
    let direct = git_cli::Git::open(&dir, Path::new("git")).unwrap();
    fs::write(dir.join("a"), "first version").unwrap();
    fs::write(dir.join("b"), "another staged file").unwrap();
    repo.execute(&Action::StageAll).unwrap();
    let files = repo.status(&token).unwrap().staged;
    assert_eq!(files.len(), 2);
    fs::write(dir.join("a"), "latest version").unwrap();
    fs::write(dir.join("extra"), "external").unwrap();
    repo.execute(&Action::Unstage(vec![files[0].clone()]))
        .unwrap();
    let status = repo.status(&token).unwrap();
    assert_eq!(status, git_read::status(&direct, &token).unwrap());
    assert_eq!(status.staged, [files[1].clone()]);
    repo.execute(&Action::UnstageAll).unwrap();
    let status = repo.status(&token).unwrap();
    assert_eq!(status, git_read::status(&direct, &token).unwrap());
    assert_eq!(status.unstaged.len(), 3);
    assert!(status.staged.is_empty());
    assert_eq!(fs::read_to_string(dir.join("a")).unwrap(), "latest version");
}

#[test]
fn switched_tabs_observe_external_edits_without_mixing_worktrees() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("one").join("repo");
    let b = tmp.path().join("two").join("repo");
    for dir in [&a, &b] {
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        init(dir);
        commit(dir, "file", if dir == &a { "one" } else { "two" });
        // Only repositories with a pack are eligible for tab reuse.
        git(dir, &["repack", "-ad"]);
    }
    let q = git_model::Query {
        limit: 200,
        ..Default::default()
    };
    let token = Cancel::default();
    let mut tabs = repo_session::TabHistory::default();
    let mut visit = |dir: &Path| {
        let repo = Repository::open(dir, Path::new("git")).unwrap();
        repo.clear_previews();
        tabs.restore(&repo);
        let page = repo.history(&q, &token).unwrap();
        let direct = git_cli::Git::open(dir, Path::new("git")).unwrap();
        assert_eq!(page, git_read::history(&direct, &q, &token).unwrap());
        assert_eq!(
            repo.status(&token).unwrap(),
            git_read::status(&direct, &token).unwrap()
        );
        tabs.remember(&repo);
        page
    };
    let first = visit(&a);
    assert_ne!(first, visit(&b));
    fs::write(a.join("file"), "edited").unwrap();
    assert_eq!(first, visit(&a));
    git(&a, &["tag", "new-label"]);
    let tagged = visit(&a);
    assert_ne!(first, tagged);
    git(&a, &["config", "--local", "log.showSignature", "false"]);
    assert_eq!(tagged, visit(&a));
    git(&a, &["switch", "-c", "other"]);
    let id = commit(&a, "file", "updated");
    visit(&b);
    assert_eq!(visit(&a).commits[0].id, id);
}

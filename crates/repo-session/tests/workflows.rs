use git_model::{Action, SyncRequest, Workflow};
use repo_session::{Cancel, Repository, Transfer};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let r = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8(r.stdout).unwrap().trim_end().into()
}
fn config(p: &Path) {
    for (k, v) in [
        ("user.name", "GitFlux QA"),
        ("user.email", "test@example.invalid"),
        ("core.autocrlf", "false"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(p, &["config", "--local", k, v]);
    }
}
fn init(root: &Path, name: &str) -> Repository {
    let repo = Repository::create(&root.join(name), Path::new("git"), None).unwrap();
    config(repo.path());
    repo
}
fn record(r: &Repository, msg: &str) {
    r.execute(&Action::StageAll).unwrap();
    r.execute(&Action::Commit {
        message: msg.into(),
        amend: false,
        expected: r.status(&Cancel::default()).unwrap().into(),
    })
    .unwrap();
}
#[test]
fn gitlink_update_is_checked_and_dirty_child_is_never_overwritten() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let child = init(root, "child");
    let tracked = child.path().join("asset");
    fs::write(&tracked, "1").unwrap();
    record(&child, "first");
    let first = git(child.path(), &["rev-parse", "HEAD"]);
    fs::write(&tracked, "2").unwrap();
    record(&child, "second");
    let second = git(child.path(), &["rev-parse", "HEAD"]);
    let parent = init(root, "parent");
    let p = parent.path();
    git(
        p,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--",
            child.path().to_str().unwrap(),
            "模块 A",
        ],
    );
    record(&parent, "link");
    let sub = p.join("模块 A");
    git(&sub, &["checkout", "--detach", &first]);
    let plan = || {
        parent
            .workflow_plan(Workflow::Submodules, &Cancel::default())
            .unwrap()
    };
    let start = plan();
    assert_eq!(
        (start.count(), start.pending(), start.dirty()),
        (1, 1, false)
    );
    assert!(start.examples()[0].contains(&second[..12]));
    fs::write(sub.join("asset"), "mine").unwrap();
    assert!(plan().dirty());
    assert!(
        parent
            .update_workflow(&start, &Transfer::default())
            .is_err()
    );
    assert_eq!(fs::read_to_string(sub.join("asset")).unwrap(), "mine");
    fs::write(sub.join("asset"), "1").unwrap();
    let extra = sub.join("new.asset");
    fs::write(&extra, "untracked").unwrap();
    assert!(plan().dirty());
    fs::remove_file(extra).unwrap();
    parent
        .update_workflow(&plan(), &Transfer::default())
        .unwrap();
    assert_eq!(git(&sub, &["rev-parse", "HEAD"]), second);
    assert_eq!(plan().pending(), 0);
    assert!(git(p, &["status", "--porcelain"]).is_empty());
    git(p, &["submodule", "deinit", "--", "模块 A"]);
    assert_eq!(plan().pending(), 1);
    parent
        .update_workflow(&plan(), &Transfer::default())
        .unwrap();
    assert_eq!(git(&sub, &["rev-parse", "HEAD"]), second);
}

#[test]
fn actual_lfs_publish_pointer_checkout_and_missing_remote_object() {
    if !Command::new("git")
        .args(["lfs", "version"])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("Git LFS unavailable, skip optional real LFS round trip");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let src = init(root, "source");
    let p = src.path();
    let origin = root.join("objects.git");
    git(root, &["init", "--bare", "-b", "main", "objects.git"]);
    git(p, &["lfs", "install", "--local"]);
    fs::write(
        p.join(".gitattributes"),
        "*.asset filter=lfs diff=lfs merge=lfs -text\n",
    )
    .unwrap();
    let name = "中文 资源.asset";
    let data = vec![0x8e; 2_400_000];
    fs::write(p.join(name), &data).unwrap();
    record(&src, "asset");
    let pointer = git(p, &["show", &format!("HEAD:{name}")]);
    assert!(pointer.contains("oid sha256:") && pointer.contains("size 2400000"));
    src.execute(&Action::AddRemote {
        name: "origin".into(),
        url: origin.to_str().unwrap().into(),
    })
    .unwrap();
    let publish = src
        .sync_plan(SyncRequest::Publish {
            branch: "main".into(),
            remote: "origin".into(),
            destination: "main".into(),
        })
        .unwrap();
    src.synchronize(&publish, &Transfer::default()).unwrap();
    let clone = |name: &str| {
        let child = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "core.autocrlf=false",
                "clone",
                "--no-local",
                "objects.git",
                name,
            ])
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        let dir = root.join(name);
        config(&dir);
        git(&dir, &["lfs", "install", "--local"]);
        Repository::open(&dir, Path::new("git")).unwrap()
    };
    let copy = clone("copy");
    let plan = |r: &Repository| r.workflow_plan(Workflow::Lfs, &Cancel::default()).unwrap();
    assert_eq!(plan(&copy).pending(), 1);
    copy.update_workflow(&plan(&copy), &Transfer::default())
        .unwrap();
    assert_eq!(plan(&copy).pending(), 0);
    assert_eq!(fs::read(copy.path().join(name)).unwrap(), data);
    let state = copy.status(&Cancel::default()).unwrap();
    assert!(
        state.unstaged.is_empty() && state.staged.is_empty(),
        "GitFlux {state:?} native {}",
        git(copy.path(), &["status", "--porcelain=v2"])
    );
    let broken = clone("unavailable");
    let empty = root.join("empty.git");
    git(root, &["init", "--bare", "empty.git"]);
    git(
        broken.path(),
        &["remote", "set-url", "origin", empty.to_str().unwrap()],
    );
    let task = Transfer::default();
    task.cancel();
    assert!(broken.update_workflow(&plan(&broken), &task).is_err());
    assert!(
        broken
            .update_workflow(&plan(&broken), &Transfer::default())
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(broken.path().join(name))
            .unwrap()
            .trim_end(),
        pointer
    );
    assert_eq!(plan(&broken).pending(), 1);
    let next = vec![0x48; 2_500_001];
    fs::write(p.join(name), &next).unwrap();
    record(&src, "asset v2");
    let push = src
        .sync_plan(SyncRequest::Push {
            branch: "main".into(),
            upstream: "origin/main".into(),
            lease: false,
        })
        .unwrap();
    src.synchronize(&push, &Transfer::default()).unwrap();
    let pull = copy
        .sync_plan(SyncRequest::Pull {
            branch: "main".into(),
            upstream: "origin/main".into(),
        })
        .unwrap();
    copy.synchronize(&pull, &Transfer::default()).unwrap();
    assert!(fs::read(copy.path().join(name)).unwrap() == next);
    assert_eq!(plan(&copy).pending(), 0);
}

fn add_module(parent: &Path, source: &Path, path: &str) {
    git(
        parent,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--",
            source.to_str().unwrap(),
            path,
        ],
    );
}

#[test]
fn index_only_gitlinks_are_visible_and_never_initialized_without_a_mapping() {
    let tmp = tempfile::tempdir().unwrap();
    let parent = init(tmp.path(), "super");
    let p = parent.path();
    let c = &Cancel::default();
    git(p, &["commit", "--allow-empty", "-m", "empty"]);
    assert!(parent.submodules(c).unwrap().is_empty());
    let oid = git(p, &["rev-parse", "HEAD"]);
    let paths = ["a/config", "b/config"];
    for name in paths {
        git(
            p,
            &["update-index", "--add", "--cacheinfo", "160000", &oid, name],
        );
    }
    git(p, &["commit", "-m", "index only"]);
    fs::create_dir_all(p.join(paths[1])).unwrap();
    fs::write(p.join(paths[1]).join("mine"), "untouched").unwrap();
    let index = fs::read(p.join(".git/index")).unwrap();
    let items = parent.submodules(c).unwrap();
    assert_eq!(items.len(), 2);
    for (item, name) in items.iter().zip(paths) {
        assert_eq!(item.path, name);
        assert_eq!(item.target.as_ref(), Some(&oid));
        assert!(!item.configured && item.current.is_none());
        assert!(item.description().contains(".gitmodules"));
        let error = parent.submodule_plan(name, c).err().unwrap().to_string();
        assert!(error.contains(name) && error.contains(".gitmodules"));
    }
    assert!(parent.workflow_plan(Workflow::Submodules, c).is_err());
    assert!(!p.join(".gitmodules").exists());
    assert!(!p.join(paths[0]).exists());
    assert_eq!(fs::read(p.join(".git/index")).unwrap(), index);
    assert_eq!(
        fs::read_to_string(p.join(paths[1]).join("mine")).unwrap(),
        "untouched"
    );
}

#[test]
fn partial_config_does_not_block_a_valid_sibling_and_removal_invalidates_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let child = init(tmp.path(), "child");
    let parent = init(tmp.path(), "parent");
    let p = parent.path();
    let c = &Cancel::default();
    git(child.path(), &["commit", "--allow-empty", "-m", "one"]);
    let first = git(child.path(), &["rev-parse", "HEAD"]);
    git(child.path(), &["commit", "--allow-empty", "-m", "two"]);
    let second = git(child.path(), &["rev-parse", "HEAD"]);
    let valid = "lib/模块 A";
    git(
        p,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "--name",
            "different.name",
            "--",
            child.path().to_str().unwrap(),
            valid,
        ],
    );
    git(
        p,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &first,
            "unmapped",
        ],
    );
    git(p, &["commit", "-m", "partial"]);
    let sub = p.join(valid);
    git(&sub, &["checkout", "--detach", &first]);
    let items = parent.submodules(c).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0].configured && !items[1].configured);
    assert!(parent.workflow_plan(Workflow::Submodules, c).is_err());
    assert!(parent.submodule_plan("unmapped", c).is_err());
    let plan = parent.submodule_plan(valid, c).unwrap();
    assert!(!plan.dirty() && plan.pending() == 1);
    let config = p.join(".gitmodules");
    let snapshot = fs::read(&config).unwrap();
    fs::remove_file(&config).unwrap();
    assert_eq!(parent.submodule_root(valid, c).unwrap(), sub);
    assert!(parent.update_workflow(&plan, &Transfer::default()).is_err());
    assert_eq!(git(&sub, &["rev-parse", "HEAD"]), first);
    fs::write(
        &config,
        "[submodule \"missing-url\"]\npath = \"lib/模块 A\"\n",
    )
    .unwrap();
    assert!(!parent.submodules(c).unwrap()[0].configured);
    fs::write(&config, "[invalid\n").unwrap();
    assert!(parent.submodules(c).is_err());
    fs::write(&config, snapshot).unwrap();
    let fresh = parent.submodule_plan(valid, c).unwrap();
    parent
        .update_workflow(&fresh, &Transfer::default())
        .unwrap();
    assert_eq!(git(&sub, &["rev-parse", "HEAD"]), second);
    assert!(!p.join("unmapped").exists());
}

#[test]
fn submodule_selection_is_literal_scoped_and_rechecks_the_index() {
    let tmp = tempfile::tempdir().unwrap();
    let child = init(tmp.path(), "source");
    let parent = init(tmp.path(), "parent");
    let p = parent.path();
    let c = &Cancel::default();
    assert!(parent.submodules(c).unwrap().is_empty());
    fs::write(child.path().join("data"), "1").unwrap();
    record(&child, "one");
    let first = git(child.path(), &["rev-parse", "HEAD"]);
    fs::write(child.path().join("data"), "2").unwrap();
    record(&child, "two");
    let second = git(child.path(), &["rev-parse", "HEAD"]);
    let name = "lib/模块 (A) [x]";
    let other = "lib/模块 (A) x";
    for path in [name, other] {
        add_module(p, child.path(), path);
    }
    record(&parent, "links");
    for path in [name, other] {
        git(&p.join(path), &["checkout", "--detach", &first]);
    }
    let list = parent.submodules(c).unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|m| m.pending() && !m.dirty && !m.conflict));
    assert_eq!(parent.submodule_root(name, c).unwrap(), p.join(name));
    assert!(parent.submodule_root("..", c).is_err());
    let one = || parent.submodule_plan(name, c).unwrap();
    let plan = one();
    assert_eq!((plan.pending(), plan.count()), (1, 1));
    assert!(plan.examples()[0].starts_with(name));
    git(p, &["update-index", "--cacheinfo", "160000", &first, name]);
    assert!(parent.update_workflow(&plan, &Transfer::default()).is_err());
    assert_eq!(one().pending(), 0);
    git(p, &["update-index", "--cacheinfo", "160000", &second, name]);
    fs::write(p.join(other).join("mine"), "mine").unwrap();
    assert!(
        parent
            .workflow_plan(Workflow::Submodules, c)
            .unwrap()
            .dirty()
    );
    parent
        .update_workflow(&one(), &Transfer::default())
        .unwrap();
    assert_eq!(git(&p.join(name), &["rev-parse", "HEAD"]), second);
    assert_eq!(git(&p.join(other), &["rev-parse", "HEAD"]), first);
    assert_eq!(
        fs::read_to_string(p.join(other).join("mine")).unwrap(),
        "mine"
    );
    // Git's own deinit reinterprets brackets when checking for local changes.
    git(
        p,
        &["--literal-pathspecs", "submodule", "deinit", "--", name],
    );
    assert!(parent.submodule_root(name, c).is_err());
    assert_eq!(one().pending(), 1);
    parent
        .update_workflow(&one(), &Transfer::default())
        .unwrap();
    assert_eq!(one().pending(), 0);
}

#[test]
fn nested_submodule_uses_its_own_parent_and_handles_a_missing_source() {
    let tmp = tempfile::tempdir().unwrap();
    let leaf = init(tmp.path(), "leaf");
    fs::write(leaf.path().join("data"), "1").unwrap();
    record(&leaf, "one");
    let first = git(leaf.path(), &["rev-parse", "HEAD"]);
    fs::write(leaf.path().join("data"), "2").unwrap();
    record(&leaf, "two");
    let middle = init(tmp.path(), "middle");
    add_module(middle.path(), leaf.path(), "nested A");
    record(&middle, "inner");
    let parent = init(tmp.path(), "parent");
    let p = parent.path();
    let c = &Cancel::default();
    add_module(p, middle.path(), "outer");
    record(&parent, "outer");
    let nested = "outer/nested A";
    let plan = || parent.submodule_plan(nested, c).unwrap();
    let outer = p.join("outer");
    let list = parent.submodules(c).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].path, nested);
    assert!(list[1].current.is_none());
    git(
        &outer,
        &[
            "config",
            "submodule.nested A.url",
            tmp.path().join("missing").to_str().unwrap(),
        ],
    );
    assert!(
        parent
            .update_workflow(&plan(), &Transfer::default())
            .is_err()
    );
    assert!(plan().pending() > 0);
    git(&outer, &["config", "--unset", "submodule.nested A.url"]);
    git(
        &outer,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
        ],
    );
    git(&p.join(nested), &["checkout", "--detach", &first]);
    assert!(
        !parent
            .workflow_plan(Workflow::Submodules, c)
            .unwrap()
            .dirty()
    );
    parent
        .update_workflow(&plan(), &Transfer::default())
        .unwrap();
    assert_eq!(plan().pending(), 0);
    fs::write(p.join(nested).join("new"), "local").unwrap();
    assert!(plan().dirty());
    assert!(parent.submodule_plan("outer", c).unwrap().dirty());
}

#[test]
fn conflicted_gitlink_blocks_a_stale_confirmation_and_preserves_the_index() {
    use std::{io::Write, process::Stdio};
    let tmp = tempfile::tempdir().unwrap();
    let child = init(tmp.path(), "source");
    let mut ids = vec![];
    for data in ["base", "ours", "theirs"] {
        fs::write(child.path().join("data"), data).unwrap();
        record(&child, data);
        ids.push(git(child.path(), &["rev-parse", "HEAD"]));
    }
    let parent = init(tmp.path(), "parent");
    let p = parent.path();
    let c = &Cancel::default();
    add_module(p, child.path(), "child");
    record(&parent, "link");
    git(&p.join("child"), &["checkout", "--detach", &ids[1]]);
    let plan = parent.submodule_plan("child", c).unwrap();
    let mut update = Command::new("git")
        .current_dir(p)
        .args(["update-index", "--index-info"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut input = update.stdin.take().unwrap();
        writeln!(input, "0 {}\tchild", "0".repeat(ids[0].len())).unwrap();
        for (n, id) in ids.iter().enumerate() {
            writeln!(input, "160000 {id} {}\tchild", n + 1).unwrap();
        }
    }
    assert!(update.wait().unwrap().success());
    let before = git(p, &["ls-files", "-u"]);
    assert_eq!(before.lines().count(), 3);
    let list = parent.submodules(c).unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].conflict && list[0].target.is_none());
    let conflict = parent.submodule_plan("child", c).unwrap();
    assert!(conflict.dirty());
    for stale in [&plan, &conflict] {
        assert!(parent.update_workflow(stale, &Transfer::default()).is_err());
    }
    assert_eq!(git(p, &["ls-files", "-u"]), before);
    assert_eq!(git(&p.join("child"), &["rev-parse", "HEAD"]), ids[1]);
}

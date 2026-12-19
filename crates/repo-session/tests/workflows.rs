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

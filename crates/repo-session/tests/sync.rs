//! Default tests use local loopback, disposable repositories or an SSH stub.
//! The explicitly gated, ignored subscription smoke test only sends generated fixtures.
use git_model::{Integration, SyncRequest::*};
use repo_session::{Cancel, Repository, SyncOutcome, Transfer};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;
#[path = "sync/ai.rs"]
mod ai_pull;
fn git(root: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "git {args:?} {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap().trim_end().into()
}
fn configure(root: &Path) {
    for (k, v) in [
        ("user.name", "GitFlux QA"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgsign", "false"),
        ("tag.gpgsign", "false"),
        ("core.hooksPath", "no-hooks"),
        ("credential.helper", ""),
        ("credential.interactive", "false"),
        ("http.proxy", ""),
    ] {
        git(root, &["config", k, v]);
    }
}
fn commit(p: &Path, name: &str) {
    fs::write(p.join(name), name).unwrap();
    git(p, &["add", "--", name]);
    git(p, &["commit", "-m", name]);
}
struct Fixture {
    _tmp: TempDir,
    repo: Repository,
    peer: PathBuf,
    bare: PathBuf,
}
fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let bare = root.join("shared.git");
    let peer = root.join("peer");
    git(root, &["init", "--bare", "-b", "main", "shared.git"]);
    let repo = Repository::create(&root.join("本地 A"), Path::new("git"), None).unwrap();
    let p = repo.path();
    configure(p);
    commit(p, "base");
    git(p, &["remote", "add", "team", bare.to_str().unwrap()]);
    git(p, &["push", "-u", "team", "main:main"]);
    git(root, &["clone", "shared.git", "peer"]);
    configure(&peer);
    Fixture {
        _tmp: tmp,
        repo,
        peer,
        bare,
    }
}
fn pull() -> git_model::SyncRequest {
    Pull {
        branch: "main".into(),
        upstream: "team/main".into(),
    }
}
fn push(lease: bool) -> git_model::SyncRequest {
    Push {
        branch: "main".into(),
        upstream: "team/main".into(),
        lease,
    }
}
fn run(r: &Repository, op: git_model::SyncRequest) -> anyhow::Result<SyncOutcome> {
    r.synchronize(&r.sync_plan(op)?, &Transfer::default())
}
fn diverge(f: &Fixture) -> repo_session::Divergence {
    let p = f.repo.path();
    commit(p, "local");
    let before = git(p, &["rev-parse", "HEAD"]);
    commit(&f.peer, "remote");
    git(&f.peer, &["push", "origin", "main"]);
    let result = run(&f.repo, pull()).unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), before);
    let SyncOutcome::Diverged(d) = result else {
        panic!("expected divergence")
    };
    assert_eq!(d.fetched(), git(&f.peer, &["rev-parse", "HEAD"]));
    d
}
#[test]
fn divergent_pull_requires_a_choice_then_preserves_both_sides() {
    for mode in [Integration::Merge, Integration::Rebase] {
        let f = fixture();
        let d = diverge(&f);
        let p = f.repo.path();
        assert_eq!(d.counts(), (1, 1));
        let backup = format!("refs/gitflux/undo/{}", d.plan().source());
        let d = if mode == Integration::Rebase {
            assert!(f.repo.integrate(&d, mode).is_err());
            let d = f.repo.preview_pull_rebase(d, &Cancel::default()).unwrap();
            let plan = d.preview().unwrap();
            assert_eq!(
                plan.commits,
                [(d.plan().source().to_string(), "local".to_string())]
            );
            assert_eq!(plan.target_tip, d.fetched());
            assert_eq!(plan.target, "refs/remotes/team/main");
            assert_eq!(git(p, &["rev-parse", "HEAD"]), plan.head);
            d
        } else {
            d
        };
        assert!(git(p, &["for-each-ref", &backup]).is_empty());
        f.repo.integrate(&d, mode).unwrap();
        if mode == Integration::Rebase {
            assert_eq!(git(p, &["rev-parse", &backup]), d.plan().source());
        } else {
            assert!(git(p, &["for-each-ref", &backup]).is_empty());
        }
        assert!(p.join("local").exists() && p.join("remote").exists());
        let parents = git(p, &["show", "-s", "--format=%P"]);
        if mode == Integration::Merge {
            assert_eq!(parents.split_whitespace().count(), 2)
        } else {
            assert_eq!(parents, d.fetched())
        }
        assert!(f.repo.integrate(&d, mode).is_err());
    }
}
#[test]
fn leased_push_checks_local_snapshot_remote_tip_and_actual_destination() {
    let f = fixture();
    let p = f.repo.path();
    let d = diverge(&f);
    let oid = d.fetched();
    assert!(run(&f.repo, push(false)).is_err());
    let plan = f.repo.sync_plan(push(true)).unwrap();
    assert_eq!(plan.expected(), Some(oid));
    assert_eq!(plan.target(), "refs/heads/main");
    commit(&f.peer, "advanced");
    git(&f.peer, &["push", "origin", "main"]);
    let local = git(p, &["rev-parse", "HEAD"]);
    assert!(f.repo.synchronize(&plan, &Transfer::default()).is_err());
    assert_eq!(
        git(&f.bare, &["rev-parse", "HEAD"]),
        git(&f.peer, &["rev-parse", "HEAD"])
    );
    assert_eq!(git(p, &["rev-parse", "HEAD"]), local);
    assert!(f.repo.verify_push(&plan, &Transfer::default()).is_err());
    run(
        &f.repo,
        Fetch {
            remote: "team".into(),
            tags: false,
        },
    )
    .unwrap();
    assert!(f.repo.synchronize(&plan, &Transfer::default()).is_err());
    let fresh = f.repo.sync_plan(push(true)).unwrap();
    f.repo.synchronize(&fresh, &Transfer::default()).unwrap();
    f.repo.verify_push(&fresh, &Transfer::default()).unwrap();
    assert_eq!(git(&f.bare, &["rev-parse", "HEAD"]), local);
}
#[test]
fn selected_remote_and_explicit_tags_only() {
    let f = fixture();
    let p = f.repo.path();
    let root = f.peer.parent().unwrap();
    git(root, &["init", "--bare", "-b", "main", "other.git"]);
    let other = root.join("other.git");
    git(p, &["remote", "add", "other", other.to_str().unwrap()]);
    git(p, &["tag", "release-1"]);
    git(p, &["tag", "not-sent"]);
    run(
        &f.repo,
        PushTag {
            remote: "other".into(),
            tag: "release-1".into(),
        },
    )
    .unwrap();
    assert_eq!(git(&other, &["tag"]), "release-1");
    assert!(git(&f.bare, &["tag"]).is_empty());
    git(&f.peer, &["tag", "server-tag"]);
    git(&f.peer, &["push", "origin", "refs/tags/server-tag"]);
    run(
        &f.repo,
        Fetch {
            remote: "team".into(),
            tags: false,
        },
    )
    .unwrap();
    assert!(!git(p, &["tag"]).contains("server-tag"));
    run(
        &f.repo,
        Fetch {
            remote: "team".into(),
            tags: true,
        },
    )
    .unwrap();
    assert!(git(p, &["tag"]).contains("server-tag"));
    let old = f.repo.sync_plan(push(false)).unwrap();
    run(
        &f.repo,
        SetUrl {
            remote: "team".into(),
            url: other.to_str().unwrap().into(),
        },
    )
    .unwrap();
    assert!(f.repo.synchronize(&old, &Transfer::default()).is_err());
    run(
        &f.repo,
        Remove {
            remote: "other".into(),
        },
    )
    .unwrap();
    assert_eq!(git(p, &["remote"]), "team");
}
#[test]
fn refuses_multiple_push_urls_mirror_and_changed_source() {
    let f = fixture();
    let p = f.repo.path();
    let plan = f.repo.sync_plan(push(false)).unwrap();
    commit(p, "new");
    assert!(f.repo.synchronize(&plan, &Transfer::default()).is_err());
    git(p, &["config", "remote.team.mirror", "true"]);
    assert!(f.repo.sync_plan(push(false)).is_err());
    git(p, &["config", "remote.team.mirror", "false"]);
    for u in [&f.peer, &f.bare] {
        git(
            p,
            &[
                "remote",
                "set-url",
                "--add",
                "--push",
                "team",
                u.to_str().unwrap(),
            ],
        );
    }
    assert!(f.repo.sync_plan(push(false)).is_err());
}
#[test]
fn dirty_merge_stale_tracking_and_changed_branch_are_not_applied() {
    let f = fixture();
    let p = f.repo.path();
    let d = f
        .repo
        .preview_pull_rebase(diverge(&f), &Cancel::default())
        .unwrap();
    fs::write(p.join("base"), "dirty").unwrap();
    assert!(f.repo.integrate(&d, Integration::Merge).is_err());
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "dirty");
    fs::write(p.join("base"), "base").unwrap();
    git(p, &["update-ref", "refs/remotes/team/main", "HEAD"]);
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), d.plan().source());
}
#[test]
fn pull_rebase_rechecks_endpoint_and_head_before_backup() {
    let f = fixture();
    let p = f.repo.path();
    let d = f
        .repo
        .preview_pull_rebase(diverge(&f), &Cancel::default())
        .unwrap();
    let backup = format!("refs/gitflux/undo/{}", d.plan().source());
    git(p, &["remote", "set-url", "team", f.peer.to_str().unwrap()]);
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    git(p, &["remote", "set-url", "team", f.bare.to_str().unwrap()]);
    commit(p, "extra");
    let updated = git(p, &["rev-parse", "HEAD"]);
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    assert_eq!(git(p, &["rev-parse", "HEAD"]), updated);
    assert!(git(p, &["for-each-ref", &backup]).is_empty());
}
fn conflicted_pull() -> (Fixture, String, String) {
    let f = fixture();
    let p = f.repo.path();
    for (path, value) in [(p, "local"), (f.peer.as_path(), "upstream")] {
        fs::write(path.join("base"), value).unwrap();
        git(path, &["commit", "-am", value]);
    }
    git(&f.peer, &["push", "origin", "main"]);
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!("expected divergence")
    };
    let d = f.repo.preview_pull_rebase(d, &Cancel::default()).unwrap();
    assert!(f.repo.integrate(&d, Integration::Rebase).is_err());
    let old = d.plan().source();
    assert_eq!(
        git(p, &["rev-parse", &format!("refs/gitflux/undo/{old}")]),
        old
    );
    assert!(!git(p, &["ls-files", "-u"]).is_empty());
    (f, old.to_owned(), d.fetched().to_owned())
}
#[test]
fn pull_rebase_conflict_keeps_backup_and_can_continue_after_reopen() {
    use git_model::{Action, Resolution};
    let (f, old, upstream) = conflicted_pull();
    let p = f.repo.path();
    let reopened = Repository::open(p, Path::new("git")).unwrap();
    let mut status = reopened.status(&Cancel::default()).unwrap();
    fs::write(p.join("base"), "resolved").unwrap();
    reopened
        .execute(&Action::Resolve {
            conflict: status.unmerged.remove(0),
            choice: Resolution::Mark,
            operation: status.operation,
            head: status.head,
        })
        .unwrap();
    reopened
        .execute(&Action::Continue("rebase".into()))
        .unwrap();
    let applied = git(p, &["rev-parse", "HEAD"]);
    assert_eq!(git(p, &["show", "HEAD:base"]), "resolved");
    assert_eq!(git(p, &["rev-parse", "HEAD~1"]), upstream);
    assert!(
        reopened
            .refs(&Cancel::default())
            .unwrap()
            .backups
            .contains(&old)
    );
    reopened
        .execute(&Action::BranchAt {
            name: "recovered".into(),
            revision: old.clone(),
        })
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "recovered"]), old);
    assert_eq!(git(p, &["rev-parse", "HEAD"]), applied);
    assert_eq!(git(p, &["show", "recovered:base"]), "local");
    assert!(git(p, &["status", "--porcelain"]).is_empty());
}
#[test]
fn pull_rebase_conflict_keeps_backup_and_can_abort_after_reopen() {
    let (f, old, _) = conflicted_pull();
    let p = f.repo.path();
    let reopened = Repository::open(p, Path::new("git")).unwrap();
    reopened
        .execute(&git_model::Action::Abort("rebase".into()))
        .unwrap();
    assert_eq!(git(p, &["rev-parse", "HEAD"]), old);
    assert_eq!(fs::read_to_string(p.join("base")).unwrap(), "local");
}
#[test]
fn clone_cancelled_before_start_and_ssh_auth_failure_do_not_expose_secrets() {
    let f = fixture();
    let task = Transfer::default();
    task.cancel();
    let out = f.peer.parent().unwrap().join("new-clone");
    assert!(
        Repository::clone_remote(&out, Path::new("git"), f.bare.to_str().unwrap(), &task).is_err()
    );
    assert!(!out.exists());
    let p = f.repo.path();
    git(
        p,
        &[
            "config",
            "core.sshCommand",
            "sh -c 'echo \"Permission denied (publickey). secret-QA\" >&2; exit 1'",
        ],
    );
    git(p, &["config", "ssh.variant", "ssh"]);
    git(
        p,
        &["remote", "add", "secure", "ssh://git@127.0.0.1:1/test.git"],
    );
    let e = run(
        &f.repo,
        Fetch {
            remote: "secure".into(),
            tags: false,
        },
    )
    .err()
    .unwrap()
    .to_string();
    assert!(e.contains("SSH") && !e.contains("secret-QA"), "{e}");
    assert!(f.repo.status(&Cancel::default()).is_ok());
}
#[test]
fn cancelling_an_inflight_fetch_releases_the_socket_and_write_lock() {
    use std::{
        io::Read,
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };
    let f = fixture();
    let srv = TcpListener::bind("127.0.0.1:0").unwrap();
    srv.set_nonblocking(true).unwrap();
    git(
        f.repo.path(),
        &[
            "remote",
            "add",
            "slow",
            &format!("http://{}/repo.git", srv.local_addr().unwrap()),
        ],
    );
    let plan = f
        .repo
        .sync_plan(Fetch {
            remote: "slow".into(),
            tags: false,
        })
        .unwrap();
    let t = Transfer::default();
    let task = t.clone();
    let repo = f.repo.clone();
    let worker = thread::spawn(move || repo.synchronize(&plan, &task));
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut stream = loop {
        if let Ok((stream, _)) = srv.accept() {
            break stream;
        }
        if Instant::now() > deadline || worker.is_finished() {
            t.cancel();
            panic!("missing local connection")
        }
        thread::sleep(Duration::from_millis(10));
    };
    // Winsock may inherit nonblocking mode from the polling listener. Wait for
    // the actual request with the existing timeout before testing cancellation.
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut buf = [0; 4096];
    assert!(stream.read(&mut buf).unwrap() > 0);
    let cancel = Instant::now();
    t.cancel();
    let e = worker.join().unwrap().err().unwrap().to_string();
    assert!(
        e.contains("取消") && cancel.elapsed() < Duration::from_secs(3),
        "{e}"
    );
    eprintln!(
        "fetch abort {:.2} ms",
        cancel.elapsed().as_secs_f64() * 1000.
    );
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) =>
            {
                break;
            }
            Err(e) => panic!("socket still open {e}"),
        }
    }
    run(
        &f.repo,
        Fetch {
            remote: "team".into(),
            tags: false,
        },
    )
    .unwrap();
    assert!(f.repo.status(&Cancel::default()).is_ok());
}

/// Requires PowerShell 7 and Git for Windows with its OpenSSL backend.
#[cfg(windows)]
#[test]
fn https_failure_uses_only_a_loopback_certificate_and_no_real_credentials() {
    use std::{
        io::{BufRead, BufReader},
        process::Stdio,
    };
    let f = fixture();
    let dir = f.peer.parent().unwrap();
    let p = f.repo.path();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/https-401.ps1");
    let mut server = Command::new("pwsh")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&script)
        .current_dir(dir)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut port = String::new();
    BufReader::new(server.stdout.take().unwrap())
        .read_line(&mut port)
        .unwrap();
    let port = port.trim().parse::<u16>().unwrap();
    git(
        p,
        &[
            "config",
            "http.sslCAInfo",
            dir.join("ca.pem").to_str().unwrap(),
        ],
    );
    git(p, &["config", "http.sslBackend", "openssl"]);
    git(p, &["config", "http.sslVerify", "true"]);
    git(
        p,
        &[
            "remote",
            "add",
            "auth",
            &format!("https://127.0.0.1:{port}/test.git"),
        ],
    );
    let error = run(
        &f.repo,
        Fetch {
            remote: "auth".into(),
            tags: false,
        },
    )
    .err()
    .unwrap()
    .to_string();
    let ok = server.wait().unwrap();
    assert!(
        ok.success() && error.contains("凭据") && !error.contains("127.0.0.1"),
        "{error}"
    );
}

/// The server has moved the branch but has not returned the final result.
/// The client must reconcile with a read, never a second push.
#[test]
fn interrupted_push_after_server_update_is_verified_without_retry() {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    let f = fixture();
    let hook = f.bare.join("hooks/post-receive");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    git(&f.bare, &["config", "core.hooksPath", "hooks"]);
    fs::write(
        &hook,
        "#!/bin/sh\necho received >> received-once\nsleep 12\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    commit(f.repo.path(), "pending");
    let plan = f.repo.sync_plan(push(false)).unwrap();
    let t = Transfer::default();
    let task = t.clone();
    let repo = f.repo.clone();
    let confirmed = plan.clone();
    let active = thread::spawn(move || repo.synchronize(&confirmed, &task));
    let receipt = f.bare.join("received-once");
    let stop = Instant::now() + Duration::from_secs(12);
    while !receipt.is_file() && Instant::now() < stop && !active.is_finished() {
        thread::sleep(Duration::from_millis(15));
    }
    t.cancel();
    let result = active.join().unwrap();
    assert!(result.err().is_some_and(|e| e.to_string().contains("取消")));
    assert!(receipt.exists());
    f.repo.verify_push(&plan, &Transfer::default()).unwrap();
    assert_eq!(fs::read_to_string(receipt).unwrap().lines().count(), 1);
    assert_eq!(git(&f.bare, &["rev-parse", "HEAD"]), plan.source());
}

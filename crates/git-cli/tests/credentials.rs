use git_cli::{Git, validate_url};
use std::{fs, path::Path};

fn repository() -> (tempfile::TempDir, Git) {
    let dir = tempfile::tempdir().unwrap();
    let git = Git::create(&dir.path().join("test repo"), Path::new("git"), None).unwrap();
    git.text(&["config", "--local", "credential.helper", ""])
        .unwrap();
    (dir, git)
}

#[test]
fn preview_hides_inline_secrets_and_rejects_ambiguous_destinations() {
    let (_tmp, git) = repository();
    for url in [
        "https://alice@git.example.invalid/org/project.git",
        "https://a%40b:example-secret@git.example.invalid/org/project.git",
        "https://example-secret@git.example.invalid/org/project.git",
    ] {
        assert!(validate_url(url).is_err());
        git.text(&["config", "remote.origin.url", url]).unwrap();
        let target = git.credential_target("origin").unwrap();
        assert_eq!(target.url(), "https://git.example.invalid/org/project.git");
        assert!(target.removes_login());
        assert_eq!(target.username(), "");
    }
    for url in [
        "ssh://git@host.example.invalid/org/repo.git",
        "git@host.example.invalid:org/repo.git",
        "https://host.example.invalid/a?token=example-secret",
        "https://host.example.invalid/a%0apassword=example-secret",
        "https://host.example.invalid/../project.git",
        "https://host.example.invalid/",
        "https://host.example.invalid/example-secret@other.invalid/r",
    ] {
        git.text(&["config", "remote.origin.url", url]).unwrap();
        let error = git.credential_target("origin").err().unwrap();
        assert!(!format!("{error:#}").contains("example-secret"));
    }
    let url = "https://git.example.invalid/repo.git";
    git.text(&["config", "remote.origin.url", url]).unwrap();
    git.text(&["config", "--add", "remote.origin.url", url])
        .unwrap();
    assert!(git.credential_target("origin").is_err());
    git.text(&["config", "--replace-all", "remote.origin.url", url])
        .unwrap();
    git.text(&[
        "config",
        "url.https://elsewhere.invalid/.insteadOf",
        "https://git.example.invalid/",
    ])
    .unwrap();
    assert!(git.credential_target("origin").is_err());
}

#[test]
fn invalid_fields_and_stale_targets_leave_configuration_alone() {
    let (_tmp, git) = repository();
    git.text(&["remote", "add", "origin", "https://example.invalid/a.git"])
        .unwrap();
    let t = git.credential_target("origin").unwrap();
    let file = git.common_dir().join("config");
    let old = fs::read(&file).unwrap();
    for (user, pass) in [
        ("", "test"),
        ("name", ""),
        ("a\nb", "test"),
        ("a", "test\rhost=other"),
    ] {
        assert!(git.save_credentials(&t, user, pass).is_err());
    }
    assert_eq!(fs::read(&file).unwrap(), old);
    git.text(&[
        "remote",
        "set-url",
        "origin",
        "https://example.invalid/b.git",
    ])
    .unwrap();
    let changed = fs::read(&file).unwrap();
    let lock = file.with_extension("lock");
    fs::write(&lock, "held").unwrap();
    assert!(git.save_credentials(&t, "example", "synthetic").is_err());
    assert_eq!(fs::read_to_string(&lock).unwrap(), "held");
    fs::remove_file(&lock).unwrap();
    assert!(git.save_credentials(&t, "example", "synthetic").is_err());
    assert_eq!(fs::read(&file).unwrap(), changed);
    assert!(!lock.exists());
}

#[cfg(windows)]
#[test]
fn windows_credentials_are_reusable_and_scoped_by_repository_path() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let (_tmp, git) = repository();
    let host = format!("gitflux-test-{}.invalid:8443", std::process::id());
    let user = "gitflux-test";
    let helper = |args: &[&str], input: &str| {
        let mut child = Command::new("git")
            .current_dir(git.dir())
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "Never")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let test = std::panic::catch_unwind(|| {
        for (name, pass) in [("one", "synthetic-one"), ("two", "synthetic-two")] {
            let url = format!("https://old:example-secret@{host}/team/{name}.git");
            git.text(&["remote", "add", name, &url]).unwrap();
            let target = git.credential_target(name).unwrap();
            git.save_credentials(&target, user, pass).unwrap();
            let saved = git.credential_target(name).unwrap();
            assert_eq!(saved.url(), format!("https://{host}/team/{name}.git"));
            assert_eq!(saved.username(), user);
            assert!(!saved.removes_login());
            assert!(
                git.sync_plan(git_model::SyncRequest::Fetch {
                    remote: name.into(),
                    tags: false
                })
                .is_ok()
            );
        }
        // Two addresses on one remote, with separate accounts, including
        // an explicit pushurl that must not overwrite the fetch URL.
        let fetch = format!("https://oldreader@{host}/read.git");
        let push = format!("https://oldwriter@{host}/write.git");
        git.text(&["remote", "add", "pair", &fetch]).unwrap();
        git.text(&["remote", "set-url", "--push", "pair", &push])
            .unwrap();
        fs::write(git.dir().join("sample.txt"), "sample tag").unwrap();
        let oid = git.text(&["hash-object", "-w", "sample.txt"]).unwrap();
        git.text(&["update-ref", "refs/tags/sample", oid.trim()])
            .unwrap();
        for (op, path, account) in [
            (
                git_model::SyncRequest::PushTag {
                    remote: "pair".into(),
                    tag: "sample".into(),
                },
                "write.git",
                "writer",
            ),
            (
                git_model::SyncRequest::Fetch {
                    remote: "pair".into(),
                    tags: true,
                },
                "read.git",
                "reader",
            ),
        ] {
            let login = git
                .sync_plan(op.clone())
                .err()
                .unwrap()
                .downcast::<git_cli::SyncLogin>()
                .unwrap();
            let url = format!("https://{host}/{path}");
            assert_eq!(login.credentials().url(), url);
            let next = git
                .save_sync_credentials(login, account, &format!("synthetic-{account}"))
                .unwrap();
            assert!(
                matches!(&next, git_cli::ResumeSync::Confirm(p) if p.op()==&op && p.endpoint()==url)
            );
            if account == "writer" {
                assert_eq!(
                    git.text(&["remote", "get-url", "pair"]).unwrap().trim_end(),
                    fetch
                );
            }
        }
        for (path, account) in [("read.git", "reader"), ("write.git", "writer")] {
            let result = helper(
                &["credential", "fill"],
                &format!("url=https://{host}/{path}\n\n"),
            );
            assert!(result.status.success());
            let output = String::from_utf8(result.stdout).unwrap();
            assert!(output.lines().any(|s| s == format!("username={account}")));
            assert!(
                output
                    .lines()
                    .any(|s| s == format!("password=synthetic-{account}"))
            );
        }
        // An existing local plaintext helper after the first URL stanza
        // must never receive a password when Git approves a login.
        git.text(&[
            "config",
            "--add",
            "credential.helper",
            "store --file=.git/unexpected-secret",
        ])
        .unwrap();
        let t = git.credential_target("one").unwrap();
        git.save_credentials(&t, user, " synthetic-replaced ")
            .unwrap();
        let approved = helper(
            &["credential", "approve"],
            &format!(
                "url=https://{host}/team/one.git\nusername={user}\npassword= synthetic-replaced \n\n"
            ),
        );
        assert!(approved.status.success());
        assert!(!git.common_dir().join("unexpected-secret").exists());
        for (name, pass) in [("one", " synthetic-replaced "), ("two", "synthetic-two")] {
            let result = helper(
                &["credential", "fill"],
                &format!("url=https://{host}/team/{name}.git\n\n"),
            );
            assert!(result.status.success());
            let output = String::from_utf8(result.stdout).unwrap();
            assert!(output.lines().any(|s| s == format!("username={user}")));
            assert!(output.lines().any(|s| s == format!("password={pass}")));
        }
        let config = fs::read_to_string(git.common_dir().join("config")).unwrap();
        assert!(!config.contains("synthetic") && !config.contains("example-secret"));
        assert_eq!(config.matches("helper = wincred").count(), 4);
    });
    for (name, user) in [
        ("team/one", user),
        ("team/two", user),
        ("read", "reader"),
        ("write", "writer"),
    ] {
        let input = format!("protocol=https\nhost={host}\npath={name}.git\nusername={user}\n\n");
        assert!(
            helper(&["credential-wincred", "erase"], &input)
                .status
                .success()
        );
    }
    if let Err(e) = test {
        std::panic::resume_unwind(e);
    }
}

use super::*;
use std::time::Instant;

fn publish(f: &Fixture, path: &str, data: &str) {
    fs::write(f.peer.join(path), data).unwrap();
    git(&f.peer, &["add", "--", path]);
    git(&f.peer, &["commit", "-m", "incoming"]);
    git(&f.peer, &["push", "origin", "main"]);
}

#[test]
#[ignore = "Large disposable local benchmark. No external repository or credentials."]
fn large_generated_pull() {
    let f = fixture();
    let p = f.repo.path();
    let count = 34740;
    let name = |i| format!("src/modules/m{}/assets/data/generated/test{i}.cs", i / 120);
    fs::write(
        f.peer.join(".gitattributes"),
        "*.cs text eol=crlf\n*.bytes -text\n",
    )
    .unwrap();
    for i in 0..count {
        let file = f.peer.join(name(i));
        if i % 120 == 0 {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
        }
        fs::write(
            file,
            format!(
                "// item {}\n{}\n",
                i % 1000,
                "const int x = 23;\n".repeat(52)
            ),
        )
        .unwrap();
    }
    fs::write(f.peer.join("asset.bytes"), vec![0; 32 << 20]).unwrap();
    git(&f.peer, &["add", "."]);
    git(&f.peer, &["commit", "-m", "generated sources"]);
    git(&f.peer, &["push", "origin", "main"]);
    run(&f.repo, pull()).unwrap();
    publish(&f, "base", "one\n");
    let start = Instant::now();
    run(&f.repo, pull()).unwrap();
    eprintln!("clean={:?}", start.elapsed());
    assert!(f.repo.recovery_groups().unwrap().is_empty());

    for i in 0..47 {
        fs::write(p.join(name(i)), format!("mine {i}\r\n")).unwrap();
    }
    fs::remove_file(p.join(name(48))).unwrap();
    let mut buf = vec![0u8; 1 << 20];
    for i in 0..241 {
        buf[0] = i;
        fs::write(p.join(format!("new-{i}.bytes")), &buf).unwrap();
    }
    publish(&f, "base", "two\n");
    let start = Instant::now();
    run(&f.repo, pull()).unwrap();
    eprintln!("dirty={:?}", start.elapsed());
    assert_eq!(fs::read(p.join(name(1))).unwrap(), b"mine 1\r\n");
    assert!(!p.join(name(48)).exists());
    assert_eq!(fs::read(p.join("new-240.bytes")).unwrap(), buf);
    publish(&f, &name(1), "their version\n");
    let start = Instant::now();
    assert!(run(&f.repo, pull()).is_err());
    eprintln!("conflict={:?}", start.elapsed());
    assert!(!git(p, &["ls-files", "-u"]).is_empty());
    let g = f.repo.recovery_groups().unwrap().remove(0);
    let saved: u64 = fs::read_dir(p.join(".git/gitflux-recovery").join(g.id))
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    eprintln!("saved={saved} bytes");
    assert!(saved < 270 << 20);
}

#[test]
fn cancel_snapshot_keeps_work_staging_and_previous_stash_and_retries() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("base"), "stashed").unwrap();
    git(p, &["stash", "push"]);
    fs::write(p.join("base"), "index\r\n").unwrap();
    git(p, &["add", "base"]);
    fs::write(p.join("base"), "local\r\n").unwrap();
    let data = vec![123u8; 18 << 20];
    fs::create_dir_all(p.join("a/b")).unwrap();
    fs::write(p.join("a/b/resource.bytes"), &data).unwrap();
    for i in 0..160 {
        fs::write(p.join(format!("a/b/sample-{i}")), format!("{i}")).unwrap();
    }
    publish(&f, "other", "new");
    let stamp = || {
        (
            git(p, &["rev-parse", "HEAD"]),
            git(p, &["ls-files", "-s"]),
            git(p, &["rev-parse", "refs/stash"]),
            git(p, &["status", "--porcelain", "-uall"]),
        )
    };
    let before = stamp();
    let task = Transfer::default();
    let plan = f.repo.sync_plan(pull()).unwrap();
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| f.repo.synchronize(&plan, &task));
        let mut saw_files = false;
        while !handle.is_finished() {
            let progress = task.progress();
            if let Some((done, total)) = progress.files
                && progress.bytes_read > 0
            {
                assert_eq!(total, 162);
                assert!(done <= total && progress.cancellable);
                saw_files = true;
                task.cancel();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(handle.join().unwrap().is_err());
        assert!(saw_files && task.progress().cancelled);
    });
    assert_eq!(stamp(), before);
    assert!(!f.repo.pull_pending());
    assert!(
        git(
            p,
            &["for-each-ref", "refs/gitflux/recovery", "refs/gitflux/pull"]
        )
        .is_empty()
    );
    assert_eq!(
        fs::read_dir(p.join(".git/gitflux-recovery"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(fs::read(p.join("a/b/resource.bytes")).unwrap(), data);
    assert_eq!(
        git(p, &["rev-parse", "team/main"]),
        git(&f.peer, &["rev-parse", "HEAD"])
    );
    let retry = Transfer::default();
    f.repo
        .synchronize(&f.repo.sync_plan(pull()).unwrap(), &retry)
        .unwrap();
    retry.cancel();
    assert!(!retry.progress().cancelled && !retry.progress().cancellable);
    assert_eq!(
        git(p, &["rev-parse", "HEAD"]),
        git(&f.peer, &["rev-parse", "HEAD"])
    );
    assert_eq!(git(p, &["show", ":base"]), "index");
    assert_eq!(fs::read(p.join("base")).unwrap(), b"local\r\n");
    assert_eq!(git(p, &["rev-parse", "refs/stash"]), before.2);
    assert_eq!(fs::read(p.join("a/b/resource.bytes")).unwrap(), data);
}

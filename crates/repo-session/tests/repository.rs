use git_model::{Action::*, Query};
use repo_session::{Cancel, Repository};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

#[path = "repository/undo.rs"]
mod undo;
#[path = "repository/worktree.rs"]
mod worktree;

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?} {:?}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}
fn sample() -> (TempDir, Repository) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("仓库 A");
    let g = Repository::create(&root, Path::new("git"), None).unwrap();
    for (key, v) in [
        ("user.name", "GitFlux Test"),
        ("user.email", "test@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
        ("core.hooksPath", "no-hooks"),
    ] {
        git(g.path(), &["config", key, v]);
    }
    (tmp, g)
}
#[test]
fn details_keep_author_and_committer_distinct_without_an_extra_query() {
    let (_temp, g) = sample();
    let p = g.path();
    fs::write(p.join("说明.txt"), "test").unwrap();
    git(p, &["add", "--", "说明.txt"]);
    git(
        p,
        &[
            "commit",
            "--author=作者 <author@example.invalid>",
            "-m",
            "提交主题",
            "-m",
            "第二段",
        ],
    );
    let id = git(p, &["rev-parse", "HEAD"]);
    let d = g.details(id.trim(), &Cancel::default()).unwrap();
    assert_eq!(d.committer, "GitFlux Test");
    assert_eq!(d.message, "提交主题\n\n第二段");
    assert_eq!(d.files[0].path, "说明.txt");
}
fn commit(g: &Repository, message: &str) {
    g.execute(&Commit {
        message: message.into(),
        amend: false,
        expected: g.status(&Cancel::default()).unwrap().into(),
    })
    .unwrap();
}
#[test]
fn stage_001_partial_undo_stale_and_commit() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let path = g.path().join("空 格[1].rs");
    let lines = (1..20).map(|i| format!("line {i}\n")).collect::<String>();
    fs::write(&path, &lines).unwrap();
    let f = g.status(&c).unwrap().unstaged.remove(0);
    assert!(g.diff(&f, "", &c).unwrap().contains("+line 1"));
    g.execute(&Stage(vec![f])).unwrap();
    g.execute(&UnstageAll).unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "初始版本");
    let edits = lines
        .replacen("line 1\n", "变化 A\n", 1)
        .replace("line 19", "变化 B");
    fs::write(&path, &edits).unwrap();
    let f = g.status(&c).unwrap().unstaged.remove(0);
    let op = Patch {
        file: f.clone(),
        original: g.diff(&f, "", &c).unwrap().into(),
        hunks: vec![0],
    };
    g.execute(&op).unwrap();
    assert!(g.execute(&op).is_err());
    let s = g.status(&c).unwrap();
    assert_eq!((s.staged.len(), s.unstaged.len()), (1, 1));
    let idx = &s.staged[0];
    let shown = g.diff(idx, "", &c).unwrap();
    assert!(shown.contains("变化 A") && !shown.contains("变化 B"));
    g.execute(&Patch {
        file: idx.clone(),
        original: shown.into(),
        hunks: vec![0],
    })
    .unwrap();
    assert!(g.status(&c).unwrap().staged.is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), edits);
    g.execute(&op).unwrap();
    commit(&g, "只提交 A");
    assert_eq!(
        git(g.path(), &["show", "HEAD:空 格[1].rs"]),
        lines.replacen("line 1\n", "变化 A\n", 1)
    );
    assert!(g.diff(&f, "", &c).unwrap().contains("变化 B"));
}

#[test]
fn history_pages_and_root_diff() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    assert!(g.history(&Query::default(), &c).unwrap().commits.is_empty());
    for n in 0..3 {
        fs::write(g.path().join("main.txt"), format!("内容 {n}\n")).unwrap();
        g.execute(&StageAll).unwrap();
        commit(&g, &format!("提交 {n}"));
    }
    let mut q = Query {
        limit: 2,
        ..Default::default()
    };
    let pg = g.history(&q, &c).unwrap();
    assert!(pg.more);
    assert_eq!(pg.commits[1].subject, "提交 1");
    q.skip = 2;
    let pg = g.history(&q, &c).unwrap();
    assert!(!pg.more);
    let root = &pg.commits[0].id;
    let d = g.details(root, &c).unwrap();
    assert_eq!(d.files[0].path, "main.txt");
    assert!(g.diff(&d.files[0], root, &c).unwrap().contains("+内容 0"));
    for (search, expected) in [
        ("提交 2".to_string(), 1),
        ("author:GitFlux".to_string(), 3),
        (format!("id:{}", &root[..8]), 1),
    ] {
        let q = Query {
            limit: 10,
            search,
            ..Default::default()
        };
        assert_eq!(g.history(&q, &c).unwrap().commits.len(), expected);
    }
    let q = Query {
        path: Some("main.txt".into()),
        limit: 10,
        ..Default::default()
    };
    assert_eq!(g.history(&q, &c).unwrap().commits.len(), 3);
    c.cancel();
    assert!(g.status(&c).is_err());
}

#[test]
fn rebase_001_recovers_worktree() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let file = g.path().join("f");
    for value in ["base", "other", "mine"] {
        if value == "other" {
            g.execute(&NewBranch("other".into())).unwrap();
        }
        if value == "mine" {
            g.execute(&Switch("main".into())).unwrap();
        }
        fs::write(&file, value).unwrap();
        g.execute(&StageAll).unwrap();
        commit(&g, value);
    }
    let pre = git(g.path(), &["rev-parse", "HEAD"]);
    assert!(
        g.execute(&Rebase(
            g.plan_rebase("other", &Cancel::default()).unwrap().into()
        ))
        .is_err()
    );
    assert_eq!(g.status(&c).unwrap().operation.as_deref(), Some("rebase"));
    let g = Repository::open(g.path(), Path::new("git")).unwrap();
    g.execute(&Abort("rebase".into())).unwrap();
    assert_eq!(git(g.path(), &["rev-parse", "HEAD"]), pre);
    assert_eq!(fs::read_to_string(file).unwrap(), "mine");
    assert!(g.status(&c).unwrap().unstaged.is_empty());
}
#[test]
fn sync_001_tracking_remote() {
    let (tmp, g) = sample();
    fs::write(g.path().join("readme"), "a").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "one");
    for name in ["origin", "backup"] {
        git(tmp.path(), &["init", "--bare", "-b", "main", name]);
        g.execute(&AddRemote {
            name: name.into(),
            url: tmp.path().join(name).to_str().unwrap().into(),
        })
        .unwrap();
        g.execute(&Publish {
            branch: "main".into(),
            remote: name.into(),
            destination: "main".into(),
        })
        .unwrap();
    }
    let old = git(&tmp.path().join("origin"), &["rev-parse", "HEAD"]);
    fs::write(g.path().join("readme"), "b").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "two");
    assert!(
        g.execute(&Push {
            branch: "main".into(),
            upstream: "origin/main".into()
        })
        .is_err()
    );
    g.execute(&Push {
        branch: "main".into(),
        upstream: "backup/main".into(),
    })
    .unwrap();
    assert_eq!(git(&tmp.path().join("origin"), &["rev-parse", "HEAD"]), old);
    assert_eq!(
        git(&tmp.path().join("backup"), &["rev-parse", "HEAD"]),
        git(g.path(), &["rev-parse", "HEAD"])
    );
    let copy = Repository::create(
        &tmp.path().join("clone"),
        Path::new("git"),
        Some(tmp.path().join("backup").to_str().unwrap()),
    )
    .unwrap();
    fs::write(g.path().join("extra"), "new").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "three");
    g.execute(&Push {
        branch: "main".into(),
        upstream: "backup/main".into(),
    })
    .unwrap();
    copy.execute(&Pull {
        branch: "main".into(),
        upstream: "origin/main".into(),
    })
    .unwrap();
    assert_eq!(
        fs::read_to_string(copy.path().join("extra")).unwrap(),
        "new"
    );
}

#[test]
fn line_staging_preserves_context_and_worktree() {
    use git_model::Line::*;
    let (_temp, g) = sample();
    let c = Cancel::default();
    let p = g.path().join("f");
    let before = "start\nfirst\nsecond\nend\n";
    let after = "start\none\ntwo\nend\n";
    fs::write(&p, before).unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    fs::write(&p, after).unwrap();
    let line_op = |index: bool, start, end| {
        let mut status = g.status(&c).unwrap();
        let file = if index {
            status.staged.remove(0)
        } else {
            status.unstaged.remove(0)
        };
        let original = g.diff(&file, "", &c).unwrap().into();
        Lines {
            file,
            original,
            start,
            end,
        }
    };
    let stale = line_op(false, New(2), New(2));
    g.execute(&stale).unwrap();
    assert_eq!(
        git(g.path(), &["show", ":f"]),
        "start\nfirst\nsecond\none\nend\n"
    );
    assert!(g.execute(&stale).is_err());
    g.execute(&line_op(true, New(4), New(4))).unwrap();
    assert_eq!(git(g.path(), &["show", ":f"]), before);
    g.execute(&line_op(false, New(2), Old(3))).unwrap();
    assert_eq!(git(g.path(), &["show", ":f"]), "start\nfirst\none\nend\n");
    g.execute(&line_op(true, Old(3), New(3))).unwrap();
    assert_eq!(git(g.path(), &["show", ":f"]), before);
    assert_eq!(fs::read_to_string(&p).unwrap(), after);
}

#[test]
fn multiline_selection_worktree_and_index() {
    use git_model::Line::*;
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let p = g.path().join("demo");
    let original = (0..24).map(|n| format!("{n}\n")).collect::<String>();
    fs::write(&p, &original).unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    let text = format!("a\nb\n{original}c\nd\n");
    fs::write(&p, &text).unwrap();
    let perform = |f| {
        let original = g.diff(&f, "", &c).unwrap().into();
        g.execute(&Lines {
            file: f,
            original,
            start: New(2),
            end: New(27),
        })
        .unwrap();
    };
    perform(g.status(&c).unwrap().unstaged.remove(0));
    assert_eq!(
        git(g.path(), &["show", ":demo"]),
        format!("b\n{original}c\n")
    );
    g.execute(&StageAll).unwrap();
    perform(g.status(&c).unwrap().staged.remove(0));
    assert_eq!(
        git(g.path(), &["show", ":demo"]),
        format!("a\n{original}d\n")
    );
    assert_eq!(fs::read_to_string(&p).unwrap(), text);
}

#[test]
fn named_stash_restores_untracked_and_keeps_entry() {
    let (_temp, g) = sample();
    let c = Cancel::default();
    let tracked = g.path().join("main.txt");
    let extra = g.path().join("extra.txt");
    fs::write(&tracked, "base").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    fs::write(&tracked, "changed").unwrap();
    fs::write(&extra, "untracked").unwrap();
    g.execute(&Stash("保存进度".into())).unwrap();
    assert!(!extra.exists());
    assert_eq!(fs::read_to_string(&tracked).unwrap(), "base");
    assert!(g.refs(&c).unwrap().stashes[0].label.contains("保存进度"));
    g.execute(&ApplyStash(g.refs(&c).unwrap().stashes.remove(0)))
        .unwrap();
    assert_eq!(fs::read_to_string(&tracked).unwrap(), "changed");
    assert_eq!(fs::read_to_string(&extra).unwrap(), "untracked");
    assert_eq!(g.refs(&c).unwrap().stashes.len(), 1);
}

#[test]
fn tag_branch_merge_and_guarded_delete() {
    let (_temp, g) = sample();
    let file = g.path().join("main.txt");
    fs::write(&file, "base").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    g.execute(&Tag("v0.1".into())).unwrap();
    g.execute(&NewBranch("feature/topic".into())).unwrap();
    fs::write(&file, "feature").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "feature");
    g.execute(&Switch("main".into())).unwrap();
    assert!(g.execute(&DeleteBranch("feature/topic".into())).is_err());
    g.execute(&Merge("feature/topic".into())).unwrap();
    g.execute(&DeleteBranch("feature/topic".into())).unwrap();
    let refs = g.refs(&Cancel::default()).unwrap();
    assert_eq!(refs.branches, ["main"]);
    assert_eq!(refs.tags, ["v0.1"]);
    assert_eq!(fs::read_to_string(file).unwrap(), "feature");
}

#[test]
fn watch_nested_directory_and_reconcile_real_changes() {
    let (_tmp, g) = sample();
    let nested = g.path().join("目录");
    fs::create_dir(&nested).unwrap();
    let from_nested = Repository::open(&nested, Path::new("git")).unwrap();
    assert_eq!(g.path(), from_nested.path());
    let watch = from_nested.watch().unwrap();
    let time = std::time::Instant::now();
    while watch.events.try_recv().is_err() {
        assert!(time.elapsed().as_secs() < 5, "missing watcher event");
        fs::write(nested.join("a b.md"), "observed").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    let c = Cancel::default();
    let status = from_nested.status(&c).unwrap();
    assert_eq!(status.unstaged[0].path, "目录/a b.md");
}

#[test]
fn rejects_unsafe_target_args_and_nonempty_clone_directory() {
    let (tmp, g) = sample();
    assert!(g.execute(&NewBranch("--help".into())).is_err());
    for url in [
        "--upload-pack=other",
        "https://user:secret@localhost/repo",
        "ext::invalid",
    ] {
        assert!(
            g.execute(&AddRemote {
                name: "ambiguous".into(),
                url: url.into()
            })
            .is_err()
        );
    }
    let folder = tmp.path().join("existing");
    fs::create_dir(&folder).unwrap();
    let p = folder.join("important");
    fs::write(&p, "unchanged").unwrap();
    assert!(Repository::create(&folder, Path::new("git"), None).is_err());
    assert_eq!(fs::read_to_string(p).unwrap(), "unchanged");
    assert!(git(g.path(), &["remote"]).is_empty());
}

#[test]
fn discard_hunk_preserves_index_and_rejects_stale_data() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let p = g.path().join("甲 [x].txt");
    let base = (1..=30).map(|i| format!("第 {i} 行\n")).collect::<String>();
    fs::write(&p, &base).unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    let indexed = base.replace("第 14 行", "已经暂存");
    fs::write(&p, &indexed).unwrap();
    g.execute(&StageAll).unwrap();
    let work = indexed
        .replace("第 2 行", "第一处")
        .replace("第 29 行", "第二处");
    fs::write(&p, &work).unwrap();
    let file = g.status(&c).unwrap().unstaged.remove(0);
    let original = g.diff(&file, "", &c).unwrap().into();
    let first = Discard {
        file: file.clone(),
        original,
        hunk: Some(0),
    };
    g.execute(&first).unwrap();
    assert_eq!(
        fs::read_to_string(&p).unwrap(),
        indexed.replace("第 29 行", "第二处")
    );
    assert!(g.execute(&first).is_err());
    let original = g.diff(&file, "", &c).unwrap().into();
    g.execute(&Discard {
        file,
        original,
        hunk: None,
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&p).unwrap(), indexed);
    assert_eq!(git(g.path(), &["show", ":甲 [x].txt"]), indexed);
}

#[test]
fn blame_and_create_refs_from_prior_commit() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let p = g.path().join("空 格[a].rs");
    fs::write(&p, "初始\n旧\n\t缩进\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "初版");
    let oid = git(g.path(), &["rev-parse", "HEAD"]).trim().to_string();
    fs::write(&p, "初始\n新\n\t缩进\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "修改中间行");
    let b = g.blame("HEAD", "空 格[a].rs", &c).unwrap();
    assert_eq!(b.len(), 3);
    assert_eq!(&*b[0].oid, oid);
    assert_eq!(&*b[1].summary, "修改中间行");
    assert_eq!(b[0].oid, b[2].oid);
    assert_eq!(b[2].text, "\t缩进");
    assert_eq!(g.blame(&oid, "空 格[a].rs", &c).unwrap()[1].text, "旧");
    let head = git(g.path(), &["rev-parse", "HEAD"]).trim().to_string();
    let compare = g.compare(&oid, &head, &c).unwrap();
    assert_eq!(compare.files.len(), 1);
    let forward = g.compare_file(&compare.files[0], &oid, &head, &c).unwrap();
    assert!(forward.contains("-旧") && forward.contains("+新"));
    let reverse = g.compare_file(&compare.files[0], &head, &oid, &c).unwrap();
    assert!(reverse.contains("+旧") && reverse.contains("-新"));
    assert!(g.compare(&oid, &oid, &c).unwrap().files.is_empty());
    g.execute(&BranchAt {
        name: "older".into(),
        revision: oid.clone(),
    })
    .unwrap();
    g.execute(&TagAt {
        name: "first".into(),
        revision: oid.clone(),
    })
    .unwrap();
    g.execute(&RenameBranch {
        from: "older".into(),
        to: "snapshot".into(),
    })
    .unwrap();
    assert_eq!(git(g.path(), &["rev-parse", "snapshot"]).trim(), oid);
    assert_eq!(git(g.path(), &["rev-parse", "first"]).trim(), oid);
    assert_eq!(g.status(&c).unwrap().branch, "main");
}

#[test]
fn hist_001_fetch_keeps_commit_beyond_two_thousand_and_tracks_remote() {
    use std::{io::Write, process::Stdio};
    let (tmp, g) = sample();
    let c = Cancel::default();
    let mut cmd = Command::new("git")
        .current_dir(g.path())
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut pipe = std::io::BufWriter::new(cmd.stdin.take().unwrap());
        for n in 1..=2300 {
            writeln!(
                pipe,
                "commit refs/heads/main\ncommitter Test <a@example.invalid> {} +0000\ndata 1\nx\n",
                1710000000 + n
            )
            .unwrap();
        }
        writeln!(pipe, "done").unwrap();
    }
    assert!(cmd.wait().unwrap().success());
    let copy = Repository::create(
        &tmp.path().join("copy"),
        Path::new("git"),
        Some(g.path().to_str().unwrap()),
    )
    .unwrap();
    let old = copy
        .history(
            &Query {
                skip: 2299,
                limit: 1,
                ..Default::default()
            },
            &c,
        )
        .unwrap()
        .commits
        .remove(0)
        .id;
    g.execute(&NewBranch("topic".into())).unwrap();
    fs::write(g.path().join("a"), "a\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "仅在远程");
    copy.execute(&Fetch).unwrap();
    let q = Query {
        limit: 2000,
        ..Default::default()
    };
    let fresh = copy.history_window(&q, 2300, Some(&old), &c).unwrap();
    assert_eq!(fresh.commits.len(), 2301);
    assert_eq!(fresh.commits[2300].id, old);
    let mut prefixes = std::collections::HashSet::new();
    let duplicate = fresh
        .commits
        .iter()
        .find(|entry| !prefixes.insert(&entry.id[..4]))
        .unwrap();
    let ambiguous = copy
        .resolve_commit(&duplicate.id[..4], &c)
        .unwrap_err()
        .to_string();
    assert!(ambiguous.contains("多个对象"), "{ambiguous}");
    assert_eq!(copy.resolve_commit(&old, &c).unwrap(), old);
    assert_eq!(fresh.commits[0].subject, "仅在远程");
    let local = copy
        .history(
            &Query {
                local_only: true,
                limit: 1,
                ..Default::default()
            },
            &c,
        )
        .unwrap();
    assert_ne!(local.commits[0].subject, "仅在远程");
    copy.execute(&Track {
        remote_ref: "origin/topic".into(),
        local: "review".into(),
    })
    .unwrap();
    let status = copy.status(&c).unwrap();
    assert_eq!(status.branch, "review");
    assert_eq!(status.upstream, "origin/topic");
}

#[test]
fn first_parent_filters_side_history() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    fs::write(g.path().join("file"), "base").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    g.execute(&NewBranch("topic".into())).unwrap();
    fs::write(g.path().join("diff"), "new").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "side");
    g.execute(&Switch("main".into())).unwrap();
    git(g.path(), &["merge", "--no-ff", "-m", "merge", "topic"]);
    let q = Query {
        revision: "HEAD".into(),
        first_parent: true,
        limit: 10,
        ..Default::default()
    };
    let history = g.history(&q, &c).unwrap();
    assert_eq!(history.commits.len(), 2);
    assert_eq!(history.commits[0].parents.len(), 1);
    assert_eq!(history.commits[1].subject, "base");
}

#[test]
fn ignore_literal_rule_preserves_crlf_index_and_siblings() {
    let (_tmp, g) = sample();
    let name = "资源 [1].txt";
    fs::write(g.path().join(".gitignore"), "# 旧规则\r\n*.bak").unwrap();
    fs::write(g.path().join(name), "test").unwrap();
    fs::write(g.path().join("资源 1.txt"), "control").unwrap();
    g.execute(&IgnoreFile(name.into())).unwrap();
    let c = Cancel::default();
    let status = g.status(&c).unwrap();
    assert!(status.staged.is_empty());
    assert!(!status.unstaged.iter().any(|f| f.path == name));
    assert!(status.unstaged.iter().any(|f| f.path == "资源 1.txt"));
    assert_eq!(fs::read_to_string(g.path().join(name)).unwrap(), "test");
    assert_eq!(
        fs::read_to_string(g.path().join(".gitignore")).unwrap(),
        "# 旧规则\r\n*.bak\r\n/资源\\ \\[1\\].txt\r\n"
    );
    assert!(g.execute(&IgnoreFile(name.into())).is_err());
    g.execute(&StageAll).unwrap();
    for path in [
        "资源 1.txt",
        "../outside",
        ".gitignore",
        ".git/config",
        "bad\n*",
    ] {
        assert!(g.execute(&IgnoreFile(path.into())).is_err());
    }
}

#[test]
fn immutable_previews_are_shared_but_worktree_diffs_stay_live() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let p = g.path().join("file");
    fs::write(&p, "before\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    let oid = git(g.path(), &["rev-parse", "HEAD"]).trim().to_owned();
    let details = g.details(&oid, &c).unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &details,
        &g.clone().details(&oid, &c).unwrap()
    ));
    let original = g.diff(&details.files[0], &oid, &c).unwrap();
    fs::write(&p, "edited\n").unwrap();
    let change = g.status(&c).unwrap().unstaged.remove(0);
    assert!(g.diff(&change, &oid, &c).unwrap().contains("+edited"));
    fs::write(&p, "updated\n").unwrap();
    assert!(g.diff(&change, &oid, &c).unwrap().contains("+updated"));
    let cancelled = Cancel::default();
    cancelled.cancel();
    assert!(g.diff(&details.files[0], &oid, &cancelled).is_err());
    assert_eq!(g.diff(&details.files[0], &oid, &c).unwrap(), original);
    g.clear_previews();
    assert!(!std::sync::Arc::ptr_eq(
        &details,
        &g.details(&oid, &c).unwrap()
    ));
}

#[test]
fn linked_worktrees_have_independent_local_state() {
    let (tmp, g) = sample();
    let c = Cancel::default();
    fs::write(g.path().join("file"), "base\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    let other_path = tmp.path().join("并行目录").join("仓库 A");
    git(
        g.path(),
        &[
            "worktree",
            "add",
            "-b",
            "second",
            other_path.to_str().unwrap(),
        ],
    );
    let other = Repository::open(&other_path, Path::new("git")).unwrap();
    fs::write(other.path().join("file"), "other\n").unwrap();
    other.execute(&StageAll).unwrap();
    assert_eq!(other.status(&c).unwrap().staged.len(), 1);
    assert_eq!(other.status(&c).unwrap().branch, "second");
    assert_eq!(g.status(&c).unwrap().changed_paths, 0);
    assert_ne!(g.path(), other.path());
}

#[test]
fn stash_preview_untracked_and_guarded_pop_drop() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let path = g.path().join("main.txt");
    fs::write(&path, "base\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    fs::write(&path, "index\n").unwrap();
    g.execute(&StageAll).unwrap();
    fs::write(&path, "worktree\n").unwrap();
    let new = g.path().join("新 [1].txt");
    fs::write(&new, "未跟踪\n").unwrap();
    g.execute(&Stash("同名".into())).unwrap();
    let first = g.refs(&c).unwrap().stashes.remove(0);
    let files = g.stash_details(&first, &c).unwrap();
    assert_eq!(files.files.len(), 2);
    for f in &files.files {
        let diff = g.diff(f, first.revision_for(f), &c).unwrap();
        match f.path.as_str() {
            "main.txt" => assert!(diff.contains("+worktree")),
            "新 [1].txt" => assert!(diff.contains("+未跟踪")),
            name => panic!("{name}"),
        }
    }
    assert_eq!(g.status(&c).unwrap().changed_paths, 0);
    fs::write(&path, "second\n").unwrap();
    g.execute(&Stash("同名".into())).unwrap();
    for op in [
        ApplyStash(first.clone()),
        PopStash(first.clone()),
        DropStash(first.clone()),
    ] {
        assert!(g.execute(&op).is_err());
    }
    let entries = g.refs(&c).unwrap().stashes;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].oid, first.oid);
    assert_eq!(fs::read_to_string(&path).unwrap(), "base\n");
    g.execute(&PopStash(entries[1].clone())).unwrap();
    assert_eq!(fs::read_to_string(&new).unwrap(), "未跟踪\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), "worktree\n");
    assert_eq!(g.refs(&c).unwrap().stashes, entries[..1]);
    g.execute(&DropStash(entries[0].clone())).unwrap();
    assert!(g.refs(&c).unwrap().stashes.is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "worktree\n");
    assert!(g.status(&c).unwrap().staged.is_empty());
}

#[test]
fn stash_pop_conflict_keeps_original_and_reports_unmerged_path() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let path = g.path().join("冲突 文件.txt");
    fs::write(&path, "base\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    fs::write(&path, "stashed\n").unwrap();
    g.execute(&Stash("冲突".into())).unwrap();
    let entry = g.refs(&c).unwrap().stashes.remove(0);
    fs::write(&path, "other\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "different");
    let error = g.execute(&PopStash(entry.clone())).unwrap_err();
    assert!(error.to_string().contains("保留"));
    let status = g.status(&c).unwrap();
    assert_eq!(status.conflicts, 1);
    assert_eq!(status.unstaged[0].path, "冲突 文件.txt");
    assert_eq!(g.refs(&c).unwrap().stashes, [entry]);
    assert!(fs::read_to_string(path).unwrap().contains("stashed"));
}

#[test]
fn checked_commit_rejects_changed_blobs_branch_and_head_but_keeps_unstaged_edits() {
    let (_tmp, g) = sample();
    let path = g.path().join("中文 A.txt");
    let c = Cancel::default();
    let prepare = |amend| Commit {
        message: "中文标题\n\n第二段\n".into(),
        amend,
        expected: g.status(&c).unwrap().into(),
    };
    fs::write(&path, "first").unwrap();
    g.execute(&StageAll).unwrap();
    let first = prepare(false);
    fs::write(&path, "second").unwrap();
    g.execute(&StageAll).unwrap();
    assert!(
        g.execute(&first)
            .unwrap_err()
            .to_string()
            .contains("已经变化")
    );
    assert!(g.status(&c).unwrap().head.is_none());
    let second = prepare(false);
    fs::write(&path, "third").unwrap();
    g.execute(&second).unwrap();
    assert_eq!(git(g.path(), &["show", "HEAD:中文 A.txt"]), "second");
    assert_eq!(fs::read_to_string(&path).unwrap(), "third");
    let oid = g.status(&c).unwrap().head.unwrap();
    assert_eq!(g.commit_message(&oid, &c).unwrap(), "中文标题\n\n第二段");
    let old = prepare(true);
    g.execute(&NewBranch("topic".into())).unwrap();
    assert!(g.execute(&old).is_err());
    let stale = prepare(true);
    git(g.path(), &["commit", "-am", "external"]);
    assert!(g.execute(&stale).is_err());
    g.execute(&prepare(true)).unwrap();
    assert_eq!(
        git(g.path(), &["log", "-1", "--format=%B"]).trim(),
        "中文标题\n\n第二段"
    );
    assert_eq!(git(g.path(), &["rev-list", "--count", "HEAD"]).trim(), "2");
}

#[test]
fn lock_and_hook_rejection_leave_index_and_head_recoverable() {
    let (_tmp, g) = sample();
    let path = g.path().join("hook file.txt");
    fs::write(&path, "start\r\nlast").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    fs::write(&path, "change\r\nlast").unwrap();
    let c = Cancel::default();
    let change = g.status(&c).unwrap().unstaged.remove(0);
    let action = Patch {
        file: change.clone(),
        original: g.diff(&change, "", &c).unwrap().into(),
        hunks: vec![0],
    };
    let lock = g.path().join(".git/index.lock");
    fs::write(&lock, "held").unwrap();
    assert!(g.execute(&action).is_err());
    assert_eq!(fs::read_to_string(&lock).unwrap(), "held");
    fs::remove_file(lock).unwrap();
    g.execute(&action).unwrap();
    assert_eq!(git(g.path(), &["show", ":hook file.txt"]), "change\r\nlast");
    let hook = g.path().join("no-hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let old = g.status(&c).unwrap();
    let op = Commit {
        message: "保留提交说明".into(),
        amend: false,
        expected: old.into(),
    };
    assert!(g.execute(&op).is_err());
    assert_eq!(
        git(g.path(), &["show", "HEAD:hook file.txt"]),
        "start\r\nlast"
    );
    assert_eq!(git(g.path(), &["show", ":hook file.txt"]), "change\r\nlast");
    fs::remove_file(hook).unwrap();
    g.execute(&op).unwrap();
    assert_eq!(g.status(&c).unwrap().changed_paths, 0);
}

#[test]
fn rename_preview_and_unstage_keep_worktree_bytes() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let before = "旧 文件 [1].rs";
    let after = "新 文件 [2].rs";
    let original = (0..22).map(|i| format!("row {i}\n")).collect::<String>();
    fs::write(g.path().join(before), &original).unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "移动前");
    git(g.path(), &["mv", "--", before, after]);
    let moved = original.replace("row 4\n", "changed\n");
    fs::write(g.path().join(after), &moved).unwrap();
    g.execute(&StageAll).unwrap();
    let status = g.status(&c).unwrap();
    assert_eq!(status.staged.len(), 1);
    let rename = status.staged.first().unwrap();
    assert_eq!(rename.old_path.as_deref(), Some(before));
    assert_eq!(rename.path, after);
    let patch = g.diff(rename, "", &c).unwrap();
    assert!(patch.contains("rename from 旧 文件 [1].rs"));
    assert!(patch.contains("rename to 新 文件 [2].rs"));
    assert!(patch.contains("-row 4\n+changed\n"));
    assert!(!patch.contains("+row 1\n"));
    g.execute(&Unstage(vec![rename.clone()])).unwrap();
    assert!(g.status(&c).unwrap().staged.is_empty());
    assert_eq!(fs::read_to_string(g.path().join(after)).unwrap(), moved);
}

#[test]
fn stage_late_hunk_and_preserve_binary_neighbor() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let path = g.path().join("large.txt");
    let binary = g.path().join("data.bin");
    let original = (0..1350).map(|i| format!("row {i}\n")).collect::<String>();
    fs::write(&path, &original).unwrap();
    fs::write(&binary, [0, 0, 1, 2]).unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "多区块");
    let changed = (0..1350)
        .map(|i| {
            if i % 10 == 0 {
                format!("changed {i}\n")
            } else {
                format!("row {i}\n")
            }
        })
        .collect::<String>();
    fs::write(&path, &changed).unwrap();
    fs::write(&binary, [0, 0, 3, 4]).unwrap();
    let list = g.status(&c).unwrap().unstaged;
    let binary_diff = g.diff(&list[0], "", &c).unwrap();
    assert!(binary_diff.contains("Binary files "));
    let file = list[1].clone();
    let raw = g.diff(&file, "", &c).unwrap();
    assert_eq!(raw.matches("\n@@ ").count(), 135);
    g.execute(&Patch {
        file,
        original: raw.into(),
        hunks: vec![134],
    })
    .unwrap();
    assert_eq!(
        git(g.path(), &["show", ":large.txt"]),
        original.replace("row 1340\n", "changed 1340\n")
    );
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
    assert_eq!(g.status(&c).unwrap().staged.len(), 1);
    assert_eq!(fs::read(binary).unwrap(), [0, 0, 3, 4]);
}

fn ahead_fixture() -> (TempDir, Repository) {
    let (tmp, g) = sample();
    fs::write(g.path().join("root.txt"), "base\n").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "共同基线");
    let remote = tmp.path().join("upstream.git");
    git(g.path(), &["init", "--bare", remote.to_str().unwrap()]);
    git(
        g.path(),
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(g.path(), &["push", "-u", "origin", "main"]);
    (tmp, g)
}
fn put(g: &Repository, file: &str, text: &str, message: &str) {
    fs::write(g.path().join(file), text).unwrap();
    g.execute(&StageAll).unwrap();
    commit(g, message);
}

#[test]
fn undo_preserves_index_and_worktree_and_refuses_published_tips() {
    let (_tmp, g) = ahead_fixture();
    let c = Cancel::default();
    assert!(g.local_history(&c).is_err());
    let base = git(g.path(), &["rev-parse", "HEAD"]);
    put(&g, "a file", "one\n", "一");
    let plan = g.local_history(&c).unwrap();
    assert_eq!(plan.commits.len(), 1);
    let old = plan.tip().unwrap().to_owned();
    fs::write(g.path().join("root.txt"), "staged").unwrap();
    g.execute(&StageAll).unwrap();
    fs::write(g.path().join("root.txt"), "unstaged").unwrap();
    let before = git(g.path(), &["write-tree"]);
    let action = Rewrite {
        plan: plan.clone().into(),
        edit: git_model::HistoryEdit::Undo,
    };
    g.execute(&action).unwrap();
    assert_eq!(git(g.path(), &["rev-parse", "HEAD"]), base);
    assert_eq!(git(g.path(), &["write-tree"]), before);
    assert_eq!(git(g.path(), &["rev-parse", &plan.backup()]).trim(), old);
    assert_eq!(
        fs::read_to_string(g.path().join("root.txt")).unwrap(),
        "unstaged"
    );
    assert!(g.execute(&action).is_err());
    assert_eq!(g.status(&c).unwrap().staged.len(), 2);
    let page = g
        .history(
            &Query {
                limit: 20,
                ..Default::default()
            },
            &c,
        )
        .unwrap();
    assert!(page.commits.iter().all(|commit| commit.id != old));
    let backups = g.refs(&c).unwrap().backups;
    assert!(backups.contains(&old));
    g.execute(&BranchAt {
        name: "rescued".into(),
        revision: old.clone(),
    })
    .unwrap();
    assert_eq!(git(g.path(), &["rev-parse", "rescued"]).trim(), old);
    assert_eq!(git(g.path(), &["write-tree"]), before);
}

#[test]
fn reorder_and_squash_linear_commits_leave_tree_intact() {
    let (_tmp, g) = ahead_fixture();
    let c = Cancel::default();
    for (name, subject) in [("a", "甲"), ("b", "乙"), ("c", "丙")] {
        put(&g, name, subject, subject)
    }
    let tree = git(g.path(), &["rev-parse", "HEAD^{tree}"]);
    let plan = g.local_history(&c).unwrap();
    assert_eq!(plan.commits.len(), 3);
    assert_eq!(plan.commits[0].subject(), "甲");
    let change = |groups| Rewrite {
        plan: plan.clone().into(),
        edit: git_model::HistoryEdit::Arrange(groups),
    };
    assert!(g.execute(&change(vec![vec![1], vec![1], vec![2]])).is_err());
    assert!(g.execute(&change(vec![vec![1], vec![2]])).is_err());
    g.execute(&change(vec![vec![1], vec![0], vec![2]])).unwrap();
    assert_eq!(
        git(g.path(), &["log", "--format=%s", "-3"])
            .lines()
            .collect::<Vec<_>>(),
        ["丙", "甲", "乙"]
    );
    assert_eq!(git(g.path(), &["rev-parse", "HEAD^{tree}"]), tree);
    assert!(g.execute(&change(vec![vec![0, 1, 2]])).is_err());
    let next = g.local_history(&c).unwrap();
    g.execute(&Rewrite {
        plan: next.into(),
        edit: git_model::HistoryEdit::Arrange(vec![vec![0, 1, 2]]),
    })
    .unwrap();
    assert_eq!(
        git(g.path(), &["log", "--format=%B", "-1"]).trim(),
        "乙\n\n甲\n\n丙"
    );
    assert_eq!(git(g.path(), &["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(g.status(&c).unwrap().ahead, 1);
    assert_eq!(g.status(&c).unwrap().changed_paths, 0);
}

#[test]
fn rewrite_rejects_conflict_external_publish_and_missing_upstream() {
    let (_tmp, g) = ahead_fixture();
    let c = Cancel::default();
    put(&g, "root.txt", "intermediate\n", "A");
    put(&g, "root.txt", "final\n", "B");
    let plan = g.local_history(&c).unwrap();
    let before = git(g.path(), &["rev-parse", "HEAD"]);
    assert!(
        g.execute(&Rewrite {
            plan: plan.clone().into(),
            edit: git_model::HistoryEdit::Arrange(vec![vec![1], vec![0]])
        })
        .is_err()
    );
    assert_eq!(git(g.path(), &["rev-parse", "HEAD"]), before);
    assert_eq!(g.status(&c).unwrap().changed_paths, 0);
    git(g.path(), &["push", "origin", "HEAD:refs/heads/shared"]);
    assert!(
        g.execute(&Rewrite {
            plan: plan.into(),
            edit: git_model::HistoryEdit::Undo
        })
        .is_err()
    );
    g.execute(&UnsetUpstream {
        branch: "main".into(),
        expected: "origin/main".into(),
    })
    .unwrap();
    assert!(g.local_history(&c).is_err());
    g.execute(&SetUpstream {
        branch: "main".into(),
        remote_ref: "origin/main".into(),
    })
    .unwrap();
    assert_eq!(g.status(&c).unwrap().upstream, "origin/main");
}

fn resolve_first(g: &Repository, choice: git_model::Resolution) -> git_model::Action {
    let mut s = g.status(&Cancel::default()).unwrap();
    Resolve {
        conflict: s.unmerged.remove(0),
        choice,
        operation: s.operation,
        head: s.head,
    }
}
#[test]
fn merge_after_reopen_accepts_one_side_and_blocks_stale_resolution() {
    let (_tmp, g) = sample();
    put(&g, "冲突 [1].txt", "base", "base");
    g.execute(&NewBranch("feature".into())).unwrap();
    put(&g, "冲突 [1].txt", "other", "other");
    g.execute(&Switch("main".into())).unwrap();
    put(&g, "冲突 [1].txt", "local", "local");
    git(g.path(), &["tag", "v0"]);
    let tag = g.refs(&Cancel::default()).unwrap().tag_targets["v0"].clone();
    assert!(g.execute(&Merge("feature".into())).is_err());
    let g = Repository::open(g.path(), Path::new("git")).unwrap();
    assert!(g.execute(&Continue("merge".into())).is_err());
    assert!(g.execute(&Skip("merge".into())).is_err());
    let file = g.status(&Cancel::default()).unwrap().unstaged.remove(0);
    let patch = g.diff(&file, "", &Cancel::default()).unwrap();
    assert!(
        patch.contains("+<<<<<<<") && patch.contains("+other"),
        "{patch}"
    );
    assert!(g.execute(&StageAll).is_err());
    assert!(g.execute(&Stage(vec![file])).is_err());
    assert!(g.execute(&UnstageAll).is_err());
    let choice = resolve_first(&g, git_model::Resolution::Theirs);
    g.execute(&choice).unwrap();
    assert!(g.execute(&choice).is_err());
    g.execute(&Continue("merge".into())).unwrap();
    assert_eq!(git(g.path(), &["show", "HEAD:冲突 [1].txt"]), "other");
    git(g.path(), &["tag", "-f", "v0"]);
    assert!(
        g.execute(&DeleteTag {
            name: "v0".into(),
            expected: tag
        })
        .is_err()
    );
    let tag = g.refs(&Cancel::default()).unwrap().tag_targets["v0"].clone();
    g.execute(&DeleteTag {
        name: "v0".into(),
        expected: tag,
    })
    .unwrap();
    assert!(g.refs(&Cancel::default()).unwrap().tags.is_empty());
}
#[test]
fn rebase_reopen_skip_or_mark_and_continue() {
    for skip in [true, false] {
        let (_tmp, g) = sample();
        put(&g, "f", "base", "base");
        g.execute(&NewBranch("dev".into())).unwrap();
        put(&g, "f", "other", "other");
        g.execute(&Switch("main".into())).unwrap();
        put(&g, "f", "mine", "mine");
        put(&g, "later", "later", "later");
        assert!(
            g.execute(&Rebase(
                g.plan_rebase("dev", &Cancel::default()).unwrap().into()
            ))
            .is_err()
        );
        let g = Repository::open(g.path(), Path::new("git")).unwrap();
        if skip {
            g.execute(&Skip("rebase".into())).unwrap();
        } else {
            fs::write(g.path().join("f"), "resolved").unwrap();
            g.execute(&resolve_first(&g, git_model::Resolution::Mark))
                .unwrap();
            g.execute(&Continue("rebase".into())).unwrap();
        }
        assert_eq!(
            git(g.path(), &["show", "HEAD:f"]),
            if skip { "other" } else { "resolved" }
        );
        assert_eq!(git(g.path(), &["show", "HEAD:later"]), "later");
        assert!(g.status(&Cancel::default()).unwrap().operation.is_none());
    }
}

#[test]
fn scoped_status_tracks_literal_folder_and_preserves_siblings() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    for dir in ["x[1]", "x[1]0", "x1"] {
        fs::create_dir(g.path().join(dir)).unwrap();
        fs::write(g.path().join(dir).join("f"), "base").unwrap();
    }
    g.execute(&StageAll).unwrap();
    commit(&g, "base");
    for dir in ["x[1]", "x[1]0", "x1"] {
        fs::write(g.path().join(dir).join("f"), "edited").unwrap();
        fs::write(g.path().join(dir).join("new"), "new").unwrap();
    }
    let old = g.status(&c).unwrap();
    fs::write(g.path().join("x[1]/f"), "base").unwrap();
    let fresh = g.folder_status(&old, "x[1]", &c).unwrap().unwrap();
    assert_eq!(fresh.changed_paths, 5);
    assert_eq!(fresh, g.status(&c).unwrap());
    fs::write(g.path().join("x[1]/f"), "edited").unwrap();
    assert_eq!(g.folder_status(&fresh, "x[1]", &c).unwrap().unwrap(), old);
    assert!(g.folder_status(&old, "../x1", &c).unwrap().is_none());
    g.execute(&StageAll).unwrap();
    assert!(g.folder_status(&old, "x[1]", &c).unwrap().is_none());
    assert!(
        g.folder_status(&g.status(&c).unwrap(), "x1", &c)
            .unwrap()
            .is_none()
    );
}

#[test]
fn deletion_side_and_external_cherry_pick_recover() {
    let (_tmp, g) = sample();
    put(&g, "a", "base", "base");
    g.execute(&NewBranch("dev".into())).unwrap();
    git(g.path(), &["rm", "a"]);
    commit(&g, "delete");
    g.execute(&Switch("main".into())).unwrap();
    put(&g, "a", "mine", "mine");
    let original = git(g.path(), &["rev-parse", "HEAD"]);
    let output = Command::new("git")
        .args(["cherry-pick", "dev"])
        .current_dir(g.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let g = Repository::open(g.path(), Path::new("git")).unwrap();
    let c = Cancel::default();
    assert_eq!(
        g.status(&c).unwrap().operation.as_deref(),
        Some("cherry-pick")
    );
    g.execute(&Skip("cherry-pick".into())).unwrap();
    assert_eq!(git(g.path(), &["rev-parse", "HEAD"]), original);
    assert_eq!(fs::read_to_string(g.path().join("a")).unwrap(), "mine");
    assert!(g.execute(&Merge("dev".into())).is_err());
    g.execute(&resolve_first(&g, git_model::Resolution::Theirs))
        .unwrap();
    g.execute(&Continue("merge".into())).unwrap();
    assert!(!g.path().join("a").exists());
    assert_eq!(g.status(&c).unwrap().changed_paths, 0);
}

#[test]
fn stale_branch_and_merge_boundary_are_never_rewritten() {
    let (_tmp, g) = ahead_fixture();
    let c = Cancel::default();
    put(&g, "a", "one", "A");
    let plan = g.local_history(&c).unwrap();
    g.execute(&NewBranch("other".into())).unwrap();
    assert!(
        g.execute(&Rewrite {
            plan: plan.into(),
            edit: git_model::HistoryEdit::Undo
        })
        .is_err()
    );
    put(&g, "b", "other", "B");
    git(g.path(), &["push", "-u", "origin", "other"]);
    g.execute(&Switch("main".into())).unwrap();
    assert!(g.execute(&DeleteBranch("other".into())).is_err());
    put(&g, "c", "mine", "C");
    g.execute(&Merge("other".into())).unwrap();
    assert!(g.local_history(&c).is_err());
    put(&g, "d", "new", "D");
    assert_eq!(g.local_history(&c).unwrap().commits.len(), 1);
}

#[test]
fn folded_reorder_keeps_group_author_and_unstaged_content() {
    let (_tmp, g) = ahead_fixture();
    let c = Cancel::default();
    put(&g, "a", "A", "A");
    git(g.path(), &["config", "user.name", "Second Author"]);
    put(&g, "b", "B", "B");
    git(g.path(), &["config", "user.name", "Third Author"]);
    put(&g, "c", "C", "C");
    let plan = g.local_history(&c).unwrap();
    let tree = git(g.path(), &["rev-parse", "HEAD^{tree}"]);
    fs::write(g.path().join("c"), "unfinished").unwrap();
    g.execute(&Rewrite {
        plan: plan.into(),
        edit: git_model::HistoryEdit::Arrange(vec![vec![1, 0], vec![2]]),
    })
    .unwrap();
    assert_eq!(git(g.path(), &["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(
        git(g.path(), &["log", "-1", "--format=%an", "HEAD~"]).trim(),
        "Second Author"
    );
    assert_eq!(
        git(g.path(), &["log", "-1", "--format=%B", "HEAD~"]).trim(),
        "B\n\nA"
    );
    assert_eq!(
        fs::read_to_string(g.path().join("c")).unwrap(),
        "unfinished"
    );
}

#[test]
fn history_follow_finds_old_path_across_page_and_reverse_comparison() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let old = "旧 [1].txt";
    let new = "新 文件.txt";
    put(&g, old, "first\n", "old name");
    let start = git(g.path(), &["rev-parse", "HEAD"]).trim().to_owned();
    git(g.path(), &["mv", "--", old, new]);
    commit(&g, "rename");
    let rename = git(g.path(), &["rev-parse", "HEAD"]).trim().to_owned();
    put(&g, new, "first\nsecond\n", "after");
    let mut q = Query {
        revision: "HEAD".into(),
        path: Some(new.into()),
        follow: true,
        limit: 2,
        ..Default::default()
    };
    let pg = g.history(&q, &c).unwrap();
    assert!(pg.more);
    assert_eq!(pg.commits[1].id, rename);
    assert_eq!(pg.commits[1].matched_path.as_deref(), Some(new));
    q.skip = 2;
    let pg = g.history(&q, &c).unwrap();
    assert_eq!(pg.commits[0].id, start);
    assert_eq!(pg.commits[0].matched_path.as_deref(), Some(old));
    assert!(!pg.more);
    for (a, b, from, to) in [(&start, &rename, old, new), (&rename, &start, new, old)] {
        let result = g.compare(a, b, &c).unwrap();
        assert_eq!(result.files.len(), 1);
        let f = &result.files[0];
        assert_eq!(f.old_path.as_deref(), Some(from));
        assert_eq!(f.path, to);
        let patch = g.compare_file(f, a, b, &c).unwrap();
        assert!(
            patch.contains(&format!("rename from {from}"))
                && patch.contains(&format!("rename to {to}")),
            "{patch}"
        );
    }
    let d = g.details(&rename, &c).unwrap();
    assert_eq!(d.files[0].old_path.as_deref(), Some(old));
    let blame = g.blame("HEAD", new, &c).unwrap();
    assert_eq!(blame[0].oid.as_ref(), start);
    assert_eq!(blame[0].original_path.as_ref(), old);
    assert_eq!(blame[1].original_path.as_ref(), new);
    assert_eq!(blame[1].original_line, 2);
}

#[test]
fn combined_history_filters_validate_objects_and_literal_search() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    put(&g, "test[1].txt", "a\n", "release [X]");
    let expected = git(g.path(), &["rev-parse", "HEAD"]).trim().to_owned();
    put(&g, "test1.txt", "b\n", "release [X]");
    put(&g, "test[1].txt", "c\n", "release X");
    let mut q = Query {
        revision: "HEAD".into(),
        search: "[x]".into(),
        author: "flux test".into(),
        path: Some("test[1].txt".into()),
        since: "2000-01-01".into(),
        until: "2099-01-01".into(),
        limit: 10,
        ..Default::default()
    };
    let rows = g.history(&q, &c).unwrap();
    assert_eq!(rows.commits.len(), 1);
    assert_eq!(rows.commits[0].id, expected);
    q.until = "2001-01-01".into();
    assert!(g.history(&q, &c).unwrap().commits.is_empty());
    assert_eq!(
        g.resolve_commit(&expected[..9].to_uppercase(), &c).unwrap(),
        expected
    );
    let blob = git(g.path(), &["rev-parse", "HEAD:test1.txt"]);
    for key in [blob.trim(), "--all", "HEAD", "123", "deadbeef0000"] {
        assert!(g.resolve_commit(key, &c).is_err());
    }
}

#[test]
fn octopus_topology_and_tags_match_git_across_pages() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    put(&g, "base", "base", "base");
    for name in ["one", "two", "three"] {
        g.execute(&NewBranch(name.into())).unwrap();
        put(&g, name, name, name);
        g.execute(&Switch("main".into())).unwrap();
    }
    git(
        g.path(),
        &["merge", "--no-ff", "-m", "octopus", "one", "two", "three"],
    );
    git(g.path(), &["tag", "v1.0"]);
    let expected = git(g.path(), &["log", "--topo-order", "--all", "--format=%H"]);
    let mut seen = vec![];
    let mut graph = repo_session::Graph::default();
    for skip in [0, 2, 4] {
        let q = Query {
            topological: true,
            limit: 2,
            skip,
            ..Default::default()
        };
        let pg = g.history(&q, &c).unwrap();
        if skip == 0 {
            assert_eq!(pg.commits[0].parents.len(), 4);
            assert!(pg.commits[0].refs.contains("tag: v1.0"));
        }
        for entry in pg.commits {
            let row = graph.advance(&entry);
            if seen.is_empty() {
                assert_eq!(row.bottom.len(), 4)
            }
            if entry.parents.is_empty() {
                assert!(row.bottom.is_empty())
            }
            seen.push(entry.id)
        }
    }
    assert_eq!(seen, expected.lines().collect::<Vec<_>>());
}

#[test]
fn daily_ignore_rules_match_git_without_staging_or_changing_tracked_files() {
    use git_model::IgnoreRule::*;
    let (_tmp, g) = sample();
    let root = g.path();
    fs::write(root.join("keep.log"), "tracked").unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "initial");
    fs::write(root.join(".gitignore"), "# custom\r\n# no newline").unwrap();
    for dir in ["out [a]", "out a", "nested"] {
        fs::create_dir(root.join(dir)).unwrap();
    }
    for name in [
        "out [a]/a.txt",
        "out a/a.txt",
        "a.log",
        "nested/b.log",
        "build-ab.tmp",
        "nested/build-12.tmp",
        "build-1.tmp",
        "keep.log",
    ] {
        fs::write(root.join(name), "edit").unwrap();
    }
    for (p, rule) in [
        ("out [a]/a.txt", Directory("out [a]".into())),
        ("a.log", Extension),
        ("build-ab.tmp", Pattern("build-??.tmp".into())),
    ] {
        let action = Ignore {
            path: p.into(),
            rule,
        };
        g.execute(&action).unwrap();
        assert!(g.execute(&action).is_err());
    }
    let status = g.status(&Cancel::default()).unwrap();
    assert!(status.staged.is_empty());
    let mut entries: Vec<_> = status.unstaged.iter().map(|f| f.path.as_str()).collect();
    entries.sort();
    assert_eq!(
        entries,
        [".gitignore", "build-1.tmp", "keep.log", "out a/a.txt"]
    );
    assert_eq!(
        fs::read_to_string(root.join(".gitignore")).unwrap(),
        "# custom\r\n# no newline\r\n/out\\ \\[a\\]/\r\n*.log\r\nbuild-??.tmp\r\n"
    );
}

#[test]
fn daily_rebase_binds_both_tips_and_only_backs_up_on_confirmation() {
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let root = g.path();
    let add = |file: &str| {
        fs::write(root.join(file), file).unwrap();
        g.execute(&StageAll).unwrap();
        commit(&g, file);
    };
    add("base");
    let original = git(root, &["symbolic-ref", "--short", "HEAD"]);
    git(root, &["switch", "-c", "target"]);
    add("target-file");
    git(root, &["switch", original.trim()]);
    add("本地改动");
    let plan = g.plan_rebase("target", &c).unwrap();
    assert_eq!(plan.commits, [(plan.head.clone(), "本地改动".into())]);
    let op = Rebase(plan.clone().into());
    git(root, &["switch", "-c", "same-head"]);
    assert!(g.execute(&op).is_err());
    git(root, &["switch", original.trim()]);
    git(root, &["branch", "-f", "target", "HEAD^"]);
    assert!(g.execute(&op).is_err());
    git(root, &["branch", "-f", "target", &plan.target_tip]);
    fs::write(root.join("base"), "dirty").unwrap();
    assert!(g.execute(&op).is_err());
    assert!(g.plan_rebase("target", &c).is_err());
    fs::write(root.join("base"), "base").unwrap();
    assert!(git(root, &["for-each-ref", "refs/gitflux/undo"]).is_empty());
    g.execute(&op).unwrap();
    assert_eq!(git(root, &["rev-parse", "HEAD^"]).trim(), plan.target_tip);
    assert_eq!(
        git(
            root,
            &["rev-parse", &format!("refs/gitflux/undo/{}", plan.head)]
        )
        .trim(),
        plan.head
    );
    assert!(g.execute(&op).is_err());
    assert!(g.status(&c).unwrap().unstaged.is_empty());
}

#[test]
fn daily_last_line_preserves_crlf_and_no_newline_in_both_directions() {
    use git_model::Line::{New, Old};
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let root = g.path();
    let file = root.join("file.txt");
    let original = "one\r\ntwo\r\nlast";
    fs::write(&file, original).unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "initial");
    for end in ["changed", "changed\r\n"] {
        let text = format!("first\r\ntwo\r\n{end}");
        fs::write(&file, &text).unwrap();
        let f = g.status(&c).unwrap().unstaged.remove(0);
        let lines = |f: &git_model::Change, start, end| Lines {
            file: f.clone(),
            original: g.diff(f, "", &c).unwrap().into(),
            start,
            end,
        };
        assert!(g.execute(&lines(&f, New(3), New(3))).is_err());
        g.execute(&lines(&f, Old(3), New(3))).unwrap();
        assert_eq!(
            git(root, &["show", ":file.txt"]),
            format!("one\r\ntwo\r\n{end}")
        );
        let idx = g.status(&c).unwrap().staged.remove(0);
        g.execute(&lines(&idx, Old(3), New(3))).unwrap();
        assert_eq!(git(root, &["show", ":file.txt"]), original);
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }
}

#[test]
fn daily_partial_unstage_keeps_rename_and_executable_bit() {
    use git_model::Line::{New, Old};
    let (_tmp, g) = sample();
    let c = Cancel::default();
    let root = g.path();
    let name = "新 文件 [1].txt";
    let original = (1..=30).map(|i| format!("row {i}\n")).collect::<String>();
    fs::write(root.join("before"), &original).unwrap();
    g.execute(&StageAll).unwrap();
    commit(&g, "initial");
    git(root, &["mv", "before", name]);
    let first = original.replace("row 3\n", "first\n");
    let text = first.replace("row 25\n", "last\n");
    fs::write(root.join(name), &text).unwrap();
    g.execute(&StageAll).unwrap();
    git(root, &["update-index", "--chmod=+x", "--", name]);
    let staged = || g.status(&c).unwrap().staged.remove(0);
    let f = staged();
    assert_eq!(f.code, 'R');
    g.execute(&Lines {
        original: g.diff(&f, "", &c).unwrap().into(),
        file: f,
        start: Old(25),
        end: New(25),
    })
    .unwrap();
    assert_eq!(git(root, &["show", &format!(":{name}")]), first);
    let f = staged();
    g.execute(&Patch {
        original: g.diff(&f, "", &c).unwrap().into(),
        file: f,
        hunks: vec![0],
    })
    .unwrap();
    assert_eq!(git(root, &["show", &format!(":{name}")]), original);
    assert_eq!(staged().old_path.as_deref(), Some("before"));
    assert!(git(root, &["ls-files", "--stage", "--", name]).starts_with("100755 "));
    assert_eq!(fs::read_to_string(root.join(name)).unwrap(), text);
}

fn insert_conflict(root: &Path, name: &str, mode: &str, versions: [&str; 3]) {
    use std::{io::Write, process::Stdio};
    let mut git = Command::new("git")
        .args(["update-index", "--index-info"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = git.stdin.take().unwrap();
    for (i, id) in versions.iter().enumerate() {
        if !id.is_empty() {
            writeln!(input, "{mode} {} {}\t{name}", id.trim(), i + 1).unwrap();
        }
    }
    drop(input);
    assert!(git.wait().unwrap().success());
}

#[test]
fn daily_gitlink_resolves_index_only_without_traversing_untracked_directories() {
    use git_model::Resolution::*;
    let (_tmp, g) = sample();
    let root = g.path();
    let name = "child [1]";
    let child = root.join(name);
    put(&g, "f", "1", "base");
    put(&g, "f", "2", "ours");
    put(&g, "f", "3", "theirs");
    let rev = |r: &str| git(root, &["rev-parse", r]);
    let (base, ours, theirs) = (rev("HEAD^^"), rev("HEAD^"), rev("HEAD"));
    fs::create_dir(&child).unwrap();
    fs::write(child.join("keep"), "local").unwrap();
    insert_conflict(root, name, "160000", [&base, &ours, &theirs]);
    let status = g.status(&Cancel::default()).unwrap();
    assert!(status.unmerged[0].gitlink() && !status.unmerged[0].editable());
    assert!(g.merge_inputs(&status.unmerged[0]).is_err());
    assert!(g.execute(&resolve_first(&g, Mark)).is_err());
    g.execute(&resolve_first(&g, Theirs)).unwrap();
    assert_eq!(rev(":child [1]"), theirs);
    git(root, &["update-index", "--force-remove", "--", name]);
    insert_conflict(root, name, "160000", [&base, &ours, ""]);
    g.execute(&resolve_first(&g, Theirs)).unwrap();
    assert!(
        git(root, &["ls-files", "--stage"])
            .lines()
            .all(|l| !l.contains("child"))
    );
    assert_eq!(fs::read_to_string(child.join("keep")).unwrap(), "local");
    git(&child, &["init", "-b", "main"]);
    git(&child, &["add", "keep"]);
    git(
        &child,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=no-hooks",
            "commit",
            "-m",
            "child",
        ],
    );
    fs::write(child.join("keep"), "local changes").unwrap();
    insert_conflict(root, name, "160000", [&base, &ours, &theirs]);
    g.execute(&resolve_first(&g, Mark)).unwrap();
    assert_eq!(rev(":child [1]"), git(&child, &["rev-parse", "HEAD"]));
    assert_eq!(
        fs::read_to_string(child.join("keep")).unwrap(),
        "local changes"
    );
}

#[test]
fn daily_link_uses_reviewed_object_even_when_windows_materializes_text() {
    use git_model::Resolution::*;
    let (_tmp, g) = sample();
    let root = g.path();
    git(root, &["config", "core.symlinks", "false"]);
    put(&g, "safe", "unchanged", "base");
    let blob = |value: &str| {
        fs::write(root.join("source"), value).unwrap();
        git(root, &["hash-object", "-w", "source"])
    };
    let (a, b, c) = (blob("old"), blob("ours"), blob("safe"));
    fs::write(root.join("link"), "ours").unwrap();
    insert_conflict(root, "link", "120000", [&a, &b, &c]);
    let status = g.status(&Cancel::default()).unwrap();
    assert!(status.unmerged[0].symlink() && !status.unmerged[0].mergeable());
    assert!(g.execute(&resolve_first(&g, Mark)).is_err());
    g.execute(&resolve_first(&g, Theirs)).unwrap();
    assert_eq!(git(root, &["show", ":link"]), "safe");
    assert!(git(root, &["ls-files", "--stage", "link"]).starts_with("120000 "));
    assert_eq!(fs::read_to_string(root.join("link")).unwrap(), "safe");
    assert_eq!(fs::read_to_string(root.join("safe")).unwrap(), "unchanged");
}

#[test]
fn daily_modify_delete_conflict_can_take_deletion() {
    let (_tmp, g) = sample();
    let root = g.path();
    put(&g, "case", "old", "base");
    g.execute(&NewBranch("remove".into())).unwrap();
    git(root, &["rm", "case"]);
    commit(&g, "deleted");
    g.execute(&Switch("main".into())).unwrap();
    put(&g, "case", "local", "modified");
    assert!(g.execute(&Merge("remove".into())).is_err());
    let status = g.status(&Cancel::default()).unwrap();
    assert_eq!(status.unmerged[0].modes[2], "000000");
    assert!(!status.unmerged[0].mergeable());
    g.execute(&resolve_first(&g, git_model::Resolution::Theirs))
        .unwrap();
    assert!(!root.join("case").exists());
    assert_eq!(g.status(&Cancel::default()).unwrap().conflicts, 0);
    g.execute(&Continue("merge".into())).unwrap();
}

use super::*;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

fn publish(f: &Fixture) {
    git(f.repo.path(), &["add", "-A"]);
    git(f.repo.path(), &["commit", "-m", "setup"]);
    git(f.repo.path(), &["push", "team", "main"]);
    git(&f.peer, &["pull", "--ff-only", "origin", "main"]);
}
fn merge(f: &Fixture) {
    send(f);
    let SyncOutcome::Diverged(d) = run(&f.repo, pull()).unwrap() else {
        panic!()
    };
    assert!(f.repo.integrate(&d, Integration::Merge).is_err());
}
#[test]
fn simple_files_share_one_full_request_and_independent_block_numbers() {
    let f = fixture();
    let p = f.repo.path();
    fs::write(p.join("other"), "top\nstart\nunrelated tail\n").unwrap();
    publish(&f);
    for (root, tag) in [(p, "local"), (&f.peer, "remote")] {
        fs::write(root.join("other"), format!("top\n{tag}\nunrelated tail\n")).unwrap();
        change(root, tag);
    }
    merge(&f);
    let calls = AtomicUsize::new(0);
    let result=solve(&f,&Fake(|data:&str|{
        calls.fetch_add(1,Ordering::SeqCst);
        let v:Value=serde_json::from_str(data).unwrap();
        let files=v["files"].as_array().unwrap();
        assert_eq!(files.len(),2);
        let item=files.iter().find(|d|d["path"]=="other").unwrap();
        for version in ["before","left","right","current"]{
            assert!(item[version].as_str().unwrap().contains("unrelated tail"))
        }
        let answers=files.iter().rev().map(|d|json!({"id":1,"file":d["file"],"text":format!("merged-{}",d["path"].as_str().unwrap()),"decision":decision("校验后再调用")})).collect::<Vec<_>>();
        json!({"answers":answers}).to_string()
    })).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(result.contains("1 次请求"));
    assert_eq!(git(p, &["show", "HEAD:base"]), "merged-base");
    assert_eq!(
        git(p, &["show", "HEAD:other"]),
        "top\nmerged-other\nunrelated tail"
    );
}

fn callers(restore: bool) -> Fixture {
    let f = fixture();
    let p = f.repo.path();
    for (name, src) in [
        ("caller.rs", "let value = Reduce(20);\n"),
        ("bad.rs", "Reduce(20); password=private-fixture\n"),
        ("ignored.rs", "Reduce(20); private-fixture\n"),
        ("binary.rs", "Reduce(20);\0private-fixture\n"),
        (".env", "Reduce(20); private-fixture\n"),
    ] {
        fs::write(p.join(name), src).unwrap();
    }
    publish(&f);
    fs::write(p.join(".git/info/exclude"), "ignored.rs\n").unwrap();
    fs::write(p.join("untracked.rs"), "Reduce(20); private-fixture\n").unwrap();
    change(&f.peer, "fn Reduce(p: i32) { log(); }\n");
    if restore {
        send(&f);
        fs::write(p.join("base"), "fn Reduce(p: f32) { local(); }\n").unwrap();
        assert!(run(&f.repo, pull()).is_err());
    } else {
        change(p, "fn Reduce(p: f32) { local(); }\n");
        merge(&f);
    }
    f
}
fn responses(s: &str, n: usize) -> String {
    let v: Value = serde_json::from_str(s).unwrap();
    assert!(!s.contains("private-fixture"));
    match n {
        0=>json!({"search":"Reduce"}),
        1=>{
            assert_eq!(v["related"]["results"].as_array().unwrap().len(),1);
            assert_eq!(v["related"]["results"][0]["path"],"caller.rs");
            json!({"read":v["related"]["results"][0]["file"],"start":1})
        },
        2=>{
            let file=&v["related"]["results"][1]["file"];
            json!({"answers":[{"file":1,"id":1,"text":"fn Reduce(p: f32) { local(); log(); }","decision":decision("校验后再调用")}],
                "edits":[{"source":1,"file":file,"symbol":"Reduce","old":"Reduce(20)","new":"Reduce(0.2)"}]})
        },
        3=>json!({"ok":true,"reason":"100 点减免 20% 后为 80 点，调用处只转换一次"}),
        _=>panic!("unexpected request")
    }.to_string()
}
fn checker(f: &Fixture) -> repo_session::Verification {
    let path = f._tmp.path();
    let exe = path.join(format!("verify{}", std::env::consts::EXE_SUFFIX));
    fs::write(path.join("verify.rs"),r#"
        fn main(){
            use std::{fs,path::Path};
            for file in [".git",".env","ignored.rs","bad.rs","binary.rs","untracked.rs"]{
                assert!(!Path::new(file).exists());
            }
            let caller=fs::read_to_string("caller.rs").unwrap();
            let value=caller.split_once("Reduce(").unwrap().1.split_once(')').unwrap().0.parse::<f64>().unwrap();
            assert_eq!(100.0*(1.0-value),80.0);
            assert!(fs::read_to_string("base").unwrap().contains("local(); log();"));
            fs::write("base","test changes must not escape").unwrap();
        }
    "#).unwrap();
    assert!(
        Command::new("rustc")
            .current_dir(path)
            .args(["verify.rs", "-o"])
            .arg(&exe)
            .status()
            .unwrap()
            .success()
    );
    repo_session::Verification {
        isolated: false,
        checker: Some(exe),
        unity: None,
    }
}
fn checked(f: &Fixture, model: &dyn ModelProvider) -> anyhow::Result<String> {
    f.repo.solve_checked(
        &f.repo.active_pull().unwrap(),
        model,
        &Cancel::default(),
        |_| {},
        &checker(f),
    )
}
#[test]
fn scoped_lookup_and_targeted_repair_preserve_history_boundary() {
    for restore in [false, true] {
        let f = callers(restore);
        let p = f.repo.path();
        let before = git(p, &["rev-parse", "HEAD"]);
        let calls = AtomicUsize::new(0);
        let result = checked(
            &f,
            &Fake(|s: &str| responses(s, calls.fetch_add(1, Ordering::SeqCst))),
        )
        .unwrap();
        assert!(result.contains("关联修复 caller.rs"));
        assert!(result.contains("项目验证通过"));
        assert!(
            fs::read_to_string(p.join("base"))
                .unwrap()
                .contains("local(); log();")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        assert_eq!(
            fs::read_to_string(p.join("caller.rs")).unwrap().trim(),
            "let value = Reduce(0.2);"
        );
        assert_eq!(git(p, &["diff", "--cached", "--name-only"]), "");
        if restore {
            assert_eq!(git(p, &["rev-parse", "HEAD"]), before);
            assert_eq!(
                git(p, &["show", "HEAD:caller.rs"]),
                "let value = Reduce(20);"
            );
            assert!(git(p, &["diff", "--name-only"]).contains("caller.rs"));
        } else {
            assert_ne!(git(p, &["rev-parse", "HEAD"]), before);
            assert_eq!(
                git(p, &["show", "HEAD:caller.rs"]),
                "let value = Reduce(0.2);"
            );
        }
    }
}

#[test]
fn dependency_edited_during_review_is_never_overwritten() {
    let f = callers(false);
    let p = f.repo.path();
    let before = fs::read(p.join("base")).unwrap();
    let index = git(p, &["ls-files", "-s"]);
    let count = AtomicUsize::new(0);
    let result = checked(
        &f,
        &Fake(|s: &str| {
            let n = count.fetch_add(1, Ordering::SeqCst);
            if n == 3 {
                fs::write(p.join("caller.rs"), "manual").unwrap()
            }
            responses(s, n)
        }),
    );
    assert!(result.unwrap_err().to_string().contains("已变化"));
    assert_eq!(fs::read_to_string(p.join("caller.rs")).unwrap(), "manual");
    assert_eq!(fs::read(p.join("base")).unwrap(), before);
    assert_eq!(git(p, &["ls-files", "-s"]), index);
}

#[test]
fn failed_review_and_unknown_file_leave_unmerged_index() {
    let f = callers(false);
    let p = f.repo.path();
    let index = git(p, &["ls-files", "-s"]);
    let before = fs::read(p.join("base")).unwrap();
    for kind in 0..4 {
        let calls = AtomicUsize::new(0);
        let result = solve(
            &f,
            &Fake(|s: &str| {
                let n = calls.fetch_add(1, Ordering::SeqCst);
                match (n, kind) {
                    (3, 0) => json!({"ok":false,"reason":"无法确认参数单位"}).to_string(),
                    (2, 1) => responses(s, n).replace("\"file\":2", "\"file\":765"),
                    (2, 2) => responses(s, n).replace("Reduce(20)", "unknown(20)"),
                    _ => responses(s, n),
                }
            }),
        );
        let err = result.unwrap_err().to_string();
        if kind == 3 {
            assert!(err.contains("需要项目验证"), "{err}")
        }
        assert_eq!(git(p, &["ls-files", "-s"]), index);
        assert_eq!(fs::read(p.join("base")).unwrap(), before);
    }
}

#[test]
fn failed_project_test_preserves_all_inputs() {
    let f = callers(false);
    let p = f.repo.path();
    let before = fs::read(p.join("base")).unwrap();
    let index = git(p, &["ls-files", "-s"]);
    let calls = AtomicUsize::new(0);
    let error = checked(
        &f,
        &Fake(|s: &str| {
            responses(s, calls.fetch_add(1, Ordering::SeqCst))
                .replace("Reduce(0.2)", "Reduce(0.02)")
        }),
    )
    .unwrap_err();
    assert!(error.to_string().contains("验证失败"), "{error:#}");
    assert_eq!(fs::read(p.join("base")).unwrap(), before);
    assert_eq!(git(p, &["ls-files", "-s"]), index);
    assert_eq!(
        fs::read_to_string(p.join("caller.rs")).unwrap().trim(),
        "let value = Reduce(20);"
    );
}

#[test]
fn stage_failure_restores_preimages() {
    let (f, _, _) = conflicted_pull();
    let p = f.repo.path();
    let before = fs::read(p.join("base")).unwrap();
    let idx = git(p, &["ls-files", "-s"]);
    let result = solve(
        &f,
        &Fake(|_: &str| {
            fs::write(p.join(".git/index.lock"), "lock fixture").unwrap();
            answer("combined")
        }),
    );
    assert!(result.is_err());
    assert_eq!(fs::read(p.join("base")).unwrap(), before);
    assert_eq!(git(p, &["ls-files", "-s"]), idx);
    assert!(f.repo.pull_pending());
}

#[test]
fn many_files_share_one_caller_and_stage_once_after_group_review() {
    let f = fixture();
    let p = f.repo.path();
    let names = (0..20)
        .map(|i| format!("Service{i}.cs"))
        .collect::<Vec<_>>();
    for file in &names {
        fs::write(p.join(file), "SetMode(old);\n").unwrap();
    }
    fs::write(p.join("caller.cs"), "SetMode(old);\n").unwrap();
    publish(&f);
    for (root, side) in [(p, "left"), (&f.peer, "right")] {
        for file in &names {
            fs::write(root.join(file), format!("SetMode({side});\n")).unwrap();
        }
        git(root, &["commit", "-am", side]);
    }
    merge(&f);
    let idx = git(p, &["ls-files", "-s"]);
    let count = AtomicUsize::new(0);
    let result=solve(&f,&Fake(|s:&str|{
        count.fetch_add(1,Ordering::SeqCst);
        let v:Value=serde_json::from_str(s).unwrap();
        if v.is_array(){
            assert_eq!(v.as_array().unwrap().len(),3);
            assert_eq!(git(p,&["ls-files","-s"]),idx);
            return json!({"ok":true,"reason":"三组共同修改一致"}).to_string()
        }
        if v.get("input").is_some(){
            return json!({"ok":true,"reason":"调用点已同步"}).to_string()
        }
        let files=v["files"].as_array().unwrap();
        if v["related"]["results"].as_array().unwrap().is_empty(){
            return json!({"search":"caller.cs"}).to_string()
        }
        let id=&v["related"]["results"][0]["file"];
        let a=files.iter().map(|d|json!({"file":d["file"],"id":1,"text":"SetMode(both);","decision":decision("校验后再调用")})).collect::<Vec<_>>();
        json!({"answers":a,"edits":[{"file":id,"source":files[0]["file"],"symbol":"SetMode","old":"SetMode(old);","new":"SetMode(both);"}]}).to_string()
    })).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 10);
    assert!(result.contains("已核对跨组修改"));
    assert_eq!(git(p, &["status", "--porcelain"]), "");
    assert_eq!(git(p, &["show", "HEAD:caller.cs"]), "SetMode(both);");
    for file in names {
        assert_eq!(
            fs::read_to_string(p.join(file)).unwrap().trim(),
            "SetMode(both);"
        );
    }
}

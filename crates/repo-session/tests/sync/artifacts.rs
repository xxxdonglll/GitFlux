//! Integration tests use synthetic documents, a fake model and the real sandbox.
use super::*;
use serde_json::{Value, json};

fn conflicting(files: &[(&str, [Vec<u8>; 3])]) -> Fixture {
    let f = fixture();
    let p = f.repo.path();
    git(p, &["config", "core.autocrlf", "false"]);
    for (i, branch) in ["ancestor", "topic", "main"].iter().enumerate() {
        if i == 1 {
            git(p, &["switch", "-c", branch]);
        }
        if i == 2 {
            git(p, &["switch", branch]);
        }
        for (path, versions) in files {
            fs::write(p.join(path), &versions[i]).unwrap()
        }
        git(p, &["add", "-A"]);
        git(p, &["commit", "-m", branch]);
    }
    assert!(
        !Command::new("git")
            .args(["merge", "topic"])
            .current_dir(p)
            .output()
            .unwrap()
            .status
            .success()
    );
    f
}
fn record(point: &str, left: &str, right: &str, resolution: &str, reason: &str) -> Value {
    json!({"point":point,"decision":{
        "leftChange":left,"rightChange":right,"resolution":resolution,"reason":reason
    }})
}

fn fields() -> Value {
    record(
        "flags",
        "field 1 set to 1",
        "field 2 set to 1",
        "merge fields 1 and 2 with value 1",
        "the flags are independent",
    )
}

fn raw() -> [Vec<u8>; 3] {
    [
        b"\0\xff00".to_vec(),
        b"\0\xff01".to_vec(),
        b"\0\xff10".to_vec(),
    ]
}
fn text() -> [Vec<u8>; 3] {
    ["start\n", "their\n", "our\n"].map(|s| s.as_bytes().to_vec())
}
#[test]
fn mixed_discard_apply_and_manual_finish() {
    let f = conflicting(&[("a.bytes", raw()), ("b.txt", text()), ("c.bytes", raw())]);
    let p = f.repo.path();
    fs::write(p.join("personal.txt"), "unstaged").unwrap();
    let before = git(p, &["ls-files", "-s"]);
    let model = Fake(|s: &str| {
        let q: Value = serde_json::from_str(s).unwrap();
        let Some(path) = q["path"].as_str() else {
            return answer("kept both");
        };
        if path == "c.bytes" {
            return json!({"skip":"no schema"}).to_string();
        }
        assert!(!s.contains("unstaged"));
        match q["history"].as_array().unwrap().len(){
            0=>json!({"list":"personal.txt"}),
            1=>{assert_eq!(q["history"][0]["paths"],json!([]));json!({"python":"result=left[:3]+right[-1:]"})},
            _=>json!({"verify":"assert candidate==bytes([0,255,49,49])\nprint('fields 1+2')\nverified=True","details":[fields()]})
        }.to_string()
    });
    let c = Cancel::default();
    let plan = preview(&f, &model, &c).unwrap();
    assert_eq!(plan.skipped(), &[("c.bytes".into(), "no schema".into())]);
    assert_eq!(plan.files().count(), 2);
    assert!(plan.diff(0, 1).unwrap().contains("fields 1+2"));
    assert_eq!(git(p, &["ls-files", "-s"]), before);
    drop(plan);
    assert_eq!(fs::read(p.join("a.bytes")).unwrap(), raw()[2]);
    let pending = git(p, &["ls-files", "-u", "--", "c.bytes"]);
    let plan = preview(&f, &model, &c).unwrap();
    let result = f.repo.apply_conflict_preview(plan);
    result.result.unwrap();
    assert_eq!(fs::read(p.join("a.bytes")).unwrap(), b"\0\xff11");
    assert_eq!(fs::read(p.join("c.bytes")).unwrap(), raw()[2]);
    assert_eq!(git(p, &["ls-files", "-u"]), pending);
    assert_eq!(git(p, &["show", ":b.txt"]), "kept both");
    assert_eq!(result.draft.len(), 2);
    assert!(result.draft.iter().all(|l| !l.contains("c.bytes")));
    assert!(result.draft.iter().any(|l| l.contains("merge fields")));
    git(p, &["add", "c.bytes"]);
    assert!(
        f.repo
            .resolution_message(&f.repo.status(&c).unwrap())
            .unwrap()
            .text()
            .contains("merge fields")
    );
    git(p, &["commit", "--no-edit"]);
    assert_eq!(
        fs::read_to_string(p.join("personal.txt")).unwrap(),
        "unstaged"
    );
}
#[test]
fn unresolved_file_keeps_its_whole_index_and_all_other_results_survive() {
    let multi = ["old", "theirs", "ours"]
        .map(|s| format!("{s}\n{}{}\n", "same\n".repeat(12), s).into_bytes());
    let f = conflicting(&[("a", text()), ("b", multi)]);
    let p = f.repo.path();
    let before = git(p, &["ls-files", "-u", "--", "b"]);
    let original = fs::read(p.join("b")).unwrap();
    let model = Fake(|_: &str| {
        json!({"answers":[{"id":1,"file":1,"text":"ok","decision":decision("检查后再分页")},
        {"id":1,"file":2,"text":"maybe","decision":decision("检查后再分页")},{"id":2,"file":2,"text":null,"reason":"unclear"}]}).to_string()
    });
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert!(plan.skipped()[0].1.contains("unclear"));
    let report = f.repo.apply_conflict_preview(plan);
    report.result.unwrap();
    assert_eq!(git(p, &["ls-files", "-u"]), before);
    assert_eq!(fs::read(p.join("b")).unwrap(), original);
    assert_eq!(report.draft.len(), 1);
}
#[test]
fn xlsx_real_triplet_verified_and_replayed() {
    let books=[(10,20),(10,21),(11,20)].map(|(a,b)|{
        let src=format!("import io,openpyxl\nw=openpyxl.Workbook()\ns=w.active\ns.append(['ID','value'])\ns.append([1,{a}])\ns.append([2,{b}])\ns['C2']='=B2+B3'\ns['B2'].number_format='0.00'\nw.create_sheet('中文')\no=io.BytesIO()\nw.save(o)\nresult=o.getvalue()");
        conflict_python::run(&src,&[],&||false).unwrap().data
    });
    let f = conflicting(&[("game.xlsx", books)]);
    let model = Fake(|s: &str| {
        let req: Value = serde_json::from_str(s).unwrap();
        let history = req["history"].as_array().unwrap();
        match history.len(){
            0=>json!({"python":"result=b'broken'"}),
            1=>json!({"verify":"print(len(candidate))\nverified=True","details":[fields()]}),
            2=>{assert!(history[1].get("error").is_some());json!({"python":"import openpyxl as x, io\nw=x.load_workbook(io.BytesIO(left))\nw.active['B3']=x.load_workbook(io.BytesIO(right)).active['B3'].value\no=io.BytesIO()\nw.save(o)\nresult=o.getvalue()"})},
            3=>json!({"verify":"import openpyxl as x,io\ns=x.load_workbook(io.BytesIO(candidate)).active\nassert s['B2'].value==11 and s['B3'].value==21\nprint('1: 10 -> 11, 2: 20 -> 21')\nverified=True","details":[
                    record("Sheet!B2","10 to 11","unchanged at 10","use 11","only the first row changed on the left"),
                    record("Sheet!B3","unchanged at 20","20 to 21","use 21","only the second row changed on the right")
                ]}),
            _=>panic!("{history:?}")
        }.to_string()
    });
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert!(plan.skipped().is_empty(), "{:?}", plan.skipped());
    assert!(plan.diff(0, 0).unwrap().contains("formulas"));
    let report = f.repo.apply_conflict_preview(plan);
    report.result.unwrap();
    assert_eq!(report.draft.len(), 2);
    assert!(git(f.repo.path(), &["ls-files", "-u"]).is_empty());
}
#[test]
fn xlsx_same_cell_decision_preserves_sides_and_resolution_note() {
    let books = [10, 12, 15].map(|v| {
        let src = format!("import io,openpyxl\nw=openpyxl.Workbook()\nw.active['A1']={v}\no=io.BytesIO()\nw.save(o)\nresult=o.getvalue()");
        conflict_python::run(&src, &[], &|| false).unwrap().data
    });
    // A deleted side must not shift the surviving version into its column.
    let check = conflict_python::run(
        include_str!("../../src/assistant/check-workbook.py"),
        &[
            ("base", &books[0]),
            ("right", &books[1]),
            ("candidate", &books[1]),
        ],
        &|| false,
    )
    .unwrap();
    assert!(
        check.report.contains("A1 '10' | ∅ | '12' -> '12'"),
        "{}",
        check.report
    );

    // A decision about another cell cannot cover the actual dispute.
    let missing = conflict_python::run(
        include_str!("../../src/assistant/check-workbook.py"),
        &[
            ("base", &books[0]),
            ("left", &books[2]),
            ("right", &books[1]),
            ("candidate", &books[2]),
            ("points", br#"["Sheet!A2"]"#),
        ],
        &|| false,
    )
    .unwrap();
    assert!(missing.data.is_empty() && missing.report.contains("Missing decision for Sheet!A1"));

    let f = conflicting(&[("settings.xlsx", books)]);
    let note = "Sheet!A1 左侧改动 10 提高到 15 · 右侧改动 10 提高到 12 · 最终处理 下限取 15 · 原因 12 低于现有最低要求";
    let model = Fake(|s: &str| {
        let req: Value = serde_json::from_str(s).unwrap();
        if req["candidateBytes"] == 0 {
            return json!({"python":"result=left"}).to_string();
        }
        json!({"verify":"import io,openpyxl\ndef read(b): return openpyxl.load_workbook(io.BytesIO(b)).active['A1'].value\nassert list(map(read,[base,left,right,candidate])) == [10,15,12,15]\nprint('A1 = 15')\nverified=True","details":[record("Sheet!A1","10 提高到 15","10 提高到 12","下限取 15","12 低于现有最低要求")]}).to_string()
    });
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert!(plan.skipped().is_empty(), "{:?}", plan.skipped());
    assert!(
        plan.diff(0, 0)
            .unwrap()
            .contains("A1 '10' | '15' | '12' -> '15'")
    );
    assert_eq!(plan.files().next().unwrap().4, note);
    assert!(!git(f.repo.path(), &["ls-files", "-u"]).is_empty());
    let report = f.repo.apply_conflict_preview(plan);
    report.result.unwrap();
    assert!(report.draft.iter().any(|entry| entry.contains(note)));
    assert!(git(f.repo.path(), &["ls-files", "-u"]).is_empty());
}

#[test]
fn attachment_obeys_scope_and_changes_invalidate_the_preview() {
    let f = conflicting(&[("file.bytes", raw())]);
    let p = f.repo.path();
    fs::write(p.join("rules.txt"), "safe source").unwrap();
    let c = Cancel::default();
    let model = Fake(|s: &str| {
        let q: Value = serde_json::from_str(s).unwrap();
        match q["history"].as_array().unwrap().len() {
            0=>json!({"attach":"../outside"}),
            1=>{assert!(q["history"][0].get("error").is_some());json!({"attach":"rules.txt"})}
            2 if q["history"][1].get("error").is_some()=>json!({"skip":"no file"}),
            2=>json!({"python":"assert ref1 == b'safe source'\nresult=left[:3]+right[-1:]"}),
            _=>json!({"verify":"assert candidate == b'\\x00\\xff11'\nprint('merged values')\nverified=True","details":[fields()]})
        }.to_string()
    });
    let original = git(p, &["ls-files", "-u"]);
    assert!(!preview(&f, &model, &c).unwrap().can_apply());
    let plan = f
        .repo
        .preview_conflicts(
            &f.repo.status(&c).unwrap(),
            None,
            PreviewOptions {
                access: ai_core::RepoAccess::Workspace,
                model: &model,
                checks: &Default::default(),
                cancel: &c,
                observer: &|_| {},
            },
        )
        .unwrap();
    assert!(plan.can_apply(), "{:?}", plan.skipped());
    fs::write(p.join("rules.txt"), "manual edit").unwrap();
    assert!(f.repo.apply_conflict_preview(plan).result.is_err());
    assert_eq!(original, git(p, &["ls-files", "-u"]));
    assert_eq!(
        fs::read_to_string(p.join("rules.txt")).unwrap(),
        "manual edit"
    );
}

#[test]
fn pointer_cannot_be_replaced_by_an_unverified_blob() {
    let pointers = ["1", "2", "3"].map(|s| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize 2\n",
            s.repeat(64)
        )
        .into_bytes()
    });
    let f = conflicting(&[("object.bytes", pointers)]);
    let before = git(f.repo.path(), &["ls-files", "-u"]);
    let model = Fake(|s: &str| {
        let q: Value = serde_json::from_str(s).unwrap();
        assert!(
            q["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["lfsPointer"] == true)
        );
        json!({"verify":"assert candidate\nverified=True","details":[fields()]}).to_string()
    });
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert_eq!(plan.skipped()[0].1, i18n::ui().ai_lfs_manual);
    assert!(!plan.can_apply());
    assert_eq!(before, git(f.repo.path(), &["ls-files", "-u"]));
}
#[test]
fn absent_side_is_reported_to_the_model_and_can_be_handed_back() {
    let f = fixture();
    let p = f.repo.path();
    git(p, &["switch", "-c", "topic"]);
    change(p, "changed\n");
    git(p, &["switch", "main"]);
    git(p, &["rm", "base"]);
    git(p, &["commit", "-m", "delete"]);
    assert!(
        !Command::new("git")
            .args(["merge", "topic"])
            .current_dir(p)
            .output()
            .unwrap()
            .status
            .success()
    );
    let model = Fake(|s: &str| {
        let q: Value = serde_json::from_str(s).unwrap();
        let snapshots = q["inputs"].as_array().unwrap();
        assert!(!snapshots.iter().any(|v| v["version"] == "left"));
        assert!(snapshots.iter().any(|v| v["version"] == "right"));
        json!({"skip":"confirm deletion"}).to_string()
    });
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert_eq!(plan.skipped()[0].1, "confirm deletion");
    assert_eq!(
        fs::read_to_string(p.join("base")).unwrap().trim(),
        "changed"
    );
}
#[test]
fn all_skipped_never_applies() {
    let f = conflicting(&[("file.bytes", raw())]);
    let before = git(f.repo.path(), &["ls-files", "-u"]);
    let plan = preview(
        &f,
        &Fake(|_: &str| json!({"skip":"unknown"}).to_string()),
        &Cancel::default(),
    )
    .unwrap();
    assert!(!plan.can_apply());
    assert!(f.repo.apply_conflict_preview(plan).result.is_err());
    assert_eq!(before, git(f.repo.path(), &["ls-files", "-u"]));
}

#[test]
fn generated_records_require_the_same_bytes_and_an_independent_source() {
    let f = conflicting(&[("game.pack", raw())]);
    let p = f.repo.path();
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("checker.rs");
    let exe = tmp.path().join("checker.exe");
    fs::write(
        &src,
        r#"
    use std::{fs,process};
    fn main() {
        let bytes=fs::read("game.pack").unwrap();
        let mut expected=vec![0u8];
        let Ok(source)=fs::read_to_string("values.txt") else { process::exit(4) };
        for s in source.split(',') {expected.push(s.parse().unwrap())}
        match &*fs::read_to_string("mode.txt").unwrap() {
            "nonzero"=>process::exit(9),
            "half"=>{fs::write("game.pack",&expected[..1]).unwrap(); return;}
            "no-output"=>(),
            _=>fs::write("game.pack",&expected).unwrap(),
        }
        if bytes!=expected {process::exit(3)}
    }"#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .current_dir(tmp.path())
            .arg(&src)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap()
            .success()
    );
    let checks = repo_session::Verification {
        isolated: true,
        checker: Some(exe),
        unity: None,
    };
    let c = Cancel::default();
    let model = Fake(|s: &str| {
        let q: Value = serde_json::from_str(s).unwrap();
        if q["candidateBytes"]==0 {json!({"python":"result=bytes([0,7,9])"})}
        else {json!({"verify":"assert candidate==bytes([0,7,9])\nprint('7, 9')\nverified=True","details":[record("records","record 7 added","record 9 added","retain 7 and 9","each ID occurs once")]})}.to_string()
    });
    for (mode, values) in [
        ("missing", None),
        ("nonzero", Some("7,9")),
        ("half", Some("7,9")),
        ("no-output", Some("8,9")),
        ("success", Some("7,9")),
    ] {
        if let Some(s) = values {
            fs::write(p.join("values.txt"), s).unwrap();
            git(p, &["add", "values.txt"]);
        }
        fs::write(p.join("mode.txt"), mode).unwrap();
        git(p, &["add", "mode.txt"]);
        let before = git(p, &["ls-files", "-s"]);
        let res = f.repo.preview_conflicts(
            &f.repo.status(&c).unwrap(),
            None,
            PreviewOptions {
                access: Default::default(),
                model: &model,
                checks: &checks,
                cancel: &c,
                observer: &|_| {},
            },
        );
        assert_eq!(git(p, &["ls-files", "-s"]), before);
        assert_eq!(fs::read(p.join("game.pack")).unwrap(), raw()[2]);
        if mode == "success" {
            f.repo.apply_conflict_preview(res.unwrap()).result.unwrap();
            assert_eq!(fs::read(p.join("game.pack")).unwrap(), [0, 7, 9]);
        } else {
            assert!(res.is_err(), "{mode}")
        }
    }
}

#[test]
fn generic_and_duplicate_binary_notes_cannot_approve_verified_bytes() {
    let f = conflicting(&[("opaque.bin", raw())]);
    let state = || {
        let p = f.repo.path();
        (
            git(p, &["ls-files", "-s"]),
            fs::read(p.join("opaque.bin")).unwrap(),
            fs::read(p.join(".git/MERGE_MSG")).unwrap(),
        )
    };
    let before = state();
    let model = Fake(|s: &str| {
        let req: Value = serde_json::from_str(s).unwrap();
        let history = req["history"].as_array().unwrap();
        let verify = "assert candidate==bytes([0,255,49,49])\nprint('checked')\nverified=True";
        match history.len(){
            0=>json!({"python":"result=bytes([0,255,49,49])"}),
            1=>json!({"verify":verify,"details":[record("flags","first bit set","second bit set","合并双方改动","two separate bits")]}),
            2=>{assert!(history[1]["error"].is_string());json!({"verify":verify,"details":[fields(),fields()]})},
            _=>panic!("unexpected second correction")
        }.to_string()
    });
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert!(!plan.can_apply());
    assert_eq!(plan.skipped()[0].1, i18n::ui().incomplete_decision);
    assert_eq!(state(), before);
}

#[test]
fn weak_verification_and_invented_tool_results_are_not_accepted() {
    let f = conflicting(&[("unproven.bin", raw())]);
    let model = Fake(|s: &str| {
        let req: Value = serde_json::from_str(s).unwrap();
        match req["history"].as_array().unwrap().len(){
            0=>json!({"python":"result=b'bad'","report":"invented"}),
            1=>{assert_eq!(req["candidateBytes"],0);json!({"python":"result=left"})}
            2=>json!({"verify":"assert len(candidate)==4\nprint('four')\nverified=True","details":[fields()]}),
            _=>{assert!(req["history"][2]["error"].is_string());json!({"skip":"cannot validate"})}
        }.to_string()
    });
    let result = preview(&f, &model, &Cancel::default()).unwrap();
    assert!(!result.can_apply());
    assert_eq!(result.skipped()[0].1, "cannot validate");
}

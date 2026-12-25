//! Synthetic, local Git fixtures for mixed native and text-only fallback resolutions.
use super::*;
use serde_json::json;
use std::io::{Cursor, Write};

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
// Minimal OOXML with an actual style and formula. No external spreadsheet runtime.
fn workbook(a: u8, b: u8, x: u8) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let sheet = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" s="1"><v>{a}</v></c><c r="B1"><v>{b}</v></c><c r="C1"><v>{x}</v></c><c r="D1"><f>A1+B1</f></c></row></sheetData></worksheet>"#
    );
    for (name, contents) in [
        (
            "[Content_Types].xml",
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
        ),
        (
            "xl/styles.xml",
            r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="1"><font/></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills><borders count="1"><border/></borders><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="2" applyNumberFormat="1"/></cellXfs></styleSheet>"#,
        ),
        ("xl/worksheets/sheet1.xml", sheet.as_str()),
    ] {
        archive
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(contents.as_bytes()).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[test]
fn mixed_discard_apply_and_manual_finish() {
    let books = [workbook(1, 2, 3), workbook(1, 3, 3), workbook(3, 2, 3)];
    let f = conflicting(&[("a.bytes", raw()), ("b.txt", text()), ("c.xlsx", books)]);
    let p = f.repo.path();
    let before = git(p, &["ls-files", "-s"]);
    let pending = git(p, &["ls-files", "-u", "--", "a.bytes", "c.xlsx"]);
    let sheet = fs::read(p.join("c.xlsx")).unwrap();
    let model = Fake(|s: &str| {
        assert!(!s.contains("a.bytes") && !s.contains("c.xlsx"));
        answer("kept both")
    });
    let c = Cancel::default();
    let plan = preview(&f, &model, &c).unwrap();
    assert_eq!(plan.skipped().len(), 2);
    assert!(
        plan.skipped()
            .iter()
            .all(|(_, why)| why == i18n::ui().fallback_text_only)
    );
    assert_eq!(plan.files().count(), 1);
    drop(plan);
    assert_eq!(git(p, &["ls-files", "-s"]), before);
    let plan = preview(&f, &model, &c).unwrap();
    assert!(!plan.uses_recovery_setting() && !plan.needs_recovery(true));
    let report = f
        .repo
        .apply_conflict_preview_with_recovery(plan, "", true, |_, _| Ok(()));
    report.result.unwrap();
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    assert_eq!(fs::read(p.join("a.bytes")).unwrap(), raw()[2]);
    assert_eq!(fs::read(p.join("c.xlsx")).unwrap(), sheet);
    assert_eq!(git(p, &["ls-files", "-u"]), pending);
    assert_eq!(git(p, &["show", ":b.txt"]), "kept both");
    assert_eq!(report.draft.len(), 1);
    git(p, &["add", "--", "a.bytes", "c.xlsx"]);
    git(p, &["commit", "--no-edit"]);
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
    let model = Fake(|_: &str| panic!("LFS pointer sent to text service"));
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert_eq!(plan.skipped()[0].1, i18n::ui().ai_lfs_manual);
    assert!(!plan.can_apply());
    assert_eq!(before, git(f.repo.path(), &["ls-files", "-u"]));
}
#[test]
fn absent_side_is_left_for_the_agent_or_user() {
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
    let model = Fake(|_: &str| panic!("modify/delete sent to text service"));
    let plan = preview(&f, &model, &Cancel::default()).unwrap();
    assert!(!plan.can_apply());
    assert_eq!(plan.skipped().len(), 1);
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
        &Fake(|_: &str| panic!("binary sent to text service")),
        &Cancel::default(),
    )
    .unwrap();
    assert!(!plan.can_apply());
    assert!(
        f.repo
            .apply_conflict_preview_with_recovery(plan, "", true, |_, _| Ok(()))
            .result
            .is_err()
    );
    assert!(f.repo.recovery_groups().unwrap().is_empty());
    assert_eq!(before, git(f.repo.path(), &["ls-files", "-u"]));
}

#[test]
fn native_agent_keeps_insufficiently_documented_conflicts_unmerged() {
    let two = ["base", "right", "left"].map(|s| {
        format!("{s} width\none\ntwo\nthree\nfour\nfive\nsix\nseven\n{s} limit\n").into_bytes()
    });
    let f = conflicting(&[
        ("ok", two.clone()),
        ("missing", two),
        ("generic", text()),
        ("duplicate", text()),
        ("same", text()),
    ]);
    let p = f.repo.path();
    let pending = || {
        git(
            p,
            &[
                "ls-files",
                "-u",
                "--",
                "missing",
                "generic",
                "duplicate",
                "same",
            ],
        )
    };
    let before = pending();
    let temp = tempfile::tempdir().unwrap();
    let c = Cancel::default();
    let first = decision("保留宽度 1280 和高度 900");
    let second = decision("将最小值设为 15");
    let plan = f
        .repo
        .preview_native(
            &f.repo.status(&c).unwrap(),
            None,
            repo_session::NativePreviewOptions {
                workspace: &temp.path().join("agent"),
                cancel: &c,
                observer: &|_| {},
                access: Default::default(),
                checks: &Default::default(),
                resume: false,
            },
            |dir| {
                for path in ["ok", "missing", "generic", "duplicate", "same"] {
                    fs::write(dir.join(path), "joined\n")?;
                    git(dir, &["add", path]);
                }
                let report = json!({"files":[
                    {"round":2,"path":"same","points":[first]},
                    {"round":1,"path":"dir/same","points":[first]},
                    {"round":1,"path":"duplicate","points":[first]},
                    {"round":1,"path":"duplicate","points":[second]},
                    {"round":1,"path":"generic","points":[decision("合并双方改动")]},
                    {"round":1,"path":"missing","points":[first]},
                    {"round":1,"path":"ok","points":[first,second]}
                ]});
                Ok(format!("Checking ok\nGITFLUX_REPORT\n{report}"))
            },
        )
        .unwrap();
    assert_eq!(plan.skipped().len(), 4);
    let files = plan.files().collect::<Vec<_>>();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].2, "ok");
    assert!(files[0].4.starts_with("#1 ") && files[0].4.contains("\n#2 "));
    let report = f.repo.apply_conflict_preview(plan);
    report.result.unwrap();
    assert_eq!(report.draft.len(), 2);
    assert_eq!(pending(), before);
    assert_eq!(git(p, &["show", ":ok"]), "joined");
    let message = fs::read_to_string(p.join(".git/MERGE_MSG")).unwrap();
    for line in report.draft {
        assert!(line.starts_with("- ok") && message.contains(&line));
    }
}

#[test]
fn native_agent_mixed_sheet_binary_partial_add_and_delete() {
    let make = workbook;
    let f = conflicting(&[
        (
            "game.xlsx",
            [make(10, 20, 1), make(10, 21, 2), make(11, 20, 3)],
        ),
        ("export.bytes", raw()),
        ("unknown.bytes", raw()),
        ("keep.txt", text()),
        ("obsolete.txt", text()),
    ]);
    let p = f.repo.path();
    fs::write(p.join("personal.txt"), "private").unwrap();
    let before = git(p, &["ls-files", "-s"]);
    let remaining = git(p, &["ls-files", "-u", "--", "unknown.bytes"]);
    let output = make(11, 21, 3);
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("agent");
    let c = Cancel::default();
    let plan=f.repo.preview_native(&f.repo.status(&c).unwrap(),None,repo_session::NativePreviewOptions{
        workspace:&workspace,cancel:&c,observer:&|_|{},access:Default::default(),checks:&Default::default(),resume:false
    },|dir|{
        assert!(!dir.join("personal.txt").exists());
        assert_eq!(git(dir,&["ls-files","-s"]),before);
        fs::write(dir.join("game.xlsx"),&output)?;
        fs::write(dir.join("export.bytes"),[0,11,21,3])?;
        fs::write(dir.join("keep.txt"),"both\n")?;
        fs::remove_file(dir.join("obsolete.txt"))?;
        fs::create_dir(dir.join("derived"))?;
        fs::write(dir.join("derived/new.txt"),"11,21,3\n")?;
        git(dir,&["add","--","game.xlsx","keep.txt","export.bytes","derived/new.txt","obsolete.txt"]);
        Ok(json!({"files":[
            {"round":1,"path":"game.xlsx","points":[decision("A1 from left"),decision("B1 from right"),decision("C1 keep larger limit 3")]},
            {"round":1,"path":"export.bytes","points":[decision("encoded sheet values")]},
            {"round":1,"path":"keep.txt","points":[decision("joined both")]},
            {"round":1,"path":"obsolete.txt","points":[decision("removed unused copy")]},
            {"round":1,"path":"derived/new.txt","note":"updated list"},
            {"round":1,"path":"unknown.bytes","note":"no schema"}
        ]}).to_string())
    }).unwrap();
    assert_eq!(git(p, &["ls-files", "-s"]), before);
    assert_eq!(plan.skipped().len(), 1);
    assert!(plan.skipped()[0].1.contains("no schema"));
    assert_eq!(plan.files().count(), 5);
    let report = f.repo.apply_conflict_preview(plan);
    report.result.unwrap();
    assert!(report.draft.iter().any(|l| l.contains("larger limit 3")));
    assert_eq!(remaining, git(p, &["ls-files", "-u"]));
    assert!(!p.join("obsolete.txt").exists());
    assert_eq!(fs::read(p.join("derived/new.txt")).unwrap(), b"11,21,3\n");
    assert_eq!(fs::read(p.join("personal.txt")).unwrap(), b"private");
    let file = fs::read(p.join("game.xlsx")).unwrap();
    let export = fs::read(p.join("export.bytes")).unwrap();
    // The accepted workbook, including its formula and number format, must be byte-exact.
    assert_eq!(file, output);
    assert_eq!(export, [0, 11, 21, 3]);
}

#[test]
fn native_agent_resume_preserves_progress_and_stops_on_user_edits() {
    let f = conflicting(&[("choose.txt", text())]);
    let p = f.repo.path();
    let before = git(p, &["ls-files", "-s"]);
    let temp = tempfile::tempdir().unwrap();
    let workspace = temp.path().join("agent");
    let c = Cancel::default();
    let checks = Default::default();
    let opts = |resume| repo_session::NativePreviewOptions {
        workspace: &workspace,
        access: Default::default(),
        cancel: &c,
        observer: &|_| {},
        checks: &checks,
        resume,
    };
    let status = f.repo.status(&c).unwrap();
    let interrupted = f.repo.preview_native(&status, None, opts(false), |dir| {
        fs::write(dir.join("choose.txt"), "both\n")?;
        git(dir, &["add", "choose.txt"]);
        anyhow::bail!("offline")
    });
    assert!(interrupted.is_err());
    assert_eq!(git(p, &["ls-files", "-s"]), before);
    let plan = f
        .repo
        .preview_native(&status, None, opts(true), |dir| {
            assert_eq!(git(dir, &["show", ":choose.txt"]), "both");
            Ok(native_report("choose.txt", &["preserve both"]))
        })
        .unwrap();
    fs::write(p.join("choose.txt"), "my edit\n").unwrap();
    assert!(f.repo.apply_conflict_preview(plan).result.is_err());
    assert_eq!(git(p, &["ls-files", "-s"]), before);
    assert_eq!(fs::read(p.join("choose.txt")).unwrap(), b"my edit\n");
}

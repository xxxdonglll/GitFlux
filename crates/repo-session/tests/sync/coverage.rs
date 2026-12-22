use super::*;
use ai_core::rules::{Action, CommitRules, Rule};
use std::io::{Cursor, Write};

fn workbook(name: &str, values: &[&str]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let mut put = |path: &str, s: &str| {
        zip.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(s.as_bytes()).unwrap();
    };
    put(
        "xl/workbook.xml",
        &format!(
            r#"<workbook xmlns:r="rel"><sheets><sheet name="{name}" r:id="part"/></sheets></workbook>"#
        ),
    );
    put(
        "xl/_rels/workbook.xml.rels",
        r#"<Relationships><Relationship Id="part" Target="/xl/worksheets/game.xml"/></Relationships>"#,
    );
    let mut cells = String::new();
    for (i, value) in values.iter().enumerate() {
        let r = i + 1;
        cells +=
            &format!(r#"<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>{value}</t></is></c></row>"#);
    }
    put(
        "xl/worksheets/game.xml",
        &format!(r#"<worksheet><sheetData>{cells}</sheetData></worksheet>"#),
    );
    zip.finish().unwrap().into_inner()
}

#[test]
fn preview_matches_actual_rename_and_staged_workbook_not_disk() {
    let f = fixture();
    let p = f.repo.path();
    let table = p.join("Partner.xlsx");
    fs::write(&table, workbook("Config", &["SECRET-A", "SECRET-B"])).unwrap();
    fs::write(p.join("old name.cs"), "void Test() {}").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "initial"]);
    fs::write(&table, workbook("Config", &["SECRET-A", "SECRET-C"])).unwrap();
    git(p, &["mv", "old name.cs", "界面 名称.cs"]);
    git(p, &["add", "Partner.xlsx"]);
    fs::write(&table, workbook("Unstaged", &["SECRET-X"])).unwrap();
    let c = Cancel::default();
    let status = f.repo.status(&c).unwrap();
    for amend in [false, true] {
        let rules = CommitRules::default();
        let plan = f.repo.prepare_message(&status, amend, &rules, &c).unwrap();
        let out = f
            .repo
            .generate_with_rules(
                &status,
                amend,
                &rules,
                &Fake(|data: &str| {
                    assert!(!data.contains("SECRET") && !data.contains("Unstaged"));
                    assert!(
                        data.contains("Config")
                            && data.contains(if amend {
                                "changed cells=2"
                            } else {
                                "changed cells=1"
                            }),
                        "{data}"
                    );
                    subject()
                }),
                &c,
            )
            .unwrap();
        assert_eq!(plan.report, out.report);
        assert_eq!(out.report.len(), 2);
        assert!(out.report.iter().any(|d| d.path
            == if amend {
                "界面 名称.cs"
            } else {
                "old name.cs → 界面 名称.cs"
            }));
    }
}

#[test]
fn excluded_code_still_reaches_conflict_solver() {
    let f = fixture();
    let p = f.repo.path();
    let c = Cancel::default();
    let path = "Generated/Logic.cs";
    fs::create_dir(p.join("Generated")).unwrap();
    fs::write(p.join(path), "original\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "base"]);
    git(p, &["switch", "-c", "topic"]);
    fs::write(p.join(path), "topic change\n").unwrap();
    git(p, &["commit", "-am", "topic"]);
    git(p, &["switch", "main"]);
    fs::write(p.join(path), "CancellationToken token = default;\n").unwrap();
    fs::write(p.join("base"), "another edit").unwrap();
    git(p, &["add", "."]);
    let rules = CommitRules {
        rules: vec![Rule {
            enabled: true,
            content: false,
            pattern: "Generated/**".into(),
            action: Action::Exclude,
        }],
        ..Default::default()
    };
    let out = f
        .repo
        .generate_with_rules(
            &f.repo.status(&c).unwrap(),
            false,
            &rules,
            &Fake(|data: &str| {
                assert!(!data.contains("Generated") && !data.contains("CancellationToken"));
                subject()
            }),
            &c,
        )
        .unwrap();
    assert!(
        out.report
            .iter()
            .any(|d| d.path == path && d.coverage == ai::Coverage::Skipped)
    );
    git(p, &["commit", "-m", "main"]);
    assert!(
        !Command::new("git")
            .current_dir(p)
            .args(["merge", "topic"])
            .env("GIT_EDITOR", "true")
            .output()
            .unwrap()
            .status
            .success()
    );
    let status = f.repo.status(&c).unwrap();
    let report = f.repo.solve_conflicts(
        &status,
        None,
        &Fake(|data: &str| {
            for expected in [path, "original", "topic change", "CancellationToken"] {
                assert!(data.contains(expected))
            }
            answer("both")
        }),
        &c,
        |_| {},
        &Default::default(),
    );
    report.result.unwrap();
    assert_eq!(git(p, &["show", &format!(":{path}")]), "both");
}

#[test]
fn full_mode_streams_large_index_and_hierarchically_summarizes() {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    struct Reader {
        sent: AtomicUsize,
        reductions: AtomicUsize,
    }
    impl ModelProvider for Reader {
        fn generate(&self, req: Request<'_>, _: &Stop<'_>) -> anyhow::Result<Response> {
            assert!(req.data.len() <= 48_000);
            assert!(!req.data.contains("unstaged-only"));
            let t = i18n::output_language().catalog();
            let json = if req.instruction == t.ai_output_draft {
                assert!(req.data.contains("evidence"));
                subject()
            } else {
                if req.data.contains("[file id=") {
                    self.sent
                        .fetch_add(req.data.bytes().filter(|&c| c == b'Q').count(), Relaxed);
                } else {
                    self.reductions.fetch_add(1, Relaxed);
                }
                serde_json::json!({"notes":"evidence ".repeat(15),"done":true}).to_string()
            };
            Ok(Response { json, tokens: None })
        }
    }
    let f = fixture();
    let path = f.repo.path().join("Large.unity");
    let size = 32 * 1024 * 1024 + 10000;
    fs::write(&path, vec![b'Q'; size]).unwrap();
    git(f.repo.path(), &["add", "Large.unity"]);
    fs::write(&path, "unstaged-only").unwrap();
    let c = Cancel::default();
    let status = f.repo.status(&c).unwrap();
    let reader = Reader {
        sent: AtomicUsize::new(0),
        reductions: AtomicUsize::new(0),
    };
    let config = CommitRules {
        full_analysis: true,
        capacity_kb: 1,
        ..Default::default()
    };
    let result = f
        .repo
        .generate_with_rules(&status, false, &config, &reader, &c)
        .unwrap();
    assert_eq!(reader.sent.load(Relaxed), size);
    assert!(reader.reductions.load(Relaxed) > 1);
    assert!(result.requests > 16 && result.tokens.is_none());
    assert_eq!(result.report[0].coverage, ai::Coverage::Full);
}

#[test]
fn user_rules_alone_control_staged_and_background_code_in_both_modes() {
    let f = fixture();
    let p = f.repo.path();
    for (path, text) in [
        ("lookup.key", "var caller = pair.Key; // caller-context\n"),
        ("before.cs", "old-value\n"),
        ("removed.cs", "manual-block\n"),
    ] {
        fs::write(p.join(path), text).unwrap();
    }
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "setup"]);
    git(p, &["mv", "before.cs", "after.cs"]);
    for (path, text) in [
        ("PlayerDataModule.cs", "var player = pair.Key;\n"),
        ("Com_PartnerDetail.cs", "partner.Set(pair.Key);\n"),
        ("sample.key", "var sample = pair.Key; // staged-key\n"),
        ("removed.cs", "var other = pair.Key; // removed-context\n"),
        ("Generated.g.cs", "// <auto-generated>\nvar value = 1;\n"),
    ] {
        fs::write(p.join(path), text).unwrap();
    }
    git(p, &["add", "-A"]);
    let c = Cancel::default();
    let target = f.repo.status(&c).unwrap();
    for full_analysis in [false, true] {
        for (pattern, content, enabled, skipped) in [
            ("", false, false, 0),
            ("*.key", false, true, 1),
            (r"\.Key\b", true, true, 4),
            (r"\.Key\b", true, false, 0),
            ("manual-block", true, true, 1),
            ("before.cs", false, true, 1),
        ] {
            let mut rules = CommitRules {
                full_analysis,
                ..Default::default()
            };
            if !pattern.is_empty() {
                rules.rules.push(Rule {
                    pattern: pattern.into(),
                    content,
                    enabled,
                    action: Action::Exclude,
                });
            }
            let planned = f.repo.prepare_message(&target, false, &rules, &c).unwrap();
            let report = planned.report.clone();
            assert_eq!(report.len(), 6);
            assert_eq!(
                report
                    .iter()
                    .filter(|d| d.coverage == ai::Coverage::Skipped)
                    .count(),
                skipped
            );
            for d in &report {
                assert_eq!(d.rule, (d.coverage == ai::Coverage::Skipped).then_some(1));
            }
            let mut job = ai::Analysis::new(planned).unwrap();
            let calls = Mutex::new(0);
            let model = Fake(|s: &str| {
                let mut n = calls.lock().unwrap();
                *n += 1;
                let blocked = enabled && content && pattern.contains("Key");
                assert_eq!(s.contains("PlayerDataModule.cs"), !blocked);
                assert_eq!(s.contains("Com_PartnerDetail.cs"), !blocked);
                assert_eq!(s.contains("staged-key"), !blocked && pattern != "*.key");
                assert_eq!(
                    s.contains("removed-context"),
                    !blocked && pattern != "manual-block"
                );
                assert!(!s.contains("after.cs") || pattern != "before.cs");
                if *n == 1 {
                    // Search by stem so the echoed query cannot be confused
                    // with a file path disclosed by the lookup.
                    let key = if pattern == "before.cs" {
                        "after"
                    } else {
                        "pair.Key"
                    };
                    return serde_json::json!({"repository":key}).to_string();
                }
                assert_eq!(
                    s.contains("caller-context"),
                    !blocked && !matches!(pattern, "*.key" | "before.cs")
                );
                assert!(!s.contains("old-value"));
                serde_json::json!({"title":"Update pair.Key","body":"Verify item.Key"}).to_string()
            });
            let result = f
                .repo
                .analyze_message(&mut job, ai_core::RepoAccess::Git, &model, &c, &mut |_| {})
                .unwrap();
            assert_eq!(result.report, report);
            assert_eq!(result.requests, 2);
        }
    }
}

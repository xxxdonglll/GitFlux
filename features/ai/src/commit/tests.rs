use super::*;
use ai_core::{Request, Response, rules::Rule};
use std::{
    io::{Cursor, Write},
    sync::Mutex,
};

#[derive(Default)]
struct Mock(Mutex<Vec<String>>);
impl ModelProvider for Mock {
    fn generate(&self, req: Request<'_>, _: &Stop<'_>) -> Result<Response> {
        self.0.lock().unwrap().push(req.data.into());
        Ok(Response {
            json: r#"{"title":"Title","body":"Body"}"#.into(),
            tokens: None,
        })
    }
}

pub(super) fn patch(path: &str, body: &str) -> String {
    format!("diff --git a/{path} b/{path}\n@@ -1 +1 @@\n{body}\n")
}
pub(super) fn rule(pattern: &str, content: bool) -> Rule {
    Rule {
        pattern: pattern.into(),
        content,
        enabled: true,
        action: Action::Exclude,
    }
}
pub(super) fn analyze(patch: &str, rules: &CommitRules) -> Prepared {
    prepare(patch.as_bytes(), rules, |_| None, &|| false).unwrap()
}
#[test]
fn code_wins_over_assets_and_every_item_is_accounted_for() {
    let mut changes = String::new();
    for n in 0..57 {
        changes += &patch(&format!("a{n}.meta"), &"+metadata value\n".repeat(1000));
    }
    changes += &patch(
        "Panel.prefab",
        &format!("+  m_Name: Panel\n{}", "+padding\n".repeat(30000)),
    );
    changes += &patch(
        "PartnerSystem.cs",
        "+CancellationToken token = default;\n+delay = 120000;\n+class Partner {}",
    );
    changes += &patch(
        "Panel_Partner.cs",
        &format!("+{}\n+public void Open()", "x".repeat(CHUNK)),
    );
    changes += &patch("LogicCmdCoreSet.cs", "+class LogicCmdCoreSet {}");
    changes += &patch("private.cs", "-password=private-fixture\n+safe");
    changes += &patch("image.png", "+not-a-real-image");
    let plan = analyze(
        &changes,
        &CommitRules {
            rules: vec![
                Rule {
                    action: Action::Stats,
                    ..rule("*.meta", false)
                },
                Rule {
                    action: Action::Compact,
                    ..rule("*.prefab", false)
                },
                rule("password=", true),
            ],
            ..Default::default()
        },
    );
    assert_eq!(plan.report.len(), 63);
    let coverage = |path| {
        plan.report
            .iter()
            .find(|d| d.path == path)
            .unwrap()
            .coverage
    };
    assert_eq!(coverage("PartnerSystem.cs"), Coverage::Full);
    assert_eq!(coverage("LogicCmdCoreSet.cs"), Coverage::Full);
    assert_eq!(coverage("Panel_Partner.cs"), Coverage::Partial);
    assert_eq!(coverage("Panel.prefab"), Coverage::Partial);
    assert_eq!(coverage("image.png"), Coverage::Summary);
    assert_eq!(coverage("private.cs"), Coverage::Skipped);
    let all = plan.pieces.concat();
    for expected in [
        "+delay = 120000;",
        "public void Open()",
        "m_Name: Panel",
        "image.png",
        "a56.meta",
        "class LogicCmdCoreSet",
    ] {
        assert!(all.contains(expected), "{expected}");
    }
    for forbidden in [
        "private-fixture",
        "private.cs",
        "metadata value",
        "not-a-real-image",
    ] {
        assert!(!all.contains(forbidden));
    }
}
#[test]
fn exclusion_precedes_compaction_and_screens_both_names_context_and_all_batches() {
    let mut rules = CommitRules::default();
    rules.rules.push(rule("Generated/**", false));
    rules.rules.push(rule("internal-[0-9]+", true));
    rules.rules.push(Rule {
        action: Action::Compact,
        ..rule("**/Generated/**", false)
    });
    let mut changes = patch("Generated/deep/Hidden.cs", "+not-for-model");
    changes += &patch("Hidden.cs", " internal-789\n+business");
    changes +=
        "diff --git a/Generated/old.cs b/new.cs\nrename from Generated/old.cs\nrename to new.cs\n";
    let model = Mock::default();
    let empty = analyze(&changes, &rules);
    assert!(
        empty
            .report
            .iter()
            .all(|d| d.coverage == Coverage::Skipped && !d.reason.contains("789"))
    );
    assert!(empty.generate(&model, &|| false).is_err());
    assert!(model.0.lock().unwrap().is_empty());
    changes += &patch("Last.cs", &"+allowed\n".repeat(18000));
    let plan = analyze(&changes, &rules);
    assert_eq!(plan.report.len(), 4);
    assert!(
        plan.report
            .iter()
            .any(|d| d.path == "Generated/old.cs → new.cs" && d.rule == Some(1))
    );
    plan.generate(&model, &|| false).unwrap();
    let calls = model.0.lock().unwrap();
    assert!(calls.len() >= 3);
    for req in calls.iter() {
        assert!(
            req.len() <= CHUNK
                && !req.contains("Hidden")
                && !req.contains("Generated")
                && !req.contains("internal-")
                && !req.contains("new.cs")
        );
    }
    assert!(calls.last().unwrap().contains("Title"));
    rules.rules[0].enabled = false;
    assert_eq!(
        analyze(&patch("Generated/Test.cs", "+public class Test"), &rules).report[0].coverage,
        Coverage::Partial
    );
    rules.rules.push(rule("(", true));
    assert!(validate_rules(&rules).is_err());
    rules.rules.last_mut().unwrap().enabled = false;
    validate_rules(&rules).unwrap();
    for capacity_kb in [0, 769] {
        assert!(
            validate_rules(&CommitRules {
                capacity_kb,
                ..Default::default()
            })
            .is_err()
        )
    }
}
#[test]
fn balance_overrides_later_compaction_but_never_exclusions() {
    let mut rules = CommitRules::default();
    rules.rules.push(Rule {
        action: Action::Compact,
        ..rule("*.prefab", false)
    });
    rules.rules.insert(
        0,
        Rule {
            action: Action::Balance,
            ..rule("UI/*.prefab", false)
        },
    );
    let diff = patch("UI/Panel.prefab", "+m_Name: Panel");
    assert_eq!(analyze(&diff, &rules).report[0].coverage, Coverage::Full);
    rules.rules.push(rule("**/Panel.prefab", false));
    assert!(analyze(&diff, &rules).pieces.is_empty());
}
#[test]
fn no_presets_for_credentials_generated_sources_or_unity_assets() {
    let mut input = String::new();
    for path in [
        "Generated/Data.g.cs",
        "Assets/Panel.unity",
        "Game.prefab",
        "Pair.Designer.cs",
        "Game.cs.meta",
        "archive.key",
        ".env",
        "credentials.json",
        "notes.txt",
    ] {
        input += &patch(
            path,
            "+// <auto-generated>\n+var v = pair.Key;\n+token=example",
        );
    }
    for full_analysis in [false, true] {
        let prepared = analyze(
            &input,
            &CommitRules {
                full_analysis,
                ..Default::default()
            },
        );
        assert!(
            prepared
                .report
                .iter()
                .all(|d| d.rule.is_none() && d.coverage == Coverage::Full)
        );
        let model = Mock::default();
        prepared.generate(&model, &|| false).unwrap();
        let data = model.0.lock().unwrap().concat();
        assert_eq!(data.matches("pair.Key").count(), 9);
        assert_eq!(data.matches("token=example").count(), 9);
    }
}

#[test]
fn preview_distinguishes_long_lines_from_total_size_and_segment_limits() {
    let t = i18n::ui();
    let rules = CommitRules::default();
    let why = |body: &str, rules: &CommitRules| {
        analyze(&patch("Main.java", body), rules).report[0]
            .reason
            .clone()
    };
    let line = format!("+{}\n+short", "x".repeat(PIECE));
    assert_eq!(why(&line, &rules), t.ai_line_overflow);
    assert_eq!(why(&"+abc\n".repeat(80_000), &rules), t.ai_overflow);
    let large = CommitRules {
        capacity_kb: 768,
        ..Default::default()
    };
    assert_eq!(why(&"+abc\n".repeat(140_000), &large), t.ai_piece_overflow);
}

#[test]
fn large_code_keeps_distant_definitions_across_bounded_parts() {
    let text = format!(
        "+public class Early {{\n{}+public void Late() {{}}\n+}}",
        "+  DoWork();\n".repeat(40_000)
    );
    let plan = analyze(&patch("Main.cs", &text), &CommitRules::default());
    assert_eq!(plan.report[0].coverage, Coverage::Partial);
    assert!(plan.pieces.len() > 1 && plan.pieces.len() <= 16);
    assert!(
        plan.pieces
            .iter()
            .all(|s| s.len() <= CHUNK && s.contains("Main.cs"))
    );
    let data = plan.pieces.concat();
    assert!(data.len() <= 384_000 && data.contains("class Early") && data.contains("void Late"));
}
#[test]
fn restricted_budget_has_truthful_downgrades_and_never_sends_a_partial_secret() {
    let mut changes = patch("Last.cs", &"+change\n".repeat(10000));
    changes += &patch(
        "LastSecret.cs",
        &format!("{}+token = \"sensitive\";", "+ok\n".repeat(10000)),
    );
    for n in 0..100 {
        changes += &patch(&format!("{n}.meta"), "+abc");
    }
    let plan = analyze(
        &changes,
        &CommitRules {
            capacity_kb: 1,
            rules: vec![
                rule("token\\s*=", true),
                Rule {
                    action: Action::Stats,
                    ..rule("*.meta", false)
                },
            ],
            ..Default::default()
        },
    );
    let model = Mock::default();
    let mut job = Analysis::new(plan).unwrap();
    let result = job.run(&model, &|| false, &mut |_| {}).unwrap();
    let data = model.0.lock().unwrap().concat();
    assert!(data.contains("Last.cs") && data.contains("+change"));
    assert!(!data.contains("LastSecret.cs"));
    for d in result.report {
        assert_eq!(
            data.contains(&format!("] {}", d.path)),
            d.coverage != Coverage::Skipped,
            "{}",
            d.path
        );
    }
}

fn book(value: &str, filter: bool) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
    let filter = if filter {
        r#"<autoFilter ref="A1:B3"/>"#
    } else {
        ""
    };
    let sheet = format!(
        r#"<worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>SecretField</t></is></c></row>
        <row r="2"><c r="A2" t="inlineStr"><is><t>private-{value}</t></is></c><c r="B2"><f>FORMULA({value})</f><v>999</v></c></row></sheetData>{filter}</worksheet>"#
    );
    for (path, content) in [
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="rel"><sheets><sheet name="Partners" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId1" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        ("xl/sharedStrings.xml", "<sst><si><t>好感度</t></si></sst>"),
        ("xl/worksheets/sheet1.xml", &sheet),
    ] {
        zip.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn workbook_only_sends_checked_names_and_counts_never_formulas_or_unknown_headers() {
    let diff=b":100644 100644 11 22 M\0Config.xlsx\0\0diff --git a/Config.xlsx b/Config.xlsx\nBinary files a/Config.xlsx and b/Config.xlsx differ\n";
    let rules = CommitRules {
        rules: vec![rule("SecretField", true)],
        ..Default::default()
    };
    for filter in [true, false] {
        let plan = prepare(diff, &rules, |id| Some(book(id, filter)), &|| false).unwrap();
        assert_eq!(plan.report[0].coverage, Coverage::Summary);
        let model = Mock::default();
        plan.generate(&model, &|| false).unwrap();
        let all = model.0.lock().unwrap().concat();
        assert!(all.contains("Partners") && all.contains("changed cells=2"));
        assert_eq!(all.contains("好感度=1"), filter);
        for forbidden in ["SecretField", "private-", "999", "FORMULA", "11", "22"] {
            assert!(!all.contains(forbidden))
        }
    }
    let counts = CommitRules {
        rules: vec![Rule {
            action: Action::Stats,
            ..rule("*.xlsx", false)
        }],
        ..Default::default()
    };
    let data = prepare(diff, &counts, |id| Some(book(id, true)), &|| false)
        .unwrap()
        .pieces
        .concat();
    assert!(
        data.contains("changed cells=2") && !data.contains("Partners") && !data.contains("好感度")
    );
    for bytes in [
        b"version https://git-lfs.github.com/spec/v1".as_slice(),
        b"bad",
        b"PKbad",
    ] {
        let plan = prepare(diff, &rules, |_| Some(bytes.into()), &|| false).unwrap();
        assert_eq!(plan.report[0].reason, i18n::ui().ai_excel_error);
        assert_eq!(plan.pieces.concat(), "[file] [modified] Config.xlsx\n");
    }
    let rules = CommitRules {
        rules: vec![rule("*.xlsx", false)],
        ..Default::default()
    };
    let plan = prepare(diff, &rules, |_| panic!("excluded workbook"), &|| false).unwrap();
    assert!(plan.pieces.is_empty());
}

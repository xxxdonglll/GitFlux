use super::*;
use crate::commit::tests::{analyze, patch, rule};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Model<F>(F);
impl<F: Fn(Request<'_>) -> Result<Response> + Send + Sync> ModelProvider for Model<F> {
    fn generate(&self, r: Request<'_>, _: &Stop<'_>) -> Result<Response> {
        assert!(r.data.len() <= CHUNK);
        (self.0)(r)
    }
}
fn response(v: serde_json::Value) -> Response {
    Response {
        json: v.to_string(),
        tokens: Some(10),
    }
}
fn draft() -> Response {
    response(json!({"title":"Review","body":""}))
}
fn rules() -> CommitRules {
    CommitRules {
        full_analysis: true,
        capacity_kb: 1,
        ..Default::default()
    }
}
fn inputs() -> String {
    patch("Partner.cs", &"+class Partner {}\n".repeat(1700))
        + &patch("Panel.cs", &"+RefreshPartner();\n".repeat(1500))
        + &patch(
            "Generated/Protocol.g.cs",
            &"+PartnerChanged();\n".repeat(1300),
        )
        + &patch("hidden.cs", "+do-not-send")
        + &patch("secret.txt", "+password=private-data")
}
#[test]
fn agent_follows_symbols_then_full_mode_supplies_missing_evidence() {
    for full in [false, true] {
        let mut config = CommitRules {
            full_analysis: full,
            ..Default::default()
        };
        config.rules.push(rule("hidden.cs", false));
        config.rules.push(rule("password=", true));
        let mut job = Analysis::new(analyze(&inputs(), &config)).unwrap();
        let n = AtomicUsize::new(0);
        let model = Model(|r: Request<'_>| {
            let data = r.data;
            for forbidden in ["hidden.cs", "do-not-send", "secret.txt", "private-data"] {
                assert!(!data.contains(forbidden))
            }
            let answer = match n.fetch_add(1, Relaxed) {
                0 => {
                    assert!(
                        data.contains("Panel.cs")
                            && data.contains("Protocol.g.cs")
                            && !data.contains("RefreshPartner();")
                    );
                    json!({"read":[2]})
                }
                1 => {
                    assert!(data.contains("RefreshPartner();") && !data.contains("class Partner"));
                    json!({"notes":"panel refresh call uses pair.Key","search":"class Partner"})
                }
                2 => {
                    assert!(
                        data.contains("match_part=1")
                            && data.contains("Partner.cs")
                            && data.contains("panel refresh call")
                    );
                    json!({"read":[1]})
                }
                3 => {
                    assert!(data.contains("class Partner") && data.contains("panel refresh call"));
                    json!({"notes":"class definition","done":true})
                }
                4 if full => {
                    assert!(
                        data.contains("+PartnerChanged();") && !data.contains("+class Partner")
                    );
                    json!({"notes":"protocol change"})
                }
                _ => {
                    assert!(
                        data.contains("panel refresh call") && data.contains("class definition")
                    );
                    assert_eq!(data.contains("protocol change"), full);
                    return Ok(draft());
                }
            };
            Ok(response(answer))
        });
        let mut phases = vec![];
        let answer = job
            .run(&model, &|| false, &mut |p| phases.push(p.phase))
            .unwrap();
        assert_eq!(answer.requests, if full { 6 } else { 5 });
        assert_eq!(answer.tokens, Some(answer.requests as u64 * 10));
        assert_eq!(phases.contains(&AnalysisPhase::Filling), full);
        assert_eq!(
            answer.report[2].coverage,
            if full {
                Coverage::Full
            } else {
                Coverage::Listed
            }
        );
        assert!(
            answer.report[3..]
                .iter()
                .all(|d| d.coverage == Coverage::Skipped)
        )
    }
}

#[test]
fn partial_and_overlapping_reads_cannot_double_count_or_finish_early() {
    let text = patch("Scene.unity", &format!("+{}", "临".repeat(49000)));
    let mut job = Analysis::new(analyze(&text, &rules())).unwrap();
    let count = AtomicUsize::new(0);
    let calls = AtomicUsize::new(0);
    let model = Model(|r: Request<'_>| {
        count.fetch_add(r.data.matches('临').count(), Relaxed);
        let n = calls.fetch_add(1, Relaxed);
        if r.instruction == i18n::output_language().catalog().ai_output_draft {
            return Ok(draft());
        }
        Ok(response(match n {
            0 => json!({"notes":"start","part":3,"read":[1,1]}),
            1 => json!({"notes":"end","part":3,"read":[1]}),
            _ => json!({"notes":"fill"}),
        }))
    });
    let mut partial = false;
    let answer = job
        .run(&model, &|| false, &mut |p| {
            for (_, d) in p.changes {
                if d.coverage == Coverage::Partial {
                    partial = true;
                    assert_eq!(p.complete, 0)
                }
            }
            assert!(p.complete <= 1);
        })
        .unwrap();
    assert!(partial);
    assert_eq!(count.load(Relaxed), 49000);
    assert_eq!(answer.report[0].coverage, Coverage::Full);
    assert_eq!(job.remaining, 0)
}

#[test]
fn retry_and_resume_preserve_coverage_and_do_not_replay_successes() {
    for failed in [1, 2] {
        let text = patch("A.prefab", &"+m_Name: Sample\n".repeat(4800));
        let prepared = analyze(&text, &rules());
        assert_eq!(prepared.pieces.len(), 2);
        let mut job = Analysis::new(prepared).unwrap();
        let attempts = AtomicUsize::new(0);
        let model = Model(|r: Request<'_>| {
            let n = attempts.fetch_add(1, Relaxed);
            if n == failed || n == failed + 1 {
                return Err(TemporaryFailure::error("timeout", Some(0)));
            }
            assert_eq!(r.data.contains("diff --git"), n == 0);
            if r.instruction == i18n::output_language().catalog().ai_output_draft {
                assert!(r.data.contains("first change") && r.data.contains("second change"));
                return Ok(draft());
            }
            Ok(response(
                json!({"notes":if n==0{"first change"}else{"second change"},"done":true}),
            ))
        });
        let mut retries = 0;
        assert!(
            job.run(
                &model,
                &|| false,
                &mut |p| if matches!(p.phase, AnalysisPhase::Retry(_)) {
                    retries += 1
                }
            )
            .err()
            .unwrap()
            .is::<TemporaryFailure>()
        );
        assert_eq!(attempts.load(Relaxed), failed + 2);
        assert_eq!(retries, 1);
        assert_eq!(job.complete, failed - 1);
        assert!(
            job.verify(&analyze(&(text.clone() + "+new"), &rules()))
                .is_err()
        );
        job.verify(&analyze(&text, &rules())).unwrap();
        let answer = job.run(&model, &|| false, &mut |_| {}).unwrap();
        assert_eq!(answer.requests, 5);
        assert_eq!(answer.tokens, Some(30));
        assert_eq!(job.complete, 1)
    }
}

#[test]
fn cancellation_while_rate_limited_and_hard_failures_do_not_retry() {
    for temporary in [true, false] {
        let mut job = Analysis::new(analyze(&patch("a.cs", "+code"), &rules())).unwrap();
        let model = Model(|_: Request<'_>| {
            if temporary {
                Err(TemporaryFailure::error("rate", Some(30)))
            } else {
                bail!("quota")
            }
        });
        let stop = std::sync::atomic::AtomicBool::new(false);
        let err = job
            .run(&model, &|| stop.load(Relaxed), &mut |p| {
                if matches!(p.phase, AnalysisPhase::Retry(_)) {
                    stop.store(true, Relaxed)
                }
            })
            .err()
            .unwrap();
        assert_eq!(job.requests, 1);
        assert_eq!(stop.load(Relaxed), temporary);
        assert!(!err.is::<TemporaryFailure>());
    }
}
#[test]
fn arbitrary_paths_and_out_of_range_lookups_are_rejected() {
    for q in [
        json!({"read":[500]}),
        json!({"read":[0]}),
        json!({"read":["../file"]}),
        json!({"search":"bad\nquery"}),
        json!({"read":[1],"part":99}),
    ] {
        let mut job = Analysis::new(analyze(&inputs(), &rules())).unwrap();
        assert!(
            job.run(
                &Model(|_: Request<'_>| Ok(response(q.clone()))),
                &|| false,
                &mut |_| {}
            )
            .is_err()
        );
        assert_eq!(job.requests, 1);
    }
}
#[test]
fn full_mode_honors_explicit_rules_and_covers_default_assets() {
    let mut config = rules();
    config.rules.insert(
        0,
        ai_core::rules::Rule {
            action: Action::Compact,
            ..rule("Keep.prefab", false)
        },
    );
    let changes = patch("Panel.prefab", "+m_Name: P")
        + &patch("Scene.unity", "+m_Name: X")
        + &patch("Generated/Code.g.cs", "+// <auto-generated>")
        + &patch("Keep.prefab", "+m_Name: Y")
        + &patch("Images.png", "+binary-value")
        + &patch("Panel.cs.meta", "+metadata-value");
    let prepared = analyze(&changes, &config);
    let coverage = |name| {
        prepared
            .report
            .iter()
            .find(|d| d.path == name)
            .unwrap()
            .coverage
    };
    for path in ["Panel.prefab", "Scene.unity", "Generated/Code.g.cs"] {
        assert_eq!(coverage(path), Coverage::Full)
    }
    assert_eq!(coverage("Keep.prefab"), Coverage::Partial);
    assert_eq!(coverage("Panel.cs.meta"), Coverage::Full);
    assert_eq!(coverage("Images.png"), Coverage::Summary);
    let answer = prepared
        .generate(
            &Model(|r: Request<'_>| {
                assert!(!r.data.contains("binary-value") && r.data.contains("metadata-value"));
                Ok(draft())
            }),
            &|| false,
        )
        .unwrap();
    assert_eq!(answer.requests, 1)
}

#[test]
fn tiny_balanced_budget_still_sends_code_after_catalog_only_queries() {
    let mut input = patch("First.cs", &"+change\n".repeat(1500));
    for i in 0..120 {
        input += &patch(&format!("data{i}.meta"), "+private metadata");
    }
    let config = CommitRules {
        capacity_kb: 1,
        rules: vec![ai_core::rules::Rule {
            action: Action::Stats,
            ..rule("*.meta", false)
        }],
        ..Default::default()
    };
    let mut job = Analysis::new(analyze(&input, &config)).unwrap();
    let pages = AtomicUsize::new(0);
    let model = Model(|r: Request<'_>| {
        assert!(!r.data.contains("private metadata"));
        if r.data.contains("[catalog") {
            return Ok(response(json!({"page":pages.fetch_add(1,Relaxed)+2})));
        }
        if r.instruction == i18n::output_language().catalog().ai_output_draft {
            assert!(r.data.contains("code seen"));
            return Ok(draft());
        }
        assert!(r.data.contains("First.cs") && r.data.contains("+change"));
        Ok(response(json!({"notes":"code seen","done":true})))
    });
    let answer = job.run(&model, &|| false, &mut |_| {}).unwrap();
    assert!(job.used <= 1000 && answer.requests <= limits::SUMMARY_GROUPS + 1);
    assert_eq!(answer.report[0].coverage, Coverage::Partial);
    assert!(
        answer
            .report
            .iter()
            .all(|d| d.coverage != Coverage::Pending)
    )
}

#[test]
fn catalog_pagination_and_repeated_queries_have_a_bounded_fallback() {
    let mut input = String::new();
    for i in 0..1200 {
        input += &patch(&format!("Code{i}.cs"), "+class Example{}")
    }
    let mut job = Analysis::new(analyze(&input, &rules())).unwrap();
    let count = AtomicUsize::new(0);
    let model = Model(|r: Request<'_>| {
        let n = count.fetch_add(1, Relaxed);
        if n == 0 {
            assert!(r.data.contains("page=1 more=true") && !r.data.contains("Code1199.cs"))
        }
        if n < 4 {
            return Ok(response(json!({"page":2})));
        }
        if r.instruction == i18n::output_language().catalog().ai_output_draft {
            return Ok(draft());
        }
        assert!(r.data.contains("class Example"));
        Ok(response(json!({"notes":"changes"})))
    });
    let answer = job.run(&model, &|| false, &mut |_| {}).unwrap();
    assert!(answer.requests < 15);
    assert!(answer.report.iter().all(|d| d.coverage == Coverage::Full));
}

#[test]
fn invalid_or_missing_evidence_never_creates_a_partial_full_result() {
    let mut job = Analysis::new(analyze(
        &patch("big.cs", &"+logic\n".repeat(15000)),
        &rules(),
    ))
    .unwrap();
    let model = Model(|_: Request<'_>| Ok(response(json!({"done":true,"notes":""}))));
    assert!(job.run(&model, &|| false, &mut |_| {}).is_err());
    assert_eq!(job.complete, 0);
    assert_eq!(job.remaining, job.seen.len());
}

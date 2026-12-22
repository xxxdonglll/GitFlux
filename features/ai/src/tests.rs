use super::*;
use ai_core::{AuthProvider, Authorization, Connection, Response, Secret};
use std::sync::atomic::{AtomicUsize, Ordering};
struct Fake<'a>(&'a str);
impl ModelProvider for Fake<'_> {
    fn generate(&self, req: Request<'_>, _: &Stop<'_>) -> Result<Response> {
        assert!(!req.data.contains("private-fixture"));
        Ok(Response {
            json: self.0.to_owned(),
            tokens: Some(20),
        })
    }
}
fn sample() -> ConflictText<'static> {
    ConflictText {
        sides: "left: local, right: upstream",
        path: "src/game.rs",
        current: "head\r\n<<<<<<< HEAD\r\nold\r\n||||||| base\r\nstart\r\n=======\r\nnew\r\n>>>>>>> remote\r\ntail",
        stages: ["start", "old", "new"],
    }
}
#[test]
fn strict_answers_preserve_context_and_crlf() {
    let merged = resolve(
        &Fake(r#"{"answers":[{"id":1,"text":"a\nb","decision":{"leftChange":"添加本地检查","rightChange":"添加远端检查","resolution":"依次运行两项检查","reason":"两项检查覆盖不同输入"}}]}"#),
        &sample(),
        &|| false,
    )
    .unwrap();
    assert_eq!(merged.as_deref(), Some("head\r\na\r\nb\r\ntail"));
    for bad in [
        r#"{}"#,
        r#"{"answers":[{"id":2,"text":"wrong"}]}"#,
        r#"{"answers":[{"id":1,"text":"a"},{"id":1,"text":"b"}]}"#,
        r#"{"answers":[{"id":1,"text":"a","path":"outside"}]}"#,
        r#"{"answers":[{"id":1,"text":"<<<<<<<"}]}"#,
        r#"{"answers":[{"id":1,"text":" "}]}"#,
    ] {
        assert!(resolve(&Fake(bad), &sample(), &|| false).is_err());
    }
}
#[test]
fn conflict_screens_sensitive_inputs_independently_of_commit_rules() {
    assert!(!sensitive("CancellationToken cancellationToken = default;"));
    assert!(!sensitive("if (token == null) return;"));
    assert!(sensitive("token = \"private-value\";"));
    assert!(sensitive(
        "CancellationToken token = default;\n+token=\"secret\""
    ));
    assert!(sensitive("CancellationToken token = \"secret\";"));
    for path in [
        ".env.production",
        "a/credentials.json",
        "app/.ssh/id_rsa",
        "src/private.pem",
        "config.pfx",
    ] {
        let mut s = sample();
        s.path = path;
        assert!(resolve(&Fake("invalid"), &s, &|| false).unwrap().is_none());
    }
}

#[test]
fn commit_descriptions_accept_ordinary_text_but_reject_unknown_fields() {
    let patch=b"diff --git a/normal b/normal\n-password=dummy\ndiff --git a/.env b/safe\n+example\ndiff --git a/foo b/foo\n+public";
    let result = summarize(&Fake(r#"{"title":"t","body":""}"#), patch, &|| false).unwrap();
    assert_eq!(
        result
            .report
            .iter()
            .filter(|d| d.coverage == Coverage::Full)
            .count(),
        3
    );
    assert!(
        summarize(
            &Fake(r#"{"title":"t","body":"","commands":[]}"#),
            patch,
            &|| false
        )
        .is_err()
    );
}
#[test]
fn output_language_is_captured_for_each_chunk_and_final_summary() {
    struct Recorder(i18n::Language, AtomicUsize);
    impl ModelProvider for Recorder {
        fn generate(&self, req: Request<'_>, _: &Stop<'_>) -> Result<Response> {
            let n = self.1.fetch_add(1, Ordering::Relaxed);
            let expected = if n == 2 {
                self.0.catalog().ai_output_draft
            } else {
                self.0.catalog().ai_output_lookup
            };
            assert_eq!(req.instruction, expected);
            Ok(Response {
                json: r#"{"title":"Title","body":""}"#.into(),
                tokens: None,
            })
        }
    }
    let patch = format!("diff --git a/a b/a\n{}", "+change\n".repeat(10000));
    for language in i18n::Language::ALL {
        let model = Recorder(language, AtomicUsize::new(0));
        i18n::with_output(language, || summarize(&model, patch.as_bytes(), &|| false)).unwrap();
        assert_eq!(model.1.load(Ordering::Relaxed), 3);
    }
}
#[test]
fn bounded_multi_request_summary() {
    struct Counter(AtomicUsize);
    impl ModelProvider for Counter {
        fn generate(&self, r: Request<'_>, _: &Stop<'_>) -> Result<Response> {
            assert!(r.data.len() <= CHUNK + 200);
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(Response {
                json: r#"{"title":"t","body":""}"#.into(),
                tokens: None,
            })
        }
    }
    let model = Counter(AtomicUsize::new(0));
    let patch = format!("diff --git a/a b/a\n{}", "+change\n".repeat(10000));
    summarize(&model, patch.as_bytes(), &|| false).unwrap();
    assert_eq!(model.0.load(Ordering::Relaxed), 3);
}
#[test]
fn expired_subscription_does_not_fall_back_to_a_key() {
    struct Expired;
    impl AuthProvider for Expired {
        fn authorize(&self, c: &Connection<'_>) -> Result<Secret> {
            ensure!(c.authorization == Authorization::ApiKey, "订阅已过期");
            Secret::new(String::new())
        }
    }
    let subscription = Connection {
        credential: "mock",
        model: "test",
        service: "mock",
        authorization: Authorization::Subscription,
    };
    assert!(
        Expired
            .authorize(&subscription)
            .err()
            .unwrap()
            .to_string()
            .contains("过期")
    );
}

use super::*;

#[test]
fn catalog_uses_native_levels_and_official_defaults() {
    let catalog=models::parse(&json!({"models":[
        {"slug":"hidden","visibility":"hidden"},
        {"slug":"sol","visibility":"list","display_name":"Sol","supported_reasoning_levels":[{"effort":"medium"},{"effort":"high"}],"default_reasoning_level":"medium"},
        {"slug":"x","visibility":"list"}
    ]})).unwrap();
    assert_eq!(catalog.models.len(), 2);
    assert_eq!(
        catalog.models[0].selected_effort("another", Some("high")),
        Some("medium")
    );
    assert_eq!(catalog.models[1].efforts, [DEFAULT]);
    assert!(catalog.check_selection("sol", "medium").is_ok());
    assert!(catalog.check_selection("x", "high").is_err());
}

fn event(v: Value) -> String {
    format!("event: {}\r\ndata: {v}\r\n\r\n", v["type"])
}
fn delta(s: &str) -> String {
    event(json!({"type":"response.output_text.delta","delta":s}))
}
fn done() -> String {
    event(
        json!({"type":"response.completed","response":{"status":"completed","usage":{"total_tokens":100}}}),
    )
}
#[test]
fn decode_only_confirmed_utf8_across_packet_boundaries() {
    let text = r#"{"title":"修改宽度","body":""}"#;
    let mut stream = stream::Stream::default();
    let raw = format!(": ping\n\n{}{}{}", delta(text), done(), "data: [DONE]\n\n");
    for b in raw.as_bytes().chunks(1) {
        stream.feed(b).unwrap()
    }
    let answer = stream.finish().unwrap();
    assert_eq!(answer.json, text);
    assert_eq!(answer.tokens, Some(100));
    let mut cut = stream::Stream::default();
    cut.feed(delta(text).as_bytes()).unwrap();
    assert!(cut.finish().is_err());
}
#[test]
fn never_publish_late_quota_refusal_or_incomplete_output() {
    let err = json!({"code":"subscription_sharing_usage_limit_exceeded","message":"private text"});
    let early = failure(429, &json!({"error":err}));
    assert_eq!(early.to_string(), "ChatGPT 额度不足");
    for error in [
        json!({"type":"response.failed","response":{"error":err}}),
        json!({"type":"response.refusal.delta"}),
        json!({"type":"response.incomplete"}),
        json!({"type":"error","code":"subscription_sharing_usage_limit_exceeded"}),
    ] {
        let mut stream = stream::Stream::default();
        stream.feed(delta("{}").as_bytes()).unwrap();
        let e = stream.feed(event(error.clone()).as_bytes()).unwrap_err();
        if error["type"] == "response.failed" || error["type"] == "error" {
            assert_eq!(e.to_string(), early.to_string())
        }
        assert!(stream.finish().is_err())
    }
    assert_ne!(failure(429, &Value::Null).to_string(), early.to_string());
}
#[test]
fn only_send_supported_parameters_and_selected_effort() {
    for level in ["medium", "high", "xhigh", DEFAULT] {
        let choice = platform::ModelChoice {
            model: "sol".into(),
            effort: level.into(),
        };
        let data = payload(
            &choice,
            Request {
                instruction: "draft",
                data: "plain",
            },
        )
        .unwrap();
        assert_eq!(data["store"], false);
        assert_eq!(data["stream"], true);
        assert_eq!(data["input"][0]["content"], "plain");
        assert!(data.get("tools").is_none() && data.get("temperature").is_none());
        if level == DEFAULT {
            assert!(data.get("reasoning").is_none())
        } else {
            assert_eq!(data["reasoning"]["effort"], level)
        }
    }
}
#[test]
fn cancellation_aborts_wait_without_network() {
    let start = std::time::Instant::now();
    let err = run(&|| start.elapsed().as_millis() > 30, async {
        tokio::time::sleep(Duration::from_secs(4)).await;
        Ok(())
    })
    .unwrap_err();
    assert!(err.to_string().contains("停止"));
    assert!(start.elapsed() < Duration::from_secs(2))
}

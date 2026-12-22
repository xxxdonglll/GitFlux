use super::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn defaults_and_old_deepseek_preferences_select_native_high() {
    let p = Profile::from_ids(None, None).unwrap();
    assert_eq!(p, Profile::default());
    assert_eq!(p.model(), "deepseek-flash");
    assert_eq!(p.effort(), "high");
    assert_eq!(Profile::from_ids(None, Some("medium")).unwrap(), p);
    assert!(Profile::from_ids(Some("retired-model"), None).is_err());
    assert!(Profile::from_ids(None, Some("bad-level")).is_err());
}

#[test]
fn check_selected_model_and_advertised_effort_only() {
    let ids_only = json!({"data":[{"id":"deepseek-v4-pro"}]});
    let limited = json!({"data":[
        {"id":"deepseek-flash","effort":{"supported_levels":["low","high","max"]}},
        {"id":"deepseek-v4-pro","effort":{"supported_levels":["high"]}}
    ]});
    let ids = Profile::parse_access(&ids_only).unwrap();
    assert!(ids.check_selection(Profile::FLASH, "high").is_err());
    assert!(ids.check_selection(Profile::PRO, "max").is_ok());
    let limited = Profile::parse_access(&limited).unwrap();
    assert!(limited.check_selection(Profile::PRO, "max").is_err());
    assert!(limited.check_selection(Profile::PRO, "high").is_ok());
    assert!(limited.check_selection(Profile::PRO, "none").is_ok());
    assert!(limited.check_selection(Profile::FLASH, "max").is_ok());
    assert!(
        Profile::parse_access(&json!({"data":[]}))
            .unwrap()
            .check_selection(Profile::FLASH, "high")
            .is_err()
    );
    assert!(Profile::parse_access(&json!({"error":"ignored"})).is_err());
}

#[test]
fn native_levels_and_defaults_are_per_model_in_provider_order() {
    for model in Profile::models() {
        assert_eq!(model.efforts, ["none", "low", "high", "max"]);
        assert_eq!(model.default_effort, "high");
        for previous in ["none", "low", "max"] {
            assert_eq!(
                model.selected_effort("another", Some(previous)),
                Some("high")
            );
            assert_eq!(
                model.selected_effort(&model.id, Some(previous)),
                Some(previous)
            );
        }
    }
    let result = Profile::parse_access(&json!({"data":[
        {"id":"deepseek-flash","effort":{"supported_levels":["high","low"],"default_level":"low"}},
        {"id":"deepseek-v4-pro","effort":{"supported_levels":["high","max"],"default_level":"max"}}
    ]}))
    .unwrap();
    let flash = &result.models[0];
    let pro = &result.models[1];
    assert_eq!(flash.efforts, ["none", "high", "low"]);
    assert_eq!(pro.efforts, ["none", "high", "max"]);
    assert_eq!(flash.selected_effort(&pro.id, Some("high")), Some("low"));
    assert_eq!(pro.selected_effort(&flash.id, Some("high")), Some("max"));
    assert_eq!(flash.selected_effort(&flash.id, Some("max")), None);
    assert!(
        Profile::parse_access(&json!({"data":[
            {"id":"deepseek-flash","effort":{"supported_levels":["low"],"default_level":"max"}}
        ]}))
        .is_err()
    );
}

struct Probe {
    profile: Profile,
    requests: AtomicUsize,
}

#[test]
fn extended_reasoning_budget_still_rejects_truncation_and_timeouts() {
    let profile = Profile::from_ids(Some("deepseek-v4-pro"), Some("max")).unwrap();
    let request = profile.payload(Request {
        instruction: "test",
        data: "{}",
    });
    assert_eq!(request["max_tokens"], 32768);
    assert_eq!(profile.timeout_secs(), 240);
    let truncated = json!({"choices":[{"finish_reason":"length","message":{"content":"{","reasoning_content":"discard"}}]});
    assert!(
        parse(&truncated)
            .err()
            .unwrap()
            .to_string()
            .contains("截断")
    );

    // A local listener never answers. Exercise the real timeout with no key or payload.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let err = rt.block_on(async {
        Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(100))
            .build()
            .unwrap()
            .get(format!("http://{address}/"))
            .send()
            .await
            .unwrap_err()
    });
    assert!(err.is_timeout());
    let message = request_error(err).to_string();
    assert!(message.contains("超时") && !message.contains("127.0.0.1"));
}
impl ModelProvider for Probe {
    fn generate(&self, req: Request<'_>, _: &Stop<'_>) -> Result<Response> {
        let body = self.profile.payload(req);
        assert_eq!(body["model"], self.profile.model());
        assert_eq!(body["reasoning_effort"], self.profile.effort());
        assert!(body.get("thinking").is_none());
        assert_eq!(body["response_format"]["type"], "json_object");
        assert!(body.get("api_key").is_none());
        let data = body["messages"][1]["content"].as_str().unwrap();
        self.requests.fetch_add(1, Ordering::SeqCst);
        let content = if data.contains("\"conflicts\"") {
            let request: Value = serde_json::from_str(data)?;
            assert_eq!(request["files"][0]["path"], "src/file.rs");
            assert_eq!(request["files"][0]["before"], "original");
            assert_eq!(request["files"][0]["right"], "theirs");
            assert_eq!(request["files"][0]["left"], "ours");
            assert!(
                request["files"][0]["current"]
                    .as_str()
                    .unwrap()
                    .contains("<<<<<<< HEAD")
            );
            json!({"answers":[{"id":1,"text":"both","decision":{"leftChange":"添加本地检查","rightChange":"添加远端检查","resolution":"依次运行两项检查","reason":"两项检查覆盖不同输入"}}]})
        } else {
            json!({"title":"调整说明","body":""})
        };
        // Exercise actual decoding. No reasoning text should appear in the result.
        parse(&json!({"choices":[{"finish_reason":"stop","message":{
            "content":content.to_string(),"reasoning_content":"ignored"
        }}]}))
    }
}

#[test]
fn both_workflows_send_every_model_and_effort_pair() {
    let diff = format!("diff --git a/a b/a\n{}", "+change\n".repeat(10000));
    let file = ai::ConflictText {
        path: "src/file.rs",
        sides: "left local, right upstream",
        current: "<<<<<<< HEAD\nours\n||||||| base\noriginal\n=======\ntheirs\n>>>>>>> upstream\n",
        stages: ["original", "ours", "theirs"],
    };
    for model in ["deepseek-flash", "deepseek-v4-pro"] {
        for level in ["none", "low", "high", "max"] {
            let profile = Profile::from_ids(Some(model), Some(level)).unwrap();
            assert_eq!(profile.connection().model, model);
            assert_eq!(profile.effort(), level);
            let probe = Probe {
                profile,
                requests: AtomicUsize::new(0),
            };
            let summary = ai::summarize(&probe, diff.as_bytes(), &|| false).unwrap();
            assert_eq!(summary.message, "调整说明");
            let result = ai::resolve(&probe, &file, &|| false).unwrap().unwrap();
            assert_eq!(result, "both\n");
            assert_eq!(probe.requests.load(Ordering::SeqCst), 4);
        }
    }
}

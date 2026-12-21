use super::*;
use ai_core::Response;
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};
struct Model<F>(F);
impl<F: Fn(Value) -> Value + Sync + Send> ModelProvider for Model<F> {
    fn conflict_input_bytes(&self) -> usize {
        16384
    }
    fn generate(&self, q: Request<'_>, _: &Stop<'_>) -> Result<Response> {
        assert!(q.data.len() <= self.conflict_input_bytes());
        Ok(Response {
            json: (self.0)(serde_json::from_str(q.data)?).to_string(),
            tokens: Some(123),
        })
    }
}
fn example<'a>(current: &'a str, stages: [&'a str; 3]) -> ConflictText<'a> {
    ConflictText {
        path: "a.cs",
        sides: "left local right remote",
        current,
        stages,
    }
}
const DISK: &str = "<<<<<<< HEAD\nleft\n||||||| base\nbase\n=======\nright\n>>>>>>> remote\n";
#[test]
fn english_resolution_describes_changes_without_translating_source() {
    struct English;
    impl ModelProvider for English {
        fn generate(&self, req: Request<'_>, _: &Stop<'_>) -> Result<Response> {
            assert!(req.instruction.contains("English"));
            Ok(Response {
                json: r#"{"answers":[{"id":1,"text":"合并后的代码","reason":"kept both checks"}]}"#
                    .to_owned(),
                tokens: None,
            })
        }
    }
    let file = example(DISK, ["base", "left", "right"]);
    let plan = i18n::with_output(i18n::Language::English, || {
        Solver {
            model: &English,
            stop: &|| false,
            progress: &|_| {},
            usage: &mut Usage::default(),
        }
        .solve(&[file], |_| Ok(vec![]))
    })
    .unwrap();
    assert_eq!(plan.resolved, [Some("合并后的代码\n".to_string())]);
    assert_eq!(plan.explanations, ["Merged both changes, kept both checks"]);
}
#[test]
fn two_sided_markers_require_matching_stages_and_keep_resolution_details() {
    let text = "<<<<<<< HEAD\r\nleft\r\n=======\r\nright\r\n>>>>>>> topic\r\n";
    let file = example(text, ["base", "left", "right"]);
    let m = Model(|v: Value| {
        assert_eq!(v["files"][0]["before"], "base");
        json!({"answers":[{"id":1, "text":"both", "reason":"保留检查并合入分页\n逻辑"}]})
    });
    let plan = Solver {
        model: &m,
        stop: &|| false,
        progress: &|_| {},
        usage: &mut Usage::default(),
    }
    .solve(&[file], |_| Ok(vec![]))
    .unwrap();
    assert_eq!(plan.resolved, [Some("both\r\n".into())]);
    assert_eq!(plan.explanations, ["合并双方改动，保留检查并合入分页逻辑"]);
    assert!(parts(&example(text, ["base", "unrelated", "right"])).is_none());
    assert!(
        parts(&example(
            "<<<<<<< HEAD\nleft\n=======\n",
            ["base", "left", "right"]
        ))
        .is_none()
    );
}
#[test]
fn long_file_delivers_all_four_versions_without_utf8_gaps() {
    let build = |s: &str| {
        format!(
            "// 单位定义\n{}\n{}\n{}// 最后一个调用\n",
            "甲🙂".repeat(2345),
            s,
            "测试\n".repeat(1324)
        )
    };
    let texts = [build(DISK), build("base"), build("left"), build("right")];
    let file = example(&texts[0], [&texts[1], &texts[2], &texts[3]]);
    let got = Mutex::new(BTreeMap::<String, String>::new());
    let m = Model(|v: Value| {
        if v.get("part").is_some() {
            let mut all = got.lock().unwrap();
            let seen = all
                .entry(v["version"].as_str().unwrap().into())
                .or_default();
            assert_eq!(v["start"], seen.len());
            seen.push_str(v["text"].as_str().unwrap());
            assert_eq!(v["end"], seen.len());
            return json!({"part":v["part"],"note":"完整段，保留开头单位"});
        }
        assert!(v["files"][0]["notes"].as_array().unwrap().len() >= 8);
        json!({"answers":[{"file":1,"id":1,"text":"both"}]})
    });
    let result = resolve(&m, &file, &|| false).unwrap().unwrap();
    assert_eq!(result, texts[0].replace(DISK, "both\n"));
    for (i, key) in ["current", "before", "left", "right"].iter().enumerate() {
        assert_eq!(got.lock().unwrap()[*key], texts[i]);
    }
    let wrong = Model(|_: Value| json!({"part":100,"note":"not this segment"}));
    assert!(resolve(&wrong, &file, &|| false).is_err());
}
#[test]
fn simple_or_grouped_depends_on_file_count_not_block_count() {
    for n in [2, 19, 20, 21] {
        let names = (0..n).map(|i| format!("Code{i}.cs")).collect::<Vec<_>>();
        let files = names
            .iter()
            .map(|name| ConflictText {
                path: name,
                ..example(DISK, ["base", "left", "right"])
            })
            .collect::<Vec<_>>();
        let calls = AtomicUsize::new(0);
        let checks = AtomicUsize::new(0);
        let m = Model(|v: Value| {
            if v.is_array() {
                checks.fetch_add(1, Ordering::Relaxed);
                return json!({"ok":true,"reason":"各组兼容"});
            }
            calls.fetch_add(1, Ordering::Relaxed);
            let a = v["files"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| json!({"file":d["file"],"id":1,"text":d["path"]}))
                .collect::<Vec<_>>();
            json!({"answers":a})
        });
        let mut usage = Usage::default();
        let mut solver = Solver {
            model: &m,
            usage: &mut usage,
            progress: &|_| {},
            stop: &|| false,
        };
        let plan = solver
            .solve(&files, |_| panic!("unnecessary lookup"))
            .unwrap();
        for (file, expected) in plan.resolved.iter().zip(names) {
            assert_eq!(file.as_ref().unwrap().trim(), expected)
        }
        assert_eq!(checks.load(Ordering::Relaxed), usize::from(n >= 20));
        assert_eq!(calls.load(Ordering::Relaxed), if n < 20 { 1 } else { 3 });
        assert_eq!(usage.tokens, usage.requests as u64 * 123);
    }
}
#[test]
fn blocked_or_ambiguous_replies_are_not_written() {
    let f = example(DISK, ["base", "left", "right"]);
    for reply in [
        json!({"answers":[{"file":2,"id":1,"text":"wrong"}]}),
        json!({"answers":[{"file":1,"id":1,"text":"password=bad"}]}),
        json!({"search":"Reduce","command":"ignored"}),
        json!({"read":2}),
        json!({"search":"Reduce"}),
        json!({"answers":[{"id":1,"text":"Reduce()"}],"edits":[{"source":1,"file":2,"old":"Reduce()","new":"Reduce(1)","symbol":"Reduce"}]}),
    ] {
        assert!(resolve(&Model(|_| reply.clone()), &f, &|| false).is_err())
    }
    let model = Model(|_| json!({"answers":[{"id":1,"text":null,"reason":"业务互斥"}]}));
    assert!(resolve(&model, &f, &|| false).unwrap().is_none());
}
#[test]
fn semantic_risk_gets_a_review_and_can_veto_an_otherwise_valid_answer() {
    let f = example(DISK, ["base", "left", "right"]);
    let model = Model(|v: Value| {
        if v.get("input").is_some() {
            json!({"ok":false,"reason":"比例重复换算"})
        } else {
            json!({"answers":[{"id":1,"text":"return percent / 100;"}]})
        }
    });
    assert!(
        resolve(&model, &f, &|| false)
            .unwrap_err()
            .to_string()
            .contains("重复换算")
    );
    assert!(validate_candidate("sample.json", "{invalid").is_err());
    assert!(validate_candidate("sample.cs", "using A;\nusing A;").is_err());
}

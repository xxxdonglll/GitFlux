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
                json: r#"{"answers":[{"id":1,"text":"合并后的代码","decision":{"leftChange":"check width","rightChange":"check height","resolution":"check both dimensions","reason":"they have independent bounds"}}]}"#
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
    assert_eq!(
        plan.explanations,
        [
            "#1 Left change check width · Right change check height · Resolution check both dimensions · Reason they have independent bounds"
        ]
    );
}
#[test]
fn two_sided_markers_require_matching_stages_and_keep_resolution_details() {
    let text = "<<<<<<< HEAD\r\nleft\r\n=======\r\nright\r\n>>>>>>> topic\r\n";
    let file = example(text, ["base", "left", "right"]);
    let m = Model(|v: Value| {
        assert_eq!(v["files"][0]["before"], "base");
        json!({"answers":[{"id":1, "text":"both", "decision":{"leftChange":"增加检查","rightChange":"增加分页","resolution":"检查后再\n分页","reason":"过滤后才能确定页数"}}]})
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
    assert_eq!(
        plan.explanations,
        [
            "#1 左侧改动 增加检查 · 右侧改动 增加分页 · 最终处理 检查后再 分页 · 原因 过滤后才能确定页数"
        ]
    );
    assert!(parts(&example(text, ["base", "unrelated", "right"])).is_none());
    assert!(
        parts(&example(
            "<<<<<<< HEAD\nleft\n=======\n",
            ["base", "left", "right"]
        ))
        .is_none()
    );
}
fn minimum_decision() -> Value {
    json!({"leftChange":"下限从 10 调到 15","rightChange":"下限从 10 调到 12",
        "resolution":"下限设为 15","reason":"12 不能满足至少 15 的约束"})
}

#[test]
fn incomplete_or_generic_decisions_never_reach_the_draft() {
    for (key, value) in [
        ("leftChange", ""),
        ("rightChange", "右侧改动"),
        ("resolution", "采用左侧版本。"),
        ("resolution", "合并双方改动"),
        ("resolution", "Kept the right version."),
        ("reason", "合并双方"),
        ("reason", "Merged both changes"),
        ("reason", "下限设为 15。"),
        ("reason", "下限从 10 调到 15"),
        ("rightChange", "右侧相对基线的变化"),
        ("resolution", "actual result"),
        ("reason", "password=bad"),
        ("reason", "   "),
        ("leftChange", &"宽".repeat(161)),
    ] {
        let mut note = minimum_decision();
        note[key] = json!(value);
        let decision: Decision = serde_json::from_value(note).unwrap();
        assert!(decision.render().is_none(), "{key} = {value}");
    }
    let file = example(DISK, ["base", "left", "right"]);
    let m = Model(|_| json!({"answers":[{"id":1,"text":"left","reason":"采用左侧版本"}]}));
    let mut usage = Usage::default();
    let plan = Solver {
        model: &m,
        stop: &|| false,
        progress: &|_| {},
        usage: &mut usage,
    }
    .solve_batch(&[file], |_| Ok(vec![]), |_| {}, true)
    .unwrap();
    assert_eq!(usage.requests, 2);
    assert_eq!(plan.resolved, [None]);
    assert_eq!(plan.explanations, [i18n::ui().incomplete_decision]);
}

#[test]
fn a_missing_decision_keeps_the_entire_file_out_of_an_independent_preview() {
    let current = format!("{DISK}gap\n{DISK}");
    let multiple = example(&current, ["base", "left", "right"]);
    let single = ConflictText {
        path: "b.cs",
        ..example(DISK, ["base", "left", "right"])
    };
    let model = Model(|_| {
        json!({"answers":[
            {"file":1,"id":1,"text":"left","decision":minimum_decision()},
            {"file":1,"id":2,"text":"right"},
            {"file":2,"id":1,"text":"left","decision":minimum_decision()}
        ]})
    });
    let plan = Solver {
        model: &model,
        stop: &|| false,
        progress: &|_| {},
        usage: &mut Usage::default(),
    }
    .solve_batch(&[multiple, single], |_| Ok(vec![]), |_| {}, true)
    .unwrap();
    assert_eq!(plan.resolved, [None, Some("left\n".into())]);
    assert_eq!(plan.explanations[0], i18n::ui().incomplete_decision);
    assert!(plan.explanations[1].contains("原因 12 不能满足至少 15 的约束"));
}

#[test]
fn one_correction_recovers_two_out_of_order_points_without_generic_side_labels() {
    let current = format!("{DISK}gap\n{DISK}");
    let file = example(&current, ["base", "left", "right"]);
    let count = AtomicUsize::new(0);
    let m = Model(|_| {
        let mut d = minimum_decision();
        if count.fetch_add(1, Ordering::Relaxed) == 0 {
            d["resolution"] = json!("采用左侧版本");
        }
        json!({"answers":[{"id":2,"text":"right","decision":{
            "leftChange":"宽度改为 800","rightChange":"宽度改为 900",
            "resolution":"宽度设为 900","reason":"面板至少需要 900 像素"}},
            {"id":1,"text":"left","decision":d}]})
    });
    let plan = Solver {
        model: &m,
        stop: &|| false,
        progress: &|_| {},
        usage: &mut Usage::default(),
    }
    .solve(&[file], |_| Ok(vec![]))
    .unwrap();
    assert_eq!(count.load(Ordering::Relaxed), 2);
    assert_eq!(plan.resolved, [Some("left\ngap\nright\n".into())]);
    let lines = plan.explanations[0].lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("#1 左侧改动 下限") && lines[0].ends_with("15 的约束"));
    assert!(lines[1].starts_with("#2 左侧改动 宽度") && lines[1].ends_with("900 像素"));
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
        json!({"answers":[{"file":1,"id":1,"text":"both","decision":{"leftChange":"添加本地检查","rightChange":"添加远端检查","resolution":"依次运行两项检查","reason":"两项检查覆盖不同输入"}}]})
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
                .map(|d| json!({"file":d["file"],"id":1,"text":d["path"],"decision":{"leftChange":"添加本地检查","rightChange":"添加远端检查","resolution":"依次运行两项检查","reason":"两项检查覆盖不同输入"}}))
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
        json!({"answers":[{"file":1,"id":1,"text":"password=bad","decision":{"leftChange":"添加本地检查","rightChange":"添加远端检查","resolution":"依次运行两项检查","reason":"两项检查覆盖不同输入"}}]}),
        json!({"search":"Reduce","command":"ignored"}),
        json!({"read":2}),
        json!({"search":"Reduce"}),
        json!({"answers":[{"id":1,"text":"Reduce()","decision":{"leftChange":"添加本地检查","rightChange":"添加远端检查","resolution":"依次运行两项检查","reason":"两项检查覆盖不同输入"}}],"edits":[{"source":1,"file":2,"old":"Reduce()","new":"Reduce(1)","symbol":"Reduce"}]}),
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
            json!({"answers":[{"id":1,"text":"return percent / 100;","decision":{"leftChange":"添加本地检查","rightChange":"添加远端检查","resolution":"依次运行两项检查","reason":"两项检查覆盖不同输入"}}]})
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

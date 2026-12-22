//! Model-directed inspection of opaque conflicts. All I/O is brokered by the
//! repository. Python sees immutable byte snapshots, never a repository handle.
use super::*;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Action {
    progress: Option<String>,
    search: Option<String>,
    read: Option<usize>,
    list: Option<String>,
    start: usize,
    attach: Option<String>,
    python: Option<String>,
    verify: Option<String>,
    details: Vec<String>,
    skip: Option<String>,
}

fn clean(s: &str, limit: usize) -> String {
    if ai::sensitive(s) {
        return String::new();
    }
    s.chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

const INSTRUCTIONS: &str = include_str!("artifact-prompt.txt");
pub(super) fn solve(
    file: &Input,
    round: &Round,
    out: &mut planning::Proposals,
    lib: &mut lookup::Library<'_>,
    solver: &mut ai::Solver<'_>,
    event: &dyn Fn(ConflictActivity),
) -> Result<WriteFile> {
    let t = i18n::ui();
    let path = &file.file.path;
    let excel = path.to_ascii_lowercase().ends_with(".xlsx");
    let mut inputs = vec![("current", &file.disk[..])];
    for (i, name) in ["base", "left", "right"].into_iter().enumerate() {
        if !file.file.stages[i].bytes().all(|b| b == b'0') {
            inputs.push((name, &file.objects[i][..]))
        }
    }
    let info = inputs
        .iter()
        .map(|(k, data)| {
            json!({"version":k,"bytes":data.len(),
        "lfsPointer":data.starts_with(b"version https://git-lfs.")})
        })
        .collect::<Vec<_>>();
    let mut evidence = Vec::<Value>::new();
    let mut attached: Vec<(String, Vec<u8>)> = Vec::new();
    let mut candidate = Vec::new();
    let mut last_error = t.ai_conflict_incomplete.to_string();
    for _ in 0..32 {
        let data = loop {
            let req=json!({"path":path,"sides":round.phase().1,"inputs":info,
                "language":if i18n::output_language()==i18n::Language::Chinese{"Simplified Chinese"}else{"English"},
                "otherConflicts":round.inputs.iter().take(64).map(|f|&f.file.path).collect::<Vec<_>>(),
                "attachments":attached.iter().map(|(n,_)|n).collect::<Vec<_>>(),
                "candidateBytes":candidate.len(),"history":evidence}).to_string();
            if req.len() <= solver.model.conflict_input_bytes().min(256 * 1024)
                || evidence.len() <= 1
            {
                break req;
            }
            evidence.remove(0);
        };
        let action: Action = solver.ask(INSTRUCTIONS, &data)?;
        if let Some(note) = action
            .progress
            .as_deref()
            .map(|s| clean(s, 200))
            .filter(|s| !s.is_empty())
        {
            event(ConflictActivity::File(ai::FileProgress::Feedback(note)));
        }
        let count = [
            action.search.is_some(),
            action.read.is_some(),
            action.list.is_some(),
            action.attach.is_some(),
            action.python.is_some(),
            action.verify.is_some(),
            action.skip.is_some(),
        ]
        .into_iter()
        .filter(|v| *v)
        .count();
        ensure!(
            count == 1 && action.start <= 1_000_000,
            t.invalid_ai_response
        );
        if let Some(why) = action.skip {
            let note = clean(&why, 400);
            bail!(
                "{}",
                if note.is_empty() {
                    t.ai_conflict_incomplete
                } else {
                    &note
                }
            )
        }
        let op = (|| -> Result<Value> {
            if let Some(filter) = action.list {
                (solver.progress)(t.ai_context_read.into());
                return Ok(json!({"list":filter,"paths":lib.names(&filter,action.start)?}));
            }
            if action.read.is_some() || action.search.is_some() {
                let q = ai::Query {
                    progress: None,
                    search: action.search,
                    read: action.read,
                    version: None,
                    start: action.start,
                };
                let hits = lib.query(&q)?;
                for r in &hits {
                    event(ConflictActivity::Lookup(r.path.clone()))
                }
                return Ok(json!({"query":q,"results":hits}));
            }
            if let Some(name) = action.attach {
                ensure!(
                    attached.len() < 12 && !attached.iter().any(|(k, _)| k == &name),
                    t.file_unavailable
                );
                let bytes = if let Some(w) = out.writes.iter().find(|w| w.name == name) {
                    w.new.clone()
                } else {
                    ensure!(
                        !round.status.unmerged.iter().any(|u| u.path == name),
                        t.related_conflict_unresolved
                    );
                    let (data, disk) = lib.snapshot(&name)?;
                    if disk && !out.dependencies.iter().any(|(path, _)| *path == name) {
                        ensure!(
                            data.len()
                                + out.dependencies.iter().map(|(_, v)| v.len()).sum::<usize>()
                                <= limits::INPUT_BYTES,
                            t.file_exceeds_read_limit
                        );
                        out.dependencies.push((name.clone(), data.clone()))
                    }
                    data
                };
                event(ConflictActivity::Lookup(name.clone()));
                let n = bytes.len();
                attached.push((name.clone(), bytes));
                return Ok(
                    json!({"name":name,"binding":format!("ref{}",attached.len()),"bytes":n}),
                );
            }
            let mut items = inputs.clone();
            let names = (1..=attached.len())
                .map(|i| format!("ref{i}"))
                .collect::<Vec<_>>();
            for (key, (_, bytes)) in names.iter().zip(&attached) {
                items.push((key, bytes))
            }
            if !candidate.is_empty() {
                items.push(("candidate", &candidate))
            }
            if let Some(code) = action.python {
                (solver.progress)(t.ai_run_python.into());
                ensure!(code.len() <= 64 * 1024, t.invalid_ai_response);
                let res =
                    conflict_python::run(&code, &items, solver.stop).context(t.ai_python_failed)?;
                ensure!(!ai::sensitive(&res.report), t.sensitive_or_binary_file);
                if !res.data.is_empty() {
                    ensure!(
                        res.data.len() <= limits::ARTIFACT_BYTES
                            && !res.data.starts_with(b"version https://git-lfs."),
                        t.file_exceeds_read_limit
                    );
                    if let Ok(s) = std::str::from_utf8(&res.data)
                        && !s.contains('\0')
                    {
                        ai::validate_candidate(path, s)?;
                    }
                    candidate = res.data;
                }
                return Ok(
                    json!({"python":code,"report":res.report,"candidateBytes":candidate.len()}),
                );
            }
            let code = action.verify.context(t.invalid_ai_response)?;
            // LFS pointers name external objects. A model assertion cannot stand
            // in for validating the missing data or an active clean filter.
            ensure!(!file.has_pointer(), t.ai_lfs_manual);
            ensure!(
                !candidate.is_empty()
                    && code.contains("candidate")
                    && code.len() <= 64 * 1024
                    && !action.details.is_empty(),
                t.ai_conflict_incomplete
            );
            (solver.progress)(t.ai_check_artifact.into());
            let check = format!("{code}\nassert verified is True\nresult=b'GF-checked'\n");
            let res =
                conflict_python::run(&check, &items, solver.stop).context(t.ai_python_failed)?;
            ensure!(!ai::sensitive(&res.report), t.sensitive_or_binary_file);
            ensure!(
                res.data == b"GF-checked" && !res.report.trim().is_empty(),
                "{} {}",
                t.ai_conflict_incomplete,
                res.report
            );
            let mut detail = res.report;
            if excel {
                let res =
                    conflict_python::run(include_str!("check-workbook.py"), &items, solver.stop)
                        .context(t.ai_python_failed)?;
                // This independent report stays local. Only send a short, sanitized
                // diagnostic back to the model if the checker rejects the workbook.
                ensure!(
                    res.data == b"GF-xlsx",
                    "{} {}",
                    t.ai_conflict_incomplete,
                    res.report
                );
                detail.push('\n');
                detail.push_str(&res.report);
            }
            Ok(json!({"verified":detail}))
        })();
        match op {
            Ok(value) => {
                if let Some(report) = value.get("verified").and_then(Value::as_str) {
                    let lines = action
                        .details
                        .iter()
                        .map(|s| clean(s, 500))
                        .collect::<Vec<_>>();
                    ensure!(
                        lines.iter().all(|s| !s.is_empty()) && lines.len() <= 512,
                        t.invalid_ai_response
                    );
                    let explanation = lines.join("\n");
                    let header = i18n::fmt!(ai_artifact_sizes, file.disk.len(), candidate.len());
                    return Ok(WriteFile {
                        name: path.clone(),
                        old: file.disk.clone(),
                        new: candidate,
                        preview: Some(format!("{header}\n{report}")),
                        explanation,
                        conflict: true,
                        worktree_only: false,
                    });
                }
                evidence.push(value)
            }
            Err(e) => {
                ensure!(!(solver.stop)(), t.ai_processing_stopped);
                let msg = clean(&e.to_string(), 800);
                last_error = if msg.is_empty() {
                    t.ai_conflict_incomplete.into()
                } else {
                    msg
                };
                if e.to_string() == t.ai_python_failed || e.to_string() == t.ai_lfs_manual {
                    return Err(e);
                }
                evidence.push(json!({"error":last_error}));
            }
        }
    }
    bail!(last_error)
}

use super::*;
use anyhow::Context;
use serde::Serialize;
use std::ops::Range;

mod context;
mod decision;
pub use decision::Decision;
#[cfg(test)]
mod tests;
mod validate;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const GROUP_AT: usize = 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    #[serde(default)]
    file: Option<usize>,
    id: usize,
    // Required field. A missing answer must never be mistaken for a deletion.
    text: Value,
    #[serde(default)]
    decision: Decision,
    #[serde(default)]
    reason: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub file: usize,
    pub source: usize,
    pub symbol: String,
    pub old: String,
    pub new: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    answers: Vec<Answer>,
    #[serde(default)]
    edits: Vec<Edit>,
    #[serde(default)]
    verify: bool,
    #[serde(default)]
    require_test: bool,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Reply {
    Complete(Output),
    Lookup(Query),
}
#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, skip_serializing)]
    pub progress: Option<String>,
    pub search: Option<String>,
    pub read: Option<usize>,
    pub version: Option<String>,
    #[serde(default)]
    pub start: usize,
}
#[derive(Serialize)]
pub struct Related {
    pub file: usize,
    pub path: String,
    pub start: usize,
    pub text: String,
    pub editable: bool,
    pub more: bool,
}
#[derive(Default)]
pub struct Usage {
    pub requests: usize,
    pub tokens: u64,
    pub bytes: usize,
    pub metered: usize,
}
pub enum FileProgress {
    Reading(String),
    Solved(String, String),
    Feedback(String),
}
pub struct ResolutionPlan {
    pub resolved: Vec<Option<String>>,
    /// One sanitized explanation per completely resolved file, in input order.
    pub explanations: Vec<String>,
    pub outcomes: Vec<Vec<String>>,
    pub edits: Vec<Edit>,
    pub notes: Vec<String>,
    pub verify: bool,
    pub require_test: bool,
}

pub struct Solver<'a> {
    pub model: &'a dyn ModelProvider,
    pub stop: &'a Stop<'a>,
    pub progress: &'a dyn Fn(String),
    pub usage: &'a mut Usage,
}
#[derive(Serialize)]
struct Block<'a> {
    id: usize,
    before: &'a str,
    left: &'a str,
    right: &'a str,
}
#[derive(Clone, Copy)]
pub struct ConflictText<'a> {
    pub path: &'a str,
    pub sides: &'static str,
    pub current: &'a str,
    /// Base, ours and theirs, read from the exact unmerged objects.
    pub stages: [&'a str; 3],
}
struct Part<'a> {
    span: Range<usize>,
    block: Block<'a>,
    eol: &'static str,
}
fn marker(line: &str) -> Option<char> {
    let s = line.trim_start_matches('\u{feff}');
    ['<', '|', '=', '>']
        .into_iter()
        .find(|c| s.starts_with(&c.to_string().repeat(7)))
}
fn lf(s: &str) -> String {
    s.replace("\r\n", "\n")
}
fn parts<'a>(input: &ConflictText<'a>) -> Option<Vec<Part<'a>>> {
    let s = input.current;
    if s.len() > 8 * 1024 * 1024
        || sensitive(input.path)
        || sensitive(s)
        || input.stages.iter().any(|v| sensitive(v))
    {
        return None;
    }
    let source = input.stages.map(lf);
    let mut marks = vec![];
    let mut result = vec![];
    let mut pos = 0;
    for line in s.split_inclusive('\n') {
        let start = pos;
        pos += line.len();
        let Some(m) = marker(line) else { continue };
        // A two-sided Git conflict has no block-local base. Keep the full
        // stage-1 object in the request, without guessing a matching range.
        if marks.len() == 1 && m == '=' {
            marks.push((start, start));
        }
        if ['<', '|', '=', '>'][marks.len()] != m {
            return None;
        }
        marks.push((start, pos));
        if marks.len() == 4 {
            let left = &s[marks[0].1..marks[1].0];
            let before = &s[marks[1].1..marks[2].0];
            let right = &s[marks[2].1..marks[3].0];
            for (content, stage) in [before, left, right].into_iter().zip(&source) {
                if !stage.contains(lf(content).trim_end_matches('\n')) {
                    return None;
                }
            }
            let eol = if line.ends_with("\r\n") { "\r\n" } else { "\n" };
            result.push(Part {
                span: marks[0].0..pos,
                block: Block {
                    id: result.len() + 1,
                    before,
                    left,
                    right,
                },
                eol,
            });
            marks.clear();
        }
    }
    (!result.is_empty() && marks.is_empty() && result.len() <= limits::BLOCKS).then_some(result)
}
fn explain(answers: &[Answer]) -> Option<String> {
    let mut lines = Vec::new();
    for answer in answers {
        if answer.text.is_string() {
            lines.push(format!("#{} {}", answer.id, answer.decision.render()?));
        }
    }
    Some(lines.join("\n"))
}

fn replace(
    file: &ConflictText<'_>,
    parts: Vec<Part<'_>>,
    answers: &[Answer],
    notes: &mut Vec<String>,
) -> Result<Option<String>> {
    ensure!(
        answers.len() == parts.len()
            && answers
                .iter()
                .enumerate()
                .all(|(i, a)| a.id == i + 1 && (a.text.is_string() || a.text.is_null())),
        i18n::ui().invalid_ai_response
    );
    if let Some(a) = answers.iter().find(|a| a.text.is_null()) {
        let why = validate::detail(&a.reason);
        notes.push(i18n::fmt!(unresolved_detail, why, file.path));
        return Ok(None);
    }
    let mut result = file.current.to_owned();
    for (p, a) in parts.into_iter().zip(answers).rev() {
        let value = lf(a.text.as_str().context(i18n::ui().invalid_ai_response)?);
        ensure!(
            !value.trim().is_empty()
                && value.len() <= limits::ANSWER
                && !sensitive(&value)
                && !value.contains('\r')
                && !value.lines().any(|l| marker(l.trim_start()).is_some()
                    || l.trim_start().starts_with("\x60\x60\x60")),
            i18n::ui().invalid_ai_response
        );
        let mut replacement = value.replace('\n', p.eol);
        if !replacement.ends_with('\n') && file.current[p.span.clone()].ends_with('\n') {
            replacement.push_str(p.eol)
        }
        if p.span.start == 0
            && file.current.starts_with('\u{feff}')
            && !replacement.starts_with('\u{feff}')
        {
            replacement.insert(0, '\u{feff}');
        }
        result.replace_range(p.span, &replacement);
    }
    validate::candidate(file.path, &result)?;
    Ok(Some(result))
}

impl Solver<'_> {
    fn limit(&self) -> usize {
        self.model.conflict_input_bytes().min(256 * 1024)
    }
    pub fn ask<T: serde::de::DeserializeOwned>(
        &mut self,
        instruction: &str,
        data: &str,
    ) -> Result<T> {
        check(self.stop)?;
        ensure!(
            data.len() <= self.limit(),
            i18n::ui().context_budget_exceeded
        );
        ensure!(
            self.usage.requests < limits::REQUESTS
                && self.usage.bytes + data.len() <= limits::SESSION,
            i18n::ui().ai_request_limit
        );
        self.usage.requests += 1;
        self.usage.bytes += data.len();
        (self.progress)(i18n::fmt!(ai_waiting_request, self.usage.requests));
        let raw =
            self.model
                .generate_observed(Request { instruction, data }, self.stop, &|| {
                    (self.progress)(i18n::ui().ai_receiving.into())
                })?;
        check(self.stop)?;
        if let Some(n) = raw.tokens {
            self.usage.tokens = self.usage.tokens.saturating_add(n);
            self.usage.metered += 1;
        }
        serde_json::from_str(&raw.json).map_err(|_| anyhow::anyhow!(i18n::ui().invalid_ai_response))
    }

    pub fn solve(
        &mut self,
        files: &[ConflictText<'_>],
        lookup: impl FnMut(&Query) -> Result<Vec<Related>>,
    ) -> Result<ResolutionPlan> {
        self.solve_observed(files, lookup, |_| {})
    }
    pub fn solve_observed(
        &mut self,
        files: &[ConflictText<'_>],
        lookup: impl FnMut(&Query) -> Result<Vec<Related>>,
        activity: impl Fn(FileProgress),
    ) -> Result<ResolutionPlan> {
        self.solve_batch(files, lookup, activity, false)
    }
    /// Preview callers may retain independent files when another file is unresolved.
    pub fn solve_batch(
        &mut self,
        files: &[ConflictText<'_>],
        mut lookup: impl FnMut(&Query) -> Result<Vec<Related>>,
        activity: impl Fn(FileProgress),
        partial: bool,
    ) -> Result<ResolutionPlan> {
        let mut plan = ResolutionPlan {
            resolved: vec![None; files.len()],
            explanations: vec![String::new(); files.len()],
            outcomes: vec![vec![]; files.len()],
            edits: vec![],
            notes: vec![],
            verify: false,
            require_test: false,
        };
        let mut prepared = Vec::new();
        for (i, f) in files.iter().enumerate() {
            check(self.stop)?;
            activity(FileProgress::Reading(f.path.to_owned()));
            let p = parts(f).with_context(|| i18n::fmt!(unsupported_conflict_content, f.path))?;
            let data = self
                .context(i + 1, f, &p)
                .map_err(|e| anyhow::anyhow!(i18n::fmt!(round_stop, f.path, e)))?;
            prepared.push((i, p, data));
        }
        let many = files.len() >= GROUP_AT;
        if many {
            (self.progress)(i18n::fmt!(group_conflicts, files.len()));
            context::order(files, &mut prepared);
        }
        let mut start = 0;
        let total = prepared.len();
        let mut checks = vec![];
        while start < prepared.len() {
            let mut end = start;
            let mut size = 1024;
            for (_, _, data) in &prepared[start..] {
                size += data.len() + 1;
                if end > start
                    && (size > self.limit() * 3 / 4
                        || end - start >= if many { 8 } else { GROUP_AT })
                {
                    break;
                }
                end += 1
            }
            let batch = &mut prepared[start..end];
            activity(FileProgress::Reading(files[batch[0].0].path.to_owned()));
            (self.progress)(i18n::fmt!(merging, end, total, files[batch[0].0].path));
            let body = batch
                .iter()
                .map(|(_, _, d)| d.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let sides = serde_json::to_string(files[batch[0].0].sides)?;
            let mut evidence = vec![];
            let mut queries = Vec::new();
            let words = i18n::output_language().catalog();
            let mut instruction = words.ai_output_resolve.to_owned();
            let mut corrected = false;
            let (answer, request) = loop {
                let context =
                    serde_json::to_string(&json!({"queries":queries,"results":evidence}))?;
                let request =
                    format!(r#"{{"sides":{sides},"files":[{body}],"related":{context}}}"#);
                let mut q = match self.ask(&instruction, &request).map_err(|e| {
                    anyhow::anyhow!(i18n::fmt!(
                        round_stop,
                        batch
                            .iter()
                            .map(|(i, _, _)| files[*i].path)
                            .collect::<Vec<_>>()
                            .join(", "),
                        e
                    ))
                })? {
                    Reply::Complete(out) => {
                        if !corrected
                            && out.answers.iter().any(|a| {
                                a.text.is_string()
                                    && a.decision.render().is_none()
                                    && !out
                                        .answers
                                        .iter()
                                        .any(|b| b.file == a.file && b.text.is_null())
                            })
                        {
                            corrected = true;
                            instruction.push('\n');
                            instruction.push_str(words.ai_output_correct_decision);
                            continue;
                        }
                        break (out, request);
                    }
                    Reply::Lookup(q) => q,
                };
                if let Some(s) = q.progress.take() {
                    let note = validate::detail(&s);
                    if !note.is_empty() {
                        activity(FileProgress::Feedback(note))
                    }
                }
                ensure!(
                    queries.len() < 32
                        && !queries.contains(&q)
                        && q.search.is_some() != q.read.is_some()
                        && q.start <= 1_000_000,
                    i18n::ui().invalid_repeated_or_excessive_lookup
                );
                if let Some(s) = &q.search {
                    ensure!(
                        (2..=200).contains(&s.trim().len())
                            && !s.chars().any(char::is_control)
                            && !sensitive(s)
                            && q.version.is_none(),
                        i18n::ui().invalid_ai_response
                    );
                } else if let Some(id) = q
                    .read
                    .filter(|&id| batch.iter().any(|(i, _, _)| *i + 1 == id))
                {
                    (self.progress)(i18n::ui().rereading_conflict_source.into());
                    evidence.push(context::reread(&files[id - 1], id, &q)?);
                    queries.push(q);
                    continue;
                } else {
                    ensure!(
                        q.version.is_none()
                            && evidence.iter().any(|r: &Related| Some(r.file) == q.read),
                        i18n::ui().invalid_ai_response
                    );
                }
                (self.progress)(i18n::ui().reading_related_code.into());
                evidence.extend(lookup(&q)?);
                queries.push(q);
            };
            let mut by_file: BTreeMap<usize, Vec<_>> = BTreeMap::new();
            let mut review = Vec::new();
            for a in answer.answers {
                let id = a
                    .file
                    .or_else(|| (batch.len() == 1).then_some(batch[0].0 + 1))
                    .context(i18n::ui().invalid_ai_response)?;
                review.push(json!({"file":id,"id":a.id,"text":a.text}));
                by_file.entry(id).or_default().push(a);
            }
            let mut verify = answer.verify;
            let mut require_test = answer.require_test;
            for (i, p, _) in batch.iter_mut() {
                let file = &files[*i];
                let mut ans = by_file.remove(&(*i + 1)).with_context(|| {
                    i18n::fmt!(round_stop, file.path, i18n::ui().invalid_ai_response)
                })?;
                ans.sort_unstable_by_key(|a| a.id);
                if partial && ans.iter().any(|a| a.text.is_null()) && answer.edits.is_empty() {
                    let mut why = ans
                        .iter()
                        .filter(|a| a.text.is_null())
                        .map(|a| validate::detail(&a.reason))
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    if why.is_empty() {
                        why = i18n::ui().ai_conflict_incomplete.into()
                    }
                    let solved = explain(&ans).unwrap_or_default();
                    if !solved.is_empty() {
                        why.push_str(&format!(" ({solved})"))
                    }
                    plan.explanations[*i] = why;
                    continue;
                }
                verify |= validate::risky(p, &ans);
                require_test |= validate::conversion(p, &ans);
                for edit in answer.edits.iter().filter(|e| e.source == *i + 1) {
                    ensure!(
                        p.iter().any(|v| {
                            let b = &v.block;
                            [b.before, b.left, b.right]
                                .iter()
                                .any(|s| validate::mentions(s, &edit.symbol))
                        }),
                        i18n::ui().unrelated_edit
                    );
                }
                plan.resolved[*i] = replace(file, std::mem::take(p), &ans, &mut plan.notes)
                    .map_err(|e| anyhow::anyhow!(i18n::fmt!(round_stop, file.path, e)))?;
                if plan.resolved[*i].is_none() {
                    // Discard all proposals, including related edits. Do not
                    // spend another request on a round that cannot be applied.
                    if files.len() == 1 && answer.edits.is_empty() {
                        return Ok(plan);
                    }
                    anyhow::bail!(i18n::fmt!(
                        round_stop,
                        file.path,
                        i18n::ui().ai_conflict_incomplete
                    ))
                }
                let Some(explanation) = explain(&ans) else {
                    if partial && answer.edits.is_empty() {
                        plan.resolved[*i] = None;
                        plan.explanations[*i] = i18n::ui().incomplete_decision.into();
                        continue;
                    }
                    anyhow::bail!(i18n::fmt!(
                        round_stop,
                        file.path,
                        i18n::ui().incomplete_decision
                    ));
                };
                activity(FileProgress::Solved(file.path.into(), explanation.clone()));
                plan.outcomes[*i] = ans
                    .iter()
                    .filter(|a| a.text.is_string())
                    .filter_map(|a| a.decision.outcome())
                    .collect();
                plan.explanations[*i] = explanation;
            }
            ensure!(by_file.is_empty(), i18n::ui().invalid_ai_response);
            for e in &answer.edits {
                let (i, _, _) = batch
                    .iter()
                    .find(|(i, _, _)| *i + 1 == e.source)
                    .context(i18n::ui().invalid_ai_response)?;
                let src = plan.resolved[*i]
                    .as_ref()
                    .context(i18n::ui().invalid_ai_response)?;
                validate::edit(e, src, &evidence)?;
                require_test |= validate::scale(&e.old, &e.new);
            }
            plan.require_test |= require_test;
            if verify || !answer.edits.is_empty() || require_test {
                ensure!(
                    (partial && answer.edits.is_empty())
                        || batch.iter().all(|(i, _, _)| plan.resolved[*i].is_some()),
                    i18n::ui().unresolved_related_edits
                );
                let data = format!(
                    r#"{{"input":{request},"answers":{},"edits":{}}}"#,
                    serde_json::to_string(&review)?,
                    serde_json::to_string(&answer.edits)?
                );
                self.review(&data)?;
                plan.verify = true;
                plan.notes
                    .push(i18n::ui().related_changes_passed_ai_review.into());
            }
            if many {
                let targets = batch
                    .iter()
                    .map(|(i, _, _)| json!({"file":i+1,"path":files[*i].path}))
                    .collect::<Vec<_>>();
                let related = evidence
                    .iter()
                    .filter(|r| answer.edits.iter().any(|e| e.file == r.file))
                    .map(|r| json!({"file":r.file,"path":r.path}))
                    .collect::<Vec<_>>();
                checks.push(json!({"files":targets,"answers":review,"edits":answer.edits,"related":related}));
            }
            plan.edits.extend(answer.edits);
            start = end;
        }
        if checks.len() > 1 {
            self.check_groups(&checks)?;
            plan.notes
                .push(i18n::ui().cross_group_changes_checked.into());
        }
        Ok(plan)
    }
    fn review(&mut self, data: &str) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Verdict {
            ok: bool,
            reason: String,
        }
        (self.progress)(i18n::ui().checking_behavior_and_call_sites.into());
        let v: Verdict = self.ask(i18n::output_language().catalog().ai_output_review, data)?;
        let why = validate::detail(&v.reason);
        ensure!(
            v.ok && !why.trim().is_empty(),
            i18n::fmt!(review_failed_conflicts_preserved, why)
        );
        Ok(())
    }
}

pub fn resolve(
    model: &dyn ModelProvider,
    file: &ConflictText<'_>,
    stop: &Stop<'_>,
) -> Result<Option<String>> {
    if parts(file).is_none() {
        return Ok(None);
    }
    let mut solver = Solver {
        model,
        stop,
        progress: &|_| {},
        usage: &mut Usage::default(),
    };
    Ok(solver
        .solve(std::slice::from_ref(file), |_| Ok(vec![]))?
        .resolved
        .pop()
        .flatten())
}

pub fn validate_candidate(path: &str, text: &str) -> Result<()> {
    validate::candidate(path, text)
}

//! A proposal owns only validated, complete files. A failed file never
//! produces a stage operation, even if individual hunks were understood.
use super::*;

#[derive(Default)]
pub(super) struct Proposals {
    pub writes: Vec<WriteFile>,
    pub notes: Vec<String>,
    pub skipped: Vec<(String, String)>,
    pub dependencies: Vec<(String, Vec<u8>)>,
}
impl Proposals {
    fn skip(&mut self, path: &str, why: &str, event: &dyn Fn(ConflictActivity)) {
        let reason = why.chars().take(500).collect::<String>();
        self.skipped.push((path.into(), reason.clone()));
        event(ConflictActivity::Skipped(path.into(), reason))
    }
}
impl Input {
    pub(super) fn has_pointer(&self) -> bool {
        self.objects
            .iter()
            .chain([&self.disk])
            .any(|v| v.starts_with(b"version https://git-lfs."))
    }
    fn text(&self, sides: &'static str) -> Option<ai::ConflictText<'_>> {
        let plain = |bytes: &Vec<u8>| !bytes.contains(&0);
        if !self.file.mergeable()
            || self.has_pointer()
            || !plain(&self.disk)
            || !self.objects.iter().all(plain)
        {
            return None;
        }
        let current = std::str::from_utf8(&self.disk).ok()?;
        if !current
            .lines()
            .any(|s| s.trim_start_matches('\u{feff}').starts_with("<<<<<<<"))
        {
            return None;
        }
        Some(ai::ConflictText {
            path: &self.file.path,
            current,
            sides,
            stages: [
                std::str::from_utf8(&self.objects[0]).ok()?,
                std::str::from_utf8(&self.objects[1]).ok()?,
                std::str::from_utf8(&self.objects[2]).ok()?,
            ],
        })
    }
}
pub(super) fn collect(
    round: &Round,
    library: &mut lookup::Library<'_>,
    solver: &mut ai::Solver<'_>,
    event: &dyn Fn(ConflictActivity),
    preview: bool,
    checks: &Verification,
    c: &Cancel,
) -> Result<Proposals> {
    let mut out = Proposals::default();
    for (path, why) in &round.skipped {
        out.skip(path, why, event)
    }
    let mut texts = Vec::new();
    let mut binary = Vec::new();
    let sides = round.phase().1;
    for f in &round.inputs {
        if let Some(text) = f.text(sides) {
            texts.push((f, text))
        } else if preview {
            binary.push(f)
        } else {
            bail!(i18n::fmt!(unsupported_conflict_content, f.file.path))
        }
    }
    let mut unity_checked = false;
    let mut verify = round.inputs.len() >= ai::GROUP_AT;
    let mut need_tests = false;
    // Keep the model's normal cross-file reasoning. Only isolate a failed group.
    let mut batches = Vec::new();
    if !texts.is_empty() {
        batches.push(texts.as_slice())
    }
    while let Some(group) = batches.pop() {
        let files = group.iter().map(|(_, text)| *text).collect::<Vec<_>>();
        let attempt = (|| -> Result<_> {
            let plan = solver.solve_batch(
                &files,
                |q| {
                    let result = library.query(q)?;
                    for r in &result {
                        event(ConflictActivity::Lookup(r.path.clone()))
                    }
                    Ok(result)
                },
                |v| {
                    if !matches!(v, ai::FileProgress::Solved(..)) {
                        event(ConflictActivity::File(v))
                    }
                },
                preview,
            )?;
            ensure!(
                !plan.require_test || checks.checker.is_some(),
                i18n::ui().project_validation_required
            );
            let repairs = library.repairs(&plan.edits)?;
            ensure!(
                repairs
                    .iter()
                    .all(|r| !out.writes.iter().any(|w| w.name == r.name)),
                i18n::ui().duplicate_edit_target
            );
            let mut writes = Vec::new();
            let mut asset_checked = false;
            let mut plan = plan;
            for (((f, _), value), explanation) in group
                .iter()
                .zip(&mut plan.resolved)
                .zip(&mut plan.explanations)
            {
                let Some(text) = value.take() else { continue };
                let w = WriteFile {
                    name: f.file.path.clone(),
                    old: f.disk.clone(),
                    new: text.into_bytes(),
                    explanation: std::mem::take(explanation),
                    preview: None,
                    conflict: true,
                    worktree_only: false,
                };
                match checks.asset(library.repo, f, &w, c, solver.progress) {
                    Ok(v) => {
                        asset_checked |= v;
                        writes.push(w)
                    }
                    Err(e) if preview && repairs.is_empty() && !c.cancelled() => {
                        *explanation = e.to_string()
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok((plan, repairs, writes, asset_checked))
        })();
        let (plan, repairs, writes, asset_checked) = match attempt {
            Ok(p) => p,
            Err(e) if preview && !(solver.stop)() => {
                if group.len() > 1 {
                    let (first, last) = group.split_at(group.len() / 2);
                    batches.push(last);
                    batches.push(first);
                } else {
                    out.skip(&group[0].0.file.path, &e.to_string(), event)
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        verify |= plan.verify;
        need_tests |= plan.require_test;
        out.notes.extend(plan.notes);
        unity_checked |= asset_checked;
        for ((f, _), why) in group.iter().zip(plan.explanations) {
            if !writes.iter().any(|w| w.name == f.file.path) {
                ensure!(
                    preview,
                    i18n::fmt!(round_stop, f.file.path, i18n::ui().ai_conflict_incomplete)
                );
                out.skip(&f.file.path, &why, event);
            }
        }
        for w in writes {
            event(ConflictActivity::File(ai::FileProgress::Solved(
                w.name.clone(),
                w.explanation.clone(),
            )));
            out.writes.push(w);
        }
        for w in &repairs {
            event(ConflictActivity::Related(w.name.clone()))
        }
        out.writes.extend(repairs);
    }
    // Let generated data consume previously validated source candidates.
    binary.sort_by_key(|f| !f.file.path.to_ascii_lowercase().ends_with(".xlsx"));
    for f in binary {
        let name = &f.file.path;
        event(ConflictActivity::File(ai::FileProgress::Reading(
            name.clone(),
        )));
        match artifacts::solve(f, round, &mut out, library, solver, event).and_then(|file| {
            unity_checked |= checks.asset(library.repo, f, &file, c, solver.progress)?;
            Ok(file)
        }) {
            Ok(file) => {
                event(ConflictActivity::File(ai::FileProgress::Solved(
                    name.clone(),
                    file.explanation.clone(),
                )));
                out.writes.push(file);
            }
            Err(e) if !(solver.stop)() => out.skip(name, &e.to_string(), event),
            Err(e) => return Err(e),
        }
    }
    ensure!(!(solver.stop)(), i18n::ui().ai_processing_stopped);
    (solver.progress)(i18n::ui().checking_scope_and_file_contents.into());
    if !out.writes.is_empty() {
        let result = checks.run(
            library.repo,
            &out.writes,
            verify || need_tests,
            unity_checked,
            c,
            solver.progress,
        )?;
        (solver.progress)(result.clone());
        out.notes.push(result);
    }
    out.dependencies.extend(library.dependencies());
    Ok(out)
}

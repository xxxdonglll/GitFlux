use super::{
    Action, Cancel, Repository, Status,
    pull::{Phase, Pull, safe_path},
};
use ai_core::ModelProvider;
use anyhow::{Context, Result, bail, ensure};
use git_model::Unmerged;
use std::{collections::BTreeSet, fs, io::Write};
mod limits;
mod rehearsal;
use ai_core::RepoAccess;
pub use rehearsal::{ConflictActivity, ConflictPreview, PreviewOptions};
use rehearsal::{PlannedRound, Trial};
mod lookup;
mod message;
pub use message::{PendingMessage, append_resolutions, preserve_resolutions};
mod transaction;
mod verification;
pub use verification::Verification;
pub struct WriteFile {
    name: String,
    old: String,
    new: String,
    conflict: bool,
    worktree_only: bool,
    explanation: String,
}

struct Input {
    file: Unmerged,
    disk: String,
    objects: [String; 3],
}
struct Round {
    pull: Option<Pull>,
    message: Option<PendingMessage>,
    status: Status,
    inputs: Vec<Input>,
}
impl Round {
    fn check_operation(&self, repo: &Repository) -> Result<()> {
        match &self.pull {
            Some(pull) => ensure!(&repo.pull_state()? == pull, i18n::ui().ai_snapshot_changed),
            None => ensure!(!repo.pull_pending(), i18n::ui().ai_snapshot_changed),
        }
        ensure!(
            PendingMessage::capture(repo, &self.status)? == self.message,
            i18n::ui().ai_snapshot_changed
        );
        Ok(())
    }
    fn phase(&self) -> (&'static str, &'static str) {
        match self.status.operation.as_deref() {
            Some("merge") => (
                i18n::ui().merge,
                i18n::output_language().catalog().merge_sides,
            ),
            Some("rebase") => (
                i18n::ui().rebase,
                i18n::output_language().catalog().rebase_sides,
            ),
            Some("cherry-pick") => (
                i18n::ui().cherry_pick,
                i18n::output_language().catalog().cherry_pick_sides,
            ),
            Some("revert") => (
                i18n::ui().revert,
                i18n::output_language().catalog().revert_sides,
            ),
            _ if self.pull.is_some() => (
                i18n::ui().restore_local_changes,
                i18n::output_language().catalog().restore_sides,
            ),
            _ => (
                i18n::ui().file_conflict,
                i18n::output_language().catalog().apply_sides,
            ),
        }
    }
}

/// Keep successfully applied draft notes even if a subsequent step fails.
pub struct ConflictReport {
    pub result: Result<String>,
    pub draft: Vec<String>,
}

struct SolveSession<'a> {
    pull: Option<&'a str>,
    expected: Option<&'a Status>,
    draft: Vec<String>,
    trial: Option<Trial<'a>>,
}
impl Repository {
    pub fn generate_message(
        &self,
        status: &Status,
        amend: bool,
        model: &dyn ModelProvider,
        c: &Cancel,
    ) -> Result<ai::Summary> {
        self.generate_with_rules(status, amend, &Default::default(), model, c)
    }
    pub fn generate_with_rules(
        &self,
        status: &Status,
        amend: bool,
        rules: &ai_core::rules::CommitRules,
        model: &dyn ModelProvider,
        c: &Cancel,
    ) -> Result<ai::Summary> {
        let prepared = self.prepare_message(status, amend, rules, c)?;
        let result = prepared.generate(model, &|| c.cancelled())?;
        git_read::verify_commit(&self.git, status)?;
        ensure!(!c.cancelled(), i18n::ui().generation_stopped);
        Ok(result)
    }

    pub fn prepare_message(
        &self,
        status: &Status,
        amend: bool,
        rules: &ai_core::rules::CommitRules,
        c: &Cancel,
    ) -> Result<ai::Prepared> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        git_read::verify_commit(&self.git, status)?;
        ensure!(
            amend || !status.staged.is_empty(),
            i18n::ui().no_staged_changes
        );
        let git = self.git.clone();
        let stop = c.clone();
        let rules = rules.clone();
        let prepared = self
            .git
            .staged_patch(status.head.as_deref(), amend, c, move |stream| {
                let mut remaining = 64 * 1024 * 1024usize;
                let mut reads = 256usize;
                ai::prepare_stream(
                    stream,
                    &rules,
                    |id| {
                        if stop.cancelled() {
                            return None;
                        }
                        if rules.full_analysis {
                            return git.local_blob(id, ai::WORKBOOK_BYTES, &stop).ok();
                        }
                        if remaining == 0 {
                            return None;
                        }
                        reads = reads.checked_sub(1)?;
                        let data = git
                            .local_blob(id, remaining.min(ai::WORKBOOK_BYTES), &stop)
                            .ok()?;
                        remaining = remaining.checked_sub(data.len())?;
                        Some(data)
                    },
                    &|| stop.cancelled(),
                )
            })?;
        self.verify_message(status, c)?;
        Ok(prepared)
    }
    pub fn analyze_message(
        &self,
        analysis: &mut ai::Analysis,
        access: RepoAccess,
        model: &dyn ModelProvider,
        c: &Cancel,
        progress: &mut impl FnMut(ai::AnalysisProgress),
    ) -> Result<ai::Summary> {
        let mut library = lookup::Library::for_commit(self, access, analysis.context_policy(), c);
        analysis.run_with_context(
            model,
            &|| c.cancelled(),
            progress,
            Some(&mut |term| {
                let q = ai::Query {
                    search: Some(term.to_owned()),
                    read: None,
                    version: None,
                    start: 0,
                    progress: None,
                };
                let mut data = library.query(&q)?;
                loop {
                    let text = serde_json::to_string(&data)?;
                    if text.len() <= 12_000 {
                        return Ok(text);
                    }
                    data.pop();
                }
            }),
        )
    }
    pub fn verify_message(&self, status: &Status, c: &Cancel) -> Result<()> {
        ensure!(!c.cancelled(), i18n::ui().generation_stopped);
        git_read::verify_commit(&self.git, status)?;
        ensure!(!c.cancelled(), i18n::ui().generation_stopped);
        Ok(())
    }
    pub fn active_pull(&self) -> Option<String> {
        if !self.pull_pending() {
            return None;
        }
        Some(self.pull_state().map(|t| t.id).unwrap_or_default())
    }
    fn conflict_input(&self, file: &Unmerged, c: &Cancel) -> Result<Input> {
        ensure!(
            file.modes
                .iter()
                .all(|m| matches!(m.as_str(), "100644" | "100755"))
                && file.modes[1] == file.modes[2],
            i18n::ui().manual_type_conflict
        );
        let path = safe_path(self.path(), &file.path)?;
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file() && !meta.permissions().readonly(),
            i18n::ui().ai_file_unwritable
        );
        ensure!(
            meta.len() <= limits::FILE_BYTES as u64,
            i18n::ui().file_exceeds_read_limit
        );
        let disk = fs::read_to_string(path)?;
        ensure!(!ai::sensitive(&disk), i18n::ui().sensitive_or_binary_file);
        let blobs = self
            .git
            .snapshot_blobs(&file.stages.each_ref().map(String::as_str), c)?;
        let mut blobs = blobs.into_iter();
        let mut take = || -> Result<String> {
            let data = blobs.next().context(i18n::ui().ai_snapshot_changed)?;
            ensure!(
                data.len() <= limits::FILE_BYTES,
                i18n::ui().file_exceeds_read_limit
            );
            let text = String::from_utf8(data)?;
            ensure!(!ai::sensitive(&text), i18n::ui().sensitive_or_binary_file);
            Ok(text)
        };
        Ok(Input {
            file: file.clone(),
            disk,
            objects: [take()?, take()?, take()?],
        })
    }
    fn round(&self, session: &SolveSession<'_>, c: &Cancel) -> Result<Round> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let status = self.tracked()?;
        ensure!(
            !c.cancelled() && (1..=512).contains(&status.conflicts),
            i18n::ui().no_conflicts_or_too_many_conflicts
        );
        if let Some(expected) = session.expected {
            ensure!(
                expected.head == status.head
                    && expected.branch == status.branch
                    && expected.operation == status.operation
                    && expected.unmerged == status.unmerged
                    && expected.staged == status.staged
                    && expected.index_entries == status.index_entries,
                i18n::ui().ai_snapshot_changed
            );
        }
        let pull = if let Some(id) = session.pull {
            let state = self.pull_state()?;
            ensure!(
                state.id == id && Self::staged_keys(&status) == state.staged,
                i18n::ui().conflicts_or_index_changed_check_this_pull
            );
            if state.phase == Phase::Conflict {
                ensure!(
                    status.operation.is_none()
                        && status.head == state.integrated
                        && status.branch == state.branch,
                    i18n::ui().recovery_target_changed
                );
            } else {
                ensure!(
                    state.phase == Phase::Integrate
                        && state.operation_head.as_deref()
                            == Some(&self.verify_pull_op(&state, &status)?),
                    i18n::ui().operation_target_changed
                );
            }
            Some(state)
        } else {
            ensure!(!self.pull_pending(), i18n::ui().ai_snapshot_changed);
            None
        };
        let message = PendingMessage::capture(self, &status)?;
        let mut inputs = vec![];
        let mut budget = 0;
        let mut ignored = BTreeSet::new();
        for chunk in status.unmerged.chunks(limits::BATCH_FILES) {
            ignored.extend(lookup::ignored(
                self,
                &chunk.iter().map(|u| u.path.as_str()).collect::<Vec<_>>(),
                c,
            )?);
        }
        ensure!(
            status.unmerged.len() == status.conflicts,
            i18n::ui().ai_snapshot_changed
        );
        for f in &status.unmerged {
            let stopped = |reason: &str| i18n::fmt!(round_stop, f.path, reason);
            ensure!(
                lookup::allowed(&f.path) && !ignored.contains(&f.path),
                stopped(i18n::ui().ai_conflict_path)
            );
            if c.cancelled() {
                bail!(i18n::ui().ai_processing_stopped)
            }
            let data = self
                .conflict_input(f, c)
                .map_err(|e| anyhow::anyhow!(stopped(&e.to_string())))?;
            budget += data.disk.len() + data.objects.iter().map(String::len).sum::<usize>();
            ensure!(
                budget <= limits::INPUT_BYTES,
                stopped(i18n::ui().conflict_input_too_large_resolve_manually)
            );
            inputs.push(data);
        }
        Ok(Round {
            pull,
            message,
            status,
            inputs,
        })
    }
    fn disk_matches(&self, f: &Input) -> Result<bool> {
        Ok(fs::read(safe_path(self.path(), &f.file.path)?)? == f.disk.as_bytes())
    }
    fn apply_round(
        &self,
        round: &Round,
        writes: &[WriteFile],
        library: &lookup::Library<'_>,
        notes: &[String],
        draft: &mut Vec<String>,
        c: &Cancel,
    ) -> Result<(bool, String)> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        round.check_operation(self)?;
        ensure!(
            self.tracked()? == round.status,
            i18n::ui().ai_snapshot_changed
        );
        for f in &round.inputs {
            ensure!(
                self.disk_matches(f)?,
                i18n::fmt!(round_stop, f.file.path, i18n::ui().ai_snapshot_changed)
            )
        }
        if let Some(state) = &round.pull
            && !state.restoring()
        {
            ensure!(
                Some(self.verify_pull_op(state, &round.status)?) == state.operation_head,
                i18n::ui().ai_snapshot_changed
            );
        }
        let summary = format!(
            "{} · {}",
            writes
                .iter()
                .map(|f| if f.conflict {
                    f.name.clone()
                } else {
                    i18n::fmt!(related_fix, f.name)
                })
                .collect::<Vec<_>>()
                .join("、"),
            notes.join(" · ")
        );
        ensure!(!writes.is_empty(), i18n::fmt!(no_safe_resolutions, summary));
        let current = transaction::apply(self, round, writes, library, c)?;
        let entries: Vec<_> = writes
            .iter()
            .map(|w| {
                format!(
                    "- {}{}{}",
                    w.name,
                    i18n::output_language().catalog().ai_output_space,
                    w.explanation
                )
            })
            .collect();
        if let Some(message) = &round.message {
            if let Err(e) = message.append(self, &current, &entries) {
                draft.extend(entries);
                bail!(i18n::fmt!(conflict_message_failed, e));
            }
        } else {
            draft.extend(entries);
        }
        let Some(mut state) = round.pull.clone() else {
            let next = if current.conflicts > 0 {
                i18n::fmt!(remaining_conflicts, current.conflicts)
            } else if current.operation.is_some() {
                i18n::ui().continue_after_resolution.to_owned()
            } else {
                i18n::ui().review_changes_and_commit_manually.to_owned()
            };
            return Ok((false, i18n::fmt!(resolution_staged, summary, next)));
        };
        state.staged = Self::staged_keys(&current);
        ensure!(
            current.conflicts == 0,
            i18n::fmt!(partial_resolution, summary)
        );
        ensure!(
            !c.cancelled() && current == self.tracked()? && self.pull_state()? == state,
            i18n::ui().ai_snapshot_changed
        );
        let msg = if state.restoring() {
            self.restore_staging(&mut state)?
        } else {
            ensure!(
                Some(self.verify_pull_op(&state, &current)?) == state.operation_head,
                i18n::ui().ai_snapshot_changed
            );
            ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
            ensure!(
                !state.rebase || !current.staged.is_empty(),
                i18n::ui().rebase_would_create_an_empty_commit_review
            );
            let result = self.git.advance_pull(&Action::Continue(
                current
                    .operation
                    .clone()
                    .context(i18n::ui().ai_snapshot_changed)?,
            ));
            if c.cancelled() && self.tracked()?.conflicts == 0 {
                bail!(i18n::ui().recovery_paused)
            }
            match self.after_git(&mut state, result) {
                Ok(m) => m,
                Err(_) if self.tracked()?.conflicts > 0 => return Ok((true, summary)),
                Err(e) => return Err(e),
            }
        };
        Ok((false, format!("{summary} · {msg}")))
    }
    pub fn solve_pull(
        &self,
        id: &str,
        model: &dyn ModelProvider,
        c: &Cancel,
        progress: impl Fn(String),
    ) -> Result<String> {
        self.solve_checked(id, model, c, progress, &Verification::default())
    }
    pub fn solve_checked(
        &self,
        id: &str,
        model: &dyn ModelProvider,
        c: &Cancel,
        progress: impl Fn(String),
        checks: &Verification,
    ) -> Result<String> {
        self.solve_rounds(
            &mut SolveSession {
                pull: Some(id),
                expected: None,
                draft: vec![],
                trial: None,
            },
            model,
            c,
            progress,
            checks,
        )
    }

    pub fn solve_conflicts(
        &self,
        expected: &Status,
        pull: Option<&str>,
        model: &dyn ModelProvider,
        c: &Cancel,
        progress: impl Fn(String),
        checks: &Verification,
    ) -> ConflictReport {
        let mut session = SolveSession {
            pull,
            expected: Some(expected),
            draft: vec![],
            trial: None,
        };
        let result = self.solve_rounds(&mut session, model, c, progress, checks);
        ConflictReport {
            result,
            draft: session.draft,
        }
    }

    fn solve_rounds(
        &self,
        session: &mut SolveSession<'_>,
        model: &dyn ModelProvider,
        c: &Cancel,
        progress: impl Fn(String),
        checks: &Verification,
    ) -> Result<String> {
        let mut history = vec![];
        let mut steps = BTreeSet::new();
        let mut usage = ai::Usage::default();
        let started = std::time::Instant::now();
        for index in 0..limits::MAX_ROUNDS {
            let round = self.round(session, c)?;
            session.expected = None;
            let (phase, sides) = round.phase();
            ensure!(
                steps.insert((
                    phase,
                    round.pull.as_ref().and_then(|p| p.operation_head.clone()),
                    round.status.head.clone()
                )),
                i18n::ui().no_progress_resolving_conflicts_stopped
            );
            let report = |s: String| progress(format!("{phase} · {s}"));
            let observer = session.trial.as_ref().map(|t| t.observer);
            let event = |e| {
                if let Some(f) = observer {
                    f(e)
                }
            };
            event(ConflictActivity::Round(
                index + 1,
                round.inputs.len(),
                phase,
            ));
            let mut library = lookup::Library::new(self, &round, c);
            if let Some(t) = &session.trial {
                library.access = t.access;
                library.source = t.source;
            }
            let files = round
                .inputs
                .iter()
                .map(|input| ai::ConflictText {
                    path: &input.file.path,
                    sides,
                    current: &input.disk,
                    stages: input.objects.each_ref().map(String::as_str),
                })
                .collect::<Vec<_>>();
            let mut solver = ai::Solver {
                model,
                stop: &|| c.cancelled() || started.elapsed().as_secs() >= 1800,
                progress: &report,
                usage: &mut usage,
            };
            let mut plan = solver.solve_observed(
                &files,
                |q| {
                    let results = library.query(q)?;
                    for r in &results {
                        event(ConflictActivity::Lookup(r.path.clone()))
                    }
                    Ok(results)
                },
                |v| event(ConflictActivity::File(v)),
            )?;
            ensure!(
                plan.resolved.len() == files.len() && plan.explanations.len() == files.len(),
                i18n::ui().ai_conflict_incomplete
            );
            let mut writes = Vec::new();
            for ((input, result), explanation) in round
                .inputs
                .iter()
                .zip(plan.resolved)
                .zip(plan.explanations)
            {
                let new = result.with_context(|| {
                    i18n::fmt!(
                        round_stop,
                        input.file.path,
                        i18n::ui().ai_conflict_incomplete
                    )
                })?;
                writes.push(WriteFile {
                    name: input.file.path.clone(),
                    old: input.disk.clone(),
                    new,
                    conflict: true,
                    worktree_only: false,
                    explanation,
                });
            }
            let repairs = library.repairs(&plan.edits)?;
            for w in &repairs {
                event(ConflictActivity::Related(w.name.clone()))
            }
            writes.extend(repairs);
            report(i18n::ui().checking_scope_and_file_contents.into());
            if !writes.is_empty() {
                ensure!(
                    !plan.require_test || checks.checker.is_some(),
                    i18n::ui().project_validation_required
                );
                let result = checks.run(self, &round, &writes, plan.verify, c, &report)?;
                report(result.clone());
                plan.notes.push(result);
            }
            let dry = session
                .trial
                .as_ref()
                .is_some_and(|t| std::ptr::eq(t.source, self));
            let (more, summary) = if dry {
                // The last (or only) step needs no Git mutation to produce a preview.
                library.check(&BTreeSet::new())?;
                (false, plan.notes.join(" · "))
            } else {
                let result = self.apply_round(
                    &round,
                    &writes,
                    &library,
                    &plan.notes,
                    &mut session.draft,
                    c,
                )?;
                if session.trial.is_some() && rehearsal::manual_rebase(&round) {
                    (self.advance_preview_rebase()?, result.1)
                } else {
                    result
                }
            };
            let summary = if session.trial.is_some() {
                plan.notes.join(" · ")
            } else {
                summary
            };
            if let Some(t) = &mut session.trial {
                ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
                t.rounds.push(PlannedRound::new(
                    &round,
                    writes,
                    plan.notes,
                    library.dependencies(),
                ));
            }
            history.push(format!("{phase} · {summary}"));
            if !more {
                let metering = if usage.metered == usage.requests {
                    format!("{} tokens", usage.tokens)
                } else {
                    i18n::fmt!(
                        metered_requests_tokens,
                        usage.metered,
                        usage.requests,
                        usage.tokens
                    )
                };
                history.push(i18n::fmt!(
                    requests_ki_b_s,
                    metering,
                    usage.requests,
                    usage.bytes.div_ceil(1024),
                    started.elapsed().as_secs_f32()
                ));
                return Ok(history.join("\n"));
            }
        }
        bail!(i18n::fmt!(conflict_round_limit, limits::MAX_ROUNDS))
    }
}

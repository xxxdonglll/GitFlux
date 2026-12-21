use super::{
    Action, Cancel, Repository, Status,
    pull::{Phase, Pull, safe_path},
};
use ai_core::ModelProvider;
use anyhow::{Context, Result, bail, ensure};
use git_model::Unmerged;
use std::{collections::BTreeSet, fs, io::Write};
mod limits;
mod lookup;
mod message;
pub use message::{PendingMessage, append_resolutions, preserve_resolutions};
mod transaction;
mod verification;
pub use verification::Verification;
struct WriteFile {
    name: String,
    old: String,
    new: String,
    conflict: bool,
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
}
impl Repository {
    pub fn generate_message(
        &self,
        status: &Status,
        amend: bool,
        model: &dyn ModelProvider,
        c: &Cancel,
    ) -> Result<ai::Summary> {
        let patch = {
            let _guard = self
                .lock
                .lock()
                .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
            git_read::verify_commit(&self.git, status)?;
            ensure!(
                amend || !status.staged.is_empty(),
                i18n::ui().no_staged_changes
            );
            let patch = self.git.staged_patch(status.head.as_deref(), amend, c)?;
            git_read::verify_commit(&self.git, status)?;
            patch
        };
        let result = ai::summarize(model, &patch, &|| c.cancelled())?;
        git_read::verify_commit(&self.git, status)?;
        ensure!(!c.cancelled(), i18n::ui().generation_stopped);
        Ok(result)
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
            meta.is_file()
                && meta.len() <= limits::FILE_BYTES as u64
                && !meta.permissions().readonly(),
            i18n::ui().manual_resolution_needed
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
            Ok(String::from_utf8(data)?)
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
        for f in &status.unmerged {
            if !lookup::allowed(&f.path) || ignored.contains(&f.path) {
                continue;
            }
            if c.cancelled() {
                bail!(i18n::ui().ai_processing_stopped)
            }
            if let Ok(data) = self.conflict_input(f, c) {
                budget += data.disk.len() + data.objects.iter().map(String::len).sum::<usize>();
                ensure!(
                    budget <= limits::INPUT_BYTES,
                    i18n::ui().conflict_input_too_large_resolve_manually
                );
                inputs.push(data);
            }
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
            ensure!(self.disk_matches(f)?, i18n::ui().ai_snapshot_changed)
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
        for _ in 0..limits::MAX_ROUNDS {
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
            let mut library = lookup::Library::new(self, &round, c);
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
            let mut plan = solver.solve(&files, |q| library.query(q))?;
            let mut writes = library.repairs(&plan.edits)?;
            for ((input, result), explanation) in round
                .inputs
                .iter()
                .zip(plan.resolved)
                .zip(plan.explanations)
            {
                if let Some(new) = result {
                    writes.push(WriteFile {
                        name: input.file.path.clone(),
                        old: input.disk.clone(),
                        new,
                        conflict: true,
                        explanation,
                    });
                }
            }
            for file in &round.status.unmerged {
                if !round
                    .inputs
                    .iter()
                    .any(|input| input.file.path == file.path)
                {
                    plan.notes
                        .push(i18n::fmt!(manual_review_required, file.path));
                }
            }
            report(i18n::ui().checking_scope_and_file_contents.into());
            if !writes.is_empty() {
                ensure!(
                    !plan.require_test || checks.checker.is_some(),
                    i18n::ui().project_validation_required
                );
                let result = checks.run(self, &round, &writes, plan.verify, c, &report)?;
                plan.notes.push(result);
            }
            let (more, summary) = self.apply_round(
                &round,
                &writes,
                &library,
                &plan.notes,
                &mut session.draft,
                c,
            )?;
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

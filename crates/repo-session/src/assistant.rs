use super::{
    Action, Cancel, Repository, Status,
    pull::{Phase, Pull, safe_path},
};
use ai_core::ModelProvider;
use anyhow::{Context, Result, bail, ensure};
use git_model::Unmerged;
use std::{collections::BTreeSet, fs, io::Write};
mod limits;
mod planning;
mod rehearsal;
use ai_core::RepoAccess;
pub use rehearsal::{
    CommitPolicy, ConflictActivity, ConflictPreview, NativePreviewOptions, PreviewOptions,
};
use rehearsal::{PlannedRound, Trial};
mod lookup;
mod message;
pub use message::{PendingMessage, append_resolutions, preserve_resolutions};
mod transaction;
mod verification;
pub use verification::Verification;
#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Modify,
    Create,
    Delete,
}
pub struct WriteFile {
    edit: EditKind,
    name: String,
    old: Vec<u8>,
    new: Vec<u8>,
    preview: Option<String>,
    conflict: bool,
    worktree_only: bool,
    explanation: String,
    outcomes: Vec<String>,
}

struct Input {
    file: Unmerged,
    disk: Vec<u8>,
    objects: [Vec<u8>; 3],
}
struct Round {
    pull: Option<Pull>,
    message: Option<PendingMessage>,
    status: Status,
    inputs: Vec<Input>,
    skipped: Vec<(String, String)>,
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
    /// Returned only when saving the pre-apply checkpoint failed before any write.
    pub retry_preview: Option<Box<ConflictPreview>>,
    pub result: Result<String>,
    pub draft: Vec<String>,
}

struct SolveSession<'a> {
    pull: Option<&'a str>,
    expected: Option<&'a Status>,
    draft: Vec<String>,
    trial: Option<Trial<'a>>,
}
fn entries(writes: &[WriteFile]) -> Vec<String> {
    let space = i18n::output_language().catalog().ai_output_space;
    writes
        .iter()
        .flat_map(|w| {
            w.explanation
                .lines()
                .map(move |s| format!("- {}{space}{s}", w.name))
        })
        .collect()
}

// Keep one short line per affected commit. Never infer a result from the
// rejected proposals, detailed reasoning, filenames or an Agent's final prose.
fn brief(writes: &[WriteFile]) -> String {
    let sep = i18n::output_language().catalog().ai_output_list;
    let mut chosen = vec![];
    for outcome in writes
        .iter()
        .filter(|w| w.conflict)
        .flat_map(|w| &w.outcomes)
    {
        let text = outcome.trim_end_matches(['。', '.']);
        if text.is_empty() || chosen.contains(&text) {
            continue;
        }
        if let Some(first) = chosen.first()
            && first.chars().count() + text.chars().count() > 90
        {
            continue;
        }
        chosen.push(text);
        if chosen.len() == 2 {
            break;
        }
    }
    chosen.join(sep)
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
    fn conflict_input(&self, file: &Unmerged, c: &Cancel, preview: bool) -> Result<Input> {
        // An add/add or modify/delete may be missing one Git stage. Only
        // regular files with unambiguous surviving modes can enter the tool.
        let regular = file.editable() && file.modes[1..].iter().any(|m| m != "000000");
        ensure!(
            regular
                && (preview || file.modes.iter().all(|m| m != "000000"))
                && (file.modes[1] == file.modes[2]
                    || file.modes[1..].iter().any(|m| m == "000000")),
            i18n::ui().manual_type_conflict
        );
        let path = safe_path(self.path(), &file.path)?;
        let cap = if preview {
            limits::PREVIEW_FILE_BYTES
        } else {
            limits::FILE_BYTES
        };
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file() && !meta.permissions().readonly(),
            i18n::ui().ai_file_unwritable
        );
        ensure!(meta.len() <= cap as u64, i18n::ui().file_exceeds_read_limit);
        let disk = fs::read(path)?;
        let mut objects = [Vec::new(), Vec::new(), Vec::new()];
        for (blob, id) in objects.iter_mut().zip(&file.stages) {
            if id.bytes().all(|b| b == b'0') {
                continue;
            }
            *blob = self.git.local_blob(id, cap, c)?;
        }
        for bytes in std::iter::once(&disk).chain(objects.iter()) {
            match std::str::from_utf8(bytes) {
                Ok(s) if !s.contains('\0') => {
                    ensure!(!ai::sensitive(s), i18n::ui().sensitive_or_binary_file)
                }
                _ if preview => bail!(i18n::ui().fallback_text_only),
                _ => bail!(i18n::ui().sensitive_or_binary_file),
            }
        }
        Ok(Input {
            file: file.clone(),
            disk,
            objects,
        })
    }
    fn round(
        &self,
        session: &SolveSession<'_>,
        c: &Cancel,
        access: Option<RepoAccess>,
    ) -> Result<Round> {
        self.capture_round(session, c, access, false)
    }
    fn capture_round(
        &self,
        session: &SolveSession<'_>,
        c: &Cancel,
        access: Option<RepoAccess>,
        native: bool,
    ) -> Result<Round> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let status = self.tracked()?;
        ensure!(
            !c.cancelled() && status.conflicts > 0 && (native || status.conflicts <= 512),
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
        // The native path uses the independent index, the on-disk bytes
        // and a repository stamp. Don't parse or budget built-in model inputs.
        if native {
            ensure!(
                status.unmerged.len() == status.conflicts,
                i18n::ui().ai_snapshot_changed
            );
            return Ok(Round {
                pull,
                message,
                status,
                inputs: vec![],
                skipped: vec![],
            });
        }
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
        let preview = access.is_some();
        let mut skipped = Vec::new();
        for f in &status.unmerged {
            ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
            let input = (|| -> Result<Input> {
                if let Some(reason) = rehearsal::protected::reason(f) {
                    bail!(reason)
                }
                ensure!(
                    lookup::allowed(&f.path)
                        && (!ignored.contains(&f.path) || access == Some(RepoAccess::All)),
                    i18n::ui().ai_conflict_path
                );
                let data = self.conflict_input(f, c, preview)?;
                let total =
                    budget + data.disk.len() + data.objects.iter().map(Vec::len).sum::<usize>();
                ensure!(
                    total <= limits::INPUT_BYTES,
                    i18n::ui().conflict_input_too_large_resolve_manually
                );
                budget = total;
                Ok(data)
            })();
            match input {
                Ok(data) => inputs.push(data),
                Err(e) if preview && !c.cancelled() => {
                    skipped.push((f.path.clone(), e.to_string()))
                }
                Err(e) => bail!(i18n::fmt!(round_stop, f.path, e)),
            }
        }
        Ok(Round {
            pull,
            message,
            status,
            inputs,
            skipped,
        })
    }
    fn disk_matches(&self, f: &Input) -> Result<bool> {
        Ok(fs::read(safe_path(self.path(), &f.file.path)?)? == f.disk)
    }
    #[allow(clippy::too_many_arguments)]
    fn apply_round(
        &self,
        round: &Round,
        policy: CommitPolicy,
        writes: &[WriteFile],
        library: &lookup::Library<'_>,
        notes: &[String],
        draft: &mut Vec<String>,
        c: &Cancel,
        before_write: impl FnOnce() -> Result<()>,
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
        if round.pull.is_some() {
            ensure!(
                !self.recovery_interrupted(),
                i18n::ui().recovery_interrupted
            );
        }
        rehearsal::protected::check_writes(self, writes, c)?;
        before_write()?;
        let current = transaction::apply(self, round, writes, library, c)?;
        let entries = if policy == CommitPolicy::ManualMerge {
            vec![format!("- {}", brief(writes))]
        } else {
            entries(writes)
        };
        if let Some(message) = &round.message {
            if let Err(e) = message.append(self, &current, &entries) {
                draft.extend(entries);
                bail!(i18n::fmt!(conflict_message_failed, e));
            }
        } else {
            draft.extend(entries);
        }
        if policy == CommitPolicy::ManualMerge && current.operation.as_deref() == Some("merge") {
            // transaction::apply already persisted the updated staged keys. The
            // user's Continue action owns the commit and any subsequent unstash.
            return Ok((false, i18n::ui().ai_ready_merge.into()));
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
        if current.conflicts > 0 {
            return Ok((false, i18n::fmt!(partial_resolution, summary)));
        }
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
        if policy == CommitPolicy::ManualMerge {
            return Ok((false, msg));
        }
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
            retry_preview: None,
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
            let round = self.round(session, c, session.trial.as_ref().map(|t| t.access))?;
            session.expected = None;
            let (phase, _) = round.phase();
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
                round.status.conflicts,
                phase,
            ));
            let mut library = lookup::Library::new(self, &round, c);
            if let Some(t) = &session.trial {
                library.access = t.access;
                library.source = t.source;
            }
            let mut solver = ai::Solver {
                model,
                stop: &|| c.cancelled() || started.elapsed().as_secs() >= 1800,
                progress: &report,
                usage: &mut usage,
            };
            let planning::Proposals {
                writes,
                mut notes,
                skipped,
                dependencies,
            } = planning::collect(
                &round,
                &mut library,
                &mut solver,
                &event,
                session.trial.is_some(),
                checks,
                c,
            )?;
            let partial = !skipped.is_empty();
            if partial {
                notes.push(i18n::fmt!(remaining_conflicts, skipped.len()));
            }
            let dry = session
                .trial
                .as_ref()
                .is_some_and(|t| std::ptr::eq(t.source, self));
            let (more, summary) = if dry || (partial && session.trial.is_some()) {
                // The last (or only) step needs no Git mutation to produce a preview.
                library.check(&BTreeSet::new())?;
                (false, notes.join(" · "))
            } else {
                let result = self.apply_round(
                    &round,
                    session
                        .trial
                        .as_ref()
                        .map_or(CommitPolicy::ContinuePull, |t| t.policy),
                    &writes,
                    &library,
                    &notes,
                    &mut session.draft,
                    c,
                    || {
                        // Direct solves are not user confirmations. Only legacy journals
                        // require their original automatic checkpoint.
                        if index == 0
                            && session.trial.is_none()
                            && let Some(pull) = &round.pull
                            && !pull.configurable_recovery
                        {
                            self.confirm_recovery(pull, "")?;
                            round.check_operation(self)?;
                        }
                        Ok(())
                    },
                )?;
                if session.trial.is_some() && rehearsal::manual_rebase(&round) {
                    (self.advance_preview_rebase()?, result.1)
                } else {
                    result
                }
            };
            let summary = if session.trial.is_some() {
                notes.join(" · ")
            } else {
                summary
            };
            if let Some(t) = &mut session.trial {
                ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
                t.rounds.push(PlannedRound::new(
                    &round,
                    writes,
                    notes,
                    dependencies,
                    skipped,
                ));
            }
            history.push(format!("{phase} · {summary}"));
            if !more {
                let metering = if usage.metered == 0 {
                    i18n::ui().ai_usage_unavailable.to_owned()
                } else if usage.metered == usage.requests {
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

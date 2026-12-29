//! A preview owns proposed bytes, never a live handle that can change the source.
//! Rehearse Git continuations with independent HEAD, index, operation files and refs.
use super::*;
use ring::digest::{Context as Hash, SHA256};
use std::path::{Path, PathBuf};

mod native;
pub(super) mod protected;
type Signature = (Vec<u8>, Vec<u8>);
pub use native::NativePreviewOptions;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommitPolicy {
    /// Compatibility with programmatic callers that request pull continuation.
    ContinuePull,
    /// Leave a merge staged for an explicit user commit. Rebase is a batch
    /// operation and requires a separate confirmation before replay.
    ManualMerge,
}
pub enum ConflictActivity {
    Round(usize, usize, &'static str),
    File(ai::FileProgress),
    Lookup(String),
    Related(String),
    Skipped(String, String),
    Status(String),
}
pub struct PreviewOptions<'a> {
    pub access: RepoAccess,
    pub checks: &'a Verification,
    pub model: &'a dyn ModelProvider,
    pub cancel: &'a Cancel,
    pub observer: &'a dyn Fn(ConflictActivity),
}
pub(super) struct Trial<'a> {
    pub policy: CommitPolicy,
    pub source: &'a Repository,
    pub access: RepoAccess,
    pub observer: &'a dyn Fn(ConflictActivity),
    pub rounds: Vec<PlannedRound>,
}
pub(super) struct PlannedRound {
    unmerged: Vec<Unmerged>,
    staged: Vec<String>,
    message: Option<PendingMessage>,
    writes: Vec<WriteFile>,
    notes: Vec<String>,
    dependencies: Vec<(String, Vec<u8>)>,
    skipped: Vec<(String, String)>,
}
impl PlannedRound {
    pub(super) fn new(
        round: &Round,
        writes: Vec<WriteFile>,
        notes: Vec<String>,
        dependencies: Vec<(String, Vec<u8>)>,
        skipped: Vec<(String, String)>,
    ) -> Self {
        Self {
            unmerged: round.status.unmerged.clone(),
            staged: Repository::staged_keys(&round.status),
            message: round.message.clone(),
            writes,
            notes,
            dependencies,
            skipped,
        }
    }
}
pub struct ConflictPreview {
    policy: CommitPolicy,
    root: PathBuf,
    initial: Round,
    access: RepoAccess,
    operation: (Vec<u8>, Vec<u8>),
    native: Option<ai_core::ConflictStamp>,
    rounds: Vec<PlannedRound>,
    summary: String,
}
impl ConflictPreview {
    pub fn is_rebase(&self) -> bool {
        self.initial.status.operation.as_deref() == Some("rebase")
    }
    pub fn can_auto_apply(&self) -> bool {
        self.policy == CommitPolicy::ManualMerge
            && self.can_apply()
            && matches!(
                self.initial.status.operation.as_deref(),
                None | Some("merge")
            )
    }
    pub fn outcomes(&self) -> impl Iterator<Item = (usize, String)> + '_ {
        self.rounds
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.writes.is_empty())
            .map(|(i, r)| (i + 1, brief(&r.writes)))
    }
    fn applied_summary(&self, last: &str) -> String {
        let solved = self.files().filter(|f| f.3).count();
        let mut lines = vec![i18n::fmt!(ai_written_count, solved)];
        lines.extend(self.outcomes().map(|(_, summary)| summary));
        if !self.skipped().is_empty() {
            lines.push(i18n::fmt!(remaining_conflicts, self.skipped().len()));
            for (path, why) in self.skipped().iter().take(3) {
                lines.push(format!(
                    "{path} · {}",
                    why.lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(150)
                        .collect::<String>()
                ));
            }
        } else if self.is_rebase() {
            lines.push(i18n::ui().ai_rebase_done.into());
        } else if self.initial.status.operation.as_deref() == Some("merge") {
            lines.push(i18n::ui().ai_ready_merge.into());
        } else if self.initial.pull.is_some() {
            lines.push(last.to_owned());
        } else if self.initial.status.operation.is_some() {
            lines.push(i18n::ui().continue_after_resolution.into());
        }
        lines.join("\n")
    }
    /// Only new GitFlux pulls consult the user's preference.
    pub fn uses_recovery_setting(&self) -> bool {
        self.initial
            .pull
            .as_ref()
            .is_some_and(|p| p.configurable_recovery)
    }
    pub fn needs_recovery(&self, enabled: bool) -> bool {
        self.initial
            .pull
            .as_ref()
            .is_some_and(|p| enabled || !p.configurable_recovery)
    }
    pub fn summary(&self) -> &str {
        &self.summary
    }
    pub fn completed_prefix(&self) -> Option<usize> {
        let last = self.rounds.last()?;
        (self.rounds.len() > 1 && !last.skipped.is_empty() && last.writes.is_empty())
            .then(|| self.rounds.len() - 1)
    }
    pub fn rounds(&self) -> usize {
        self.rounds.len()
    }
    pub fn files(&self) -> impl Iterator<Item = (usize, usize, &str, bool, &str)> {
        self.rounds.iter().enumerate().flat_map(|(i, r)| {
            r.writes
                .iter()
                .enumerate()
                .map(move |(j, w)| (i, j, w.name.as_str(), w.conflict, w.explanation.as_str()))
        })
    }
    pub fn skipped(&self) -> &[(String, String)] {
        self.rounds
            .last()
            .map(|r| r.skipped.as_slice())
            .unwrap_or_default()
    }
    pub fn can_apply(&self) -> bool {
        self.rounds.iter().any(|r| !r.writes.is_empty())
    }
    pub fn diff(&self, i: usize, j: usize) -> Option<String> {
        let w = self.rounds.get(i)?.writes.get(j)?;
        if let Some(detail) = &w.preview {
            return Some(detail.clone());
        }
        let diff = similar::TextDiff::configure()
            .timeout(std::time::Duration::from_millis(100))
            .diff_lines(
                std::str::from_utf8(&w.old).ok()?,
                std::str::from_utf8(&w.new).ok()?,
            );
        Some(diff.unified_diff().context_radius(3).to_string())
    }
    fn validate(&self, repo: &Repository, c: &Cancel) -> Result<()> {
        let stale = i18n::ui().ai_stale_preview;
        ensure!(
            self.root == repo.path()
                && !c.cancelled()
                && self.initial.status == repo.tracked()?
                && self.operation == operation(repo, None, c)?,
            stale
        );
        if let Some(stamp) = &self.native {
            stamp.verify(&repo.native_stamp(self.access, c)?)?;
        }
        self.initial.check_operation(repo)?;
        for f in &self.initial.inputs {
            ensure!(repo.disk_matches(f)?, stale)
        }
        ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
        Ok(())
    }
}
// No git config, executable hooks, shared worktree pointers, or object writes to the source.
fn operation(repo: &Repository, dest: Option<&Path>, c: &Cancel) -> Result<Signature> {
    Ok(inspect(repo, dest, c)?.0)
}
fn inspect(
    repo: &Repository,
    dest: Option<&Path>,
    c: &Cancel,
) -> Result<(Signature, protected::Paths)> {
    let root = repo.git.git_dir();
    let mut digest = Hash::new(&SHA256);
    let mut names: Vec<String> = [
        "HEAD",
        "ORIG_HEAD",
        "MERGE_HEAD",
        "MERGE_MSG",
        "MERGE_MODE",
        "AUTO_MERGE",
        "REBASE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "gitflux-pull.json",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    for dir in ["rebase-merge", "sequencer"] {
        let p = safe_path(root, dir)?;
        if !p.try_exists()? {
            continue;
        }
        for item in p.read_dir()? {
            let entry = item?;
            let file = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!(i18n::ui().unsupported_path))?;
            names.push(format!("{dir}/{file}"));
        }
    }
    names.sort();
    for name in names {
        ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
        let p = safe_path(root, &name)?;
        if !p.try_exists()? {
            continue;
        }
        let meta = p.symlink_metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= 64 * 1024 * 1024,
            i18n::ui().ai_rehearse_unsupported
        );
        let data = fs::read(&p)?;
        if name == "rebase-merge/git-rebase-todo" {
            // Replaying arbitrary exec directives is not an AI read or a conflict fix.
            ensure!(
                std::str::from_utf8(&data)?.lines().all(|l| {
                    let l = l.trim();
                    l.is_empty()
                        || l.starts_with('#')
                        || matches!(
                            l.split_whitespace().next(),
                            Some("pick" | "p" | "drop" | "d" | "noop")
                        )
                }),
                i18n::ui().ai_rehearse_unsupported
            );
        }
        digest.update(name.as_bytes());
        digest.update(&meta.len().to_be_bytes());
        digest.update(&data);
        if let Some(dir) = dest {
            let out = safe_path(dir, &name)?;
            fs::create_dir_all(out.parent().context(i18n::ui().invalid_destination)?)?;
            fs::write(out, data)?;
        }
    }
    let listing = repo
        .git
        .query(&["ls-files", "--stage", "-z"], c, 128 * 1024 * 1024)?;
    let index = ring::digest::digest(&SHA256, &listing);
    let listing = std::str::from_utf8(&listing)?;
    let protected = protected::Paths::parse(listing)?;
    protected.stamp(repo.path(), &mut digest, c)?;
    if let Some(dir) = dest {
        fs::copy(safe_path(root, "index")?, dir.join("index"))?;
        for name in ["info/exclude", "info/attributes", "shallow"] {
            let p = safe_path(repo.git.common_dir(), name)?;
            if p.try_exists()? {
                let out = dir.join(name);
                fs::create_dir_all(out.parent().context(i18n::ui().invalid_destination)?)?;
                fs::copy(p, out)?;
            }
        }
        let target = dir.parent().context(i18n::ui().invalid_destination)?;
        protected.populate(repo, target, c)?;
        let mut last = "";
        for entry in listing.split_terminator('\0') {
            ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
            let (_, path) = entry
                .split_once('\t')
                .context(i18n::ui().unsupported_path)?;
            if path == last || protected.contains(path) {
                continue;
            }
            last = path;
            let src = safe_path(repo.path(), path)?;
            if !src.try_exists()? {
                continue;
            }
            ensure!(src.is_file(), i18n::ui().ai_rehearse_unsupported);
            let dst = safe_path(target, path)?;
            fs::create_dir_all(dst.parent().context(i18n::ui().invalid_destination)?)?;
            fs::copy(src, dst)?;
        }
    }
    Ok((
        (digest.finish().as_ref().to_vec(), index.as_ref().to_vec()),
        protected,
    ))
}

pub(super) fn manual_rebase(round: &Round) -> bool {
    round.pull.is_none() && round.status.operation.as_deref() == Some("rebase")
}
impl Repository {
    pub(super) fn advance_preview_rebase(&self) -> Result<bool> {
        let result = self.git.apply(&Action::Continue("rebase".into()));
        let status = self.tracked()?;
        if status.conflicts > 0 && status.operation.as_deref() == Some("rebase") {
            return Ok(true);
        }
        result?;
        ensure!(
            status.operation.is_none() && status.conflicts == 0,
            i18n::ui().ai_rehearse_unsupported
        );
        Ok(false)
    }
    /// Recompute before resuming an interrupted Agent request. Dependencies
    /// requested later are validated by matching each full input separately.
    pub fn conflict_stamp(&self, c: &Cancel) -> Result<ai_core::ConflictStamp> {
        Ok(self.stamp_and_paths(c)?.0)
    }
    fn stamp_and_paths(&self, c: &Cancel) -> Result<(ai_core::ConflictStamp, protected::Paths)> {
        let ((operation, index), protected) = inspect(self, None, c)?;
        let status = self.tracked()?;
        let head = ring::digest::digest(&SHA256, format!("{:?}", status.head).as_bytes())
            .as_ref()
            .to_vec();
        let mut hash = Hash::new(&SHA256);
        for f in &status.unmerged {
            ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
            if protected.contains(&f.path) {
                continue;
            }
            let file = safe_path(self.path(), &f.path)?;
            if file.try_exists()? {
                let meta = file.symlink_metadata()?;
                ensure!(meta.is_file(), i18n::ui().unsupported_path);
                protected::hash_file(&file, &mut hash, c)?;
            } else {
                hash.update(&u64::MAX.to_be_bytes());
            }
        }
        Ok((
            ai_core::ConflictStamp {
                head,
                operation,
                index,
                files: hash.finish().as_ref().to_vec(),
            },
            protected,
        ))
    }
    pub fn preview_conflicts(
        &self,
        expected: &Status,
        pull: Option<&str>,
        opts: PreviewOptions<'_>,
    ) -> Result<ConflictPreview> {
        self.preview_conflicts_with_policy(expected, pull, opts, CommitPolicy::ContinuePull)
    }
    pub fn preview_conflicts_with_policy(
        &self,
        expected: &Status,
        pull: Option<&str>,
        opts: PreviewOptions<'_>,
        policy: CommitPolicy,
    ) -> Result<ConflictPreview> {
        let PreviewOptions {
            access,
            checks,
            model,
            cancel: c,
            observer,
        } = opts;
        observer(ConflictActivity::Status(i18n::ui().ai_isolating.into()));
        let mut session = SolveSession {
            expected: Some(expected),
            pull,
            draft: vec![],
            trial: Some(Trial {
                policy,
                source: self,
                access,
                observer,
                rounds: vec![],
            }),
        };
        let initial = self.round(&session, c, Some(access))?;
        let multiple = manual_rebase(&initial)
            || initial.pull.as_ref().is_some_and(|p| {
                !p.restoring()
                    && (p.rebase || (p.stash.is_some() && policy == CommitPolicy::ContinuePull))
            });
        let sandbox;
        let dir;
        let repo = if multiple {
            dir = tempfile::Builder::new()
                .prefix("gitflux-rehearsal-")
                .tempdir()?;
            ensure!(
                !dir.path().starts_with(self.path()),
                i18n::ui().ai_rehearse_unsupported
            );
            sandbox = Self::wrap(self.git.rehearsal(dir.path())?)?;
            &sandbox
        } else {
            self
        };
        let stamp = operation(self, multiple.then(|| repo.git.git_dir()), c)?;
        let summary = repo.solve_rounds(
            &mut session,
            model,
            c,
            |s| observer(ConflictActivity::Status(s)),
            checks,
        )?;
        let preview = ConflictPreview {
            policy,
            root: self.path().to_owned(),
            initial,
            access,
            operation: stamp,
            native: None,
            summary,
            rounds: session
                .trial
                .context(i18n::ui().ai_snapshot_changed)?
                .rounds,
        };
        preview.validate(self, c)?;
        Ok(preview)
    }

    // Consume the preview once. No model or temporary repository is used after consent.
    pub fn apply_conflict_preview(&self, preview: ConflictPreview) -> ConflictReport {
        self.apply_conflict_preview_observed(preview, |_, _| Ok(()))
    }

    /// Save intent before a round can change Git, then acknowledge it only
    /// after both the write and any continuation have succeeded.
    pub fn apply_conflict_preview_observed(
        &self,
        preview: ConflictPreview,
        progress: impl FnMut(usize, bool) -> Result<()>,
    ) -> ConflictReport {
        self.apply_conflict_preview_with_draft(preview, "", progress)
    }
    pub fn apply_conflict_preview_with_draft(
        &self,
        preview: ConflictPreview,
        original_draft: &str,
        progress: impl FnMut(usize, bool) -> Result<()>,
    ) -> ConflictReport {
        self.apply_conflict_preview_with_recovery(preview, original_draft, false, progress)
    }

    pub fn apply_conflict_preview_with_recovery(
        &self,
        preview: ConflictPreview,
        original_draft: &str,
        enabled: bool,
        mut progress: impl FnMut(usize, bool) -> Result<()>,
    ) -> ConflictReport {
        let mut draft = vec![];
        let mut retry = false;
        let result = self.replay_preview(&preview, &mut draft, &mut progress, |round| {
            if preview.needs_recovery(enabled) {
                let pull = round
                    .pull
                    .as_ref()
                    .context(i18n::ui().ai_snapshot_changed)?;
                self.confirm_recovery(pull, original_draft)
                    .inspect_err(|_| retry = true)?;
                // A full snapshot may take a long time. Recheck the original preview,
                // including operation metadata and the Agent's workspace stamp.
                preview.validate(self, &Cancel::default())?;
            }
            Ok(())
        });
        ConflictReport {
            result,
            draft,
            retry_preview: retry.then(|| Box::new(preview)),
        }
    }
    fn replay_preview(
        &self,
        preview: &ConflictPreview,
        draft: &mut Vec<String>,
        progress: &mut dyn FnMut(usize, bool) -> Result<()>,
        mut checkpoint: impl FnMut(&Round) -> Result<()>,
    ) -> Result<String> {
        let c = Cancel::default();
        ensure!(preview.can_apply(), i18n::ui().no_safe_result_to_write);
        preview.validate(self, &c)?;
        let stale = i18n::ui().ai_stale_preview;
        let mut session = SolveSession {
            expected: Some(&preview.initial.status),
            pull: preview.initial.pull.as_ref().map(|p| p.id.as_str()),
            draft: vec![],
            trial: None,
        };
        let mut history = vec![];
        let mut previous = None::<ai_core::ConflictStamp>;
        for (i, step) in preview.rounds.iter().enumerate() {
            let mut run = || -> Result<String> {
                if let Some(stamp) = &previous {
                    stamp.verify(&self.native_stamp(preview.access, &c)?)?;
                }
                let round = self.capture_round(
                    &session,
                    &c,
                    Some(preview.access),
                    preview.native.is_some(),
                )?;
                ensure!(
                    round.status.unmerged == step.unmerged
                        && Self::staged_keys(&round.status) == step.staged
                        && round.message == step.message,
                    stale
                );
                let check_dependencies = || -> Result<()> {
                    for (path, text) in &step.dependencies {
                        ensure!(fs::read(safe_path(self.path(), path)?)? == *text, stale);
                    }
                    Ok(())
                };
                check_dependencies()?;
                let library = lookup::Library::new(self, &round, &c);
                if step.writes.is_empty() {
                    ensure!(
                        !step.skipped.is_empty() && i + 1 == preview.rounds.len(),
                        stale
                    );
                    return Ok(i18n::fmt!(remaining_conflicts, step.skipped.len()));
                }
                let (mut more, summary) = self.apply_round(
                    &round,
                    preview.policy,
                    &step.writes,
                    &library,
                    &step.notes,
                    draft,
                    &c,
                    || {
                        if i == 0 {
                            checkpoint(&round)?;
                        }
                        // An agent journal must not report a failed backup as a started write.
                        progress(i + 1, false)?;
                        check_dependencies()
                    },
                )?;
                if preview.policy == CommitPolicy::ContinuePull
                    && step.message.is_some()
                    && (!step.skipped.is_empty()
                        || (!more && !manual_rebase(&round) && round.pull.is_none()))
                {
                    draft.extend(super::entries(&step.writes));
                }
                if step.skipped.is_empty() && manual_rebase(&round) {
                    more = self.advance_preview_rebase()?
                }
                ensure!(more == (i + 1 < preview.rounds.len()), stale);
                if more && preview.native.is_some() {
                    previous = Some(self.native_stamp(preview.access, &c)?);
                }
                progress(i + 1, true)?;
                Ok(summary)
            };
            history.push(run().with_context(|| i18n::fmt!(ai_step_applied, i))?);
            session.expected = None;
        }
        if preview.policy == CommitPolicy::ManualMerge {
            return Ok(preview.applied_summary(history.last().map_or("", String::as_str)));
        }
        Ok(history.join("\n"))
    }
}

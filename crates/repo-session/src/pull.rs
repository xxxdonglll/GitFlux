//! A per-worktree journal. Store only Git object identities, never content or authorization.
use super::{Action, Cancel, Divergence, Repository, Status, Transfer};
use anyhow::{Context, Result, bail, ensure};
use git_model::{Integration, SyncRequest};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Phase {
    Protect,
    Integrate,
    Restore,
    Applying,
    Conflict,
    Index,
    Done,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub(super) struct Pull {
    // Old journals (including those embedded in snapshots) always checkpointed AI writes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub configurable_recovery: bool,
    pub id: String,
    pub branch: String,
    pub original: String,
    pub target: String,
    pub stash: Option<String>,
    pub rebase: bool,
    pub phase: Phase,
    pub integrated: Option<String>,
    pub operation_head: Option<String>,
    pub staged: Vec<String>,
}
fn oid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}
impl Pull {
    fn prefix(&self) -> String {
        format!("refs/gitflux/pull/{}", self.id)
    }
    pub fn restoring(&self) -> bool {
        matches!(self.phase, Phase::Conflict | Phase::Applying | Phase::Index)
    }
}
pub(super) fn validate_path(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && !name.contains(['\\', ':', '\0'])
            && name.split('/').all(|s| !s.is_empty()
                && !matches!(s, "." | "..")
                && !s.eq_ignore_ascii_case(".git")
                && !s.ends_with(['.', ' '])),
        i18n::ui().unsupported_path
    );
    Ok(())
}
pub(super) fn safe_path(root: &Path, name: &str) -> Result<PathBuf> {
    validate_path(name)?;
    let mut path = root.to_owned();
    for part in name.split('/') {
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) => {
                ensure!(!meta.is_symlink(), i18n::ui().symlink_in_path_stopped);
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        meta.file_attributes() & 0x400 == 0,
                        i18n::ui().reparse_point_in_path_stopped
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}
impl Repository {
    fn journal(&self) -> PathBuf {
        self.git.git_dir().join("gitflux-pull.json")
    }
    pub fn pull_pending(&self) -> bool {
        self.journal().try_exists().unwrap_or(true)
    }
    pub(super) fn pull_state(&self) -> Result<Pull> {
        let file = self.journal();
        ensure!(
            file.symlink_metadata()?.is_file() && file.metadata()?.len() < 8 * 1024 * 1024,
            i18n::ui().invalid_pull_record
        );
        let t: Pull = serde_json::from_slice(&fs::read(file)?)
            .map_err(|_| anyhow::anyhow!(i18n::ui().damaged_pull_record_check_recovery_refs))?;
        ensure!(
            t.id.len() <= 64
                && !t.id.is_empty()
                && t.id.bytes().all(|b| b.is_ascii_digit())
                && oid(&t.original)
                && oid(&t.target)
                && t.operation_head.as_deref().is_none_or(oid)
                && t.stash.as_deref().is_none_or(oid)
                && t.integrated.as_deref().is_none_or(oid),
            i18n::ui().invalid_pull_record
        );
        if t.phase != Phase::Done {
            for (suffix, id) in [("base", Some(&t.original)), ("work", t.stash.as_ref())] {
                if let Some(id) = id {
                    ensure!(
                        self.git
                            .text(&["rev-parse", "--verify", &format!("{}/{suffix}", t.prefix())])?
                            .trim()
                            == id,
                        i18n::ui().recovery_ref_changed
                    )
                }
            }
        }
        Ok(t)
    }
    pub(super) fn log_pull(&self, t: &Pull, new: bool) -> Result<()> {
        let mut f = tempfile::NamedTempFile::new_in(self.git.git_dir())?;
        f.write_all(&serde_json::to_vec(t)?)?;
        f.as_file().sync_all()?;
        if new {
            f.persist_noclobber(self.journal())?;
        } else {
            f.persist(self.journal())?;
        }
        Ok(())
    }
    pub(super) fn tracked(&self) -> Result<Status> {
        git_read::tracked_status(&self.git, &Cancel::default())
    }
    fn finish(&self, t: &mut Pull) -> Result<()> {
        self.finish_recovery(t)?;
        if t.phase != Phase::Done {
            t.phase = Phase::Done;
            self.log_pull(t, false)?;
        }
        if !self
            .git
            .text(&["for-each-ref", "--format=%(objectname)", &t.prefix()])?
            .trim()
            .is_empty()
        {
            self.git
                .pull_refs(&t.prefix(), &t.original, t.stash.as_deref(), false)?;
        }
        fs::remove_file(self.journal())?;
        self.trim_recovery(t)?;
        Ok(())
    }
    fn check_paths(&self, old: &str, other: &str) -> Result<()> {
        for name in self.git.changed_paths(old, other, true)? {
            let path = safe_path(self.path(), &name)?;
            ensure!(
                !path.try_exists()?,
                i18n::fmt!(recovery_path_conflict, name)
            )
        }
        Ok(())
    }
    fn matches_work(&self, work: Option<&str>) -> Result<bool> {
        let actual = self.git.tracked_snapshot()?;
        match (work, actual) {
            (None, None) => Ok(true),
            (Some(a), Some(b)) => Ok(self.git.stash_identity(a)? == self.git.stash_identity(&b)?),
            _ => Ok(false),
        }
    }
    pub(super) fn integrate_guarded(
        &self,
        d: &Divergence,
        mode: Integration,
        task: &Transfer,
    ) -> Result<String> {
        task.prepare_pull()?;
        let (branch, _) = self.git.verify_divergence(d)?;
        ensure!(
            mode != Integration::Rebase || d.preview().is_some(),
            i18n::ui().preview_pull_rebase_range_first
        );
        let old = d.plan().source();
        let status = self.tracked()?;
        ensure!(
            status.conflicts == 0
                && status.operation.is_none()
                && status.head.as_deref() == Some(old)
                && status.branch == branch
                && self.matches_work(d.work())?,
            i18n::ui().pull_preview_expired
        );
        let mut paths = BTreeSet::new();
        for ch in status.staged.iter().chain(&status.unstaged) {
            let path = safe_path(self.path(), &ch.path)?;
            ensure!(
                !path.is_dir() && !(ch.code == 'D' && path.try_exists()?),
                i18n::fmt!(protect_existing_file, ch.path)
            );
            if let Some(old_name) = &ch.old_path {
                ensure!(
                    !safe_path(self.path(), old_name)?.try_exists()?,
                    i18n::fmt!(original_path_occupied, old_name)
                );
            }
            for p in ch.old_path.iter().chain(std::iter::once(&ch.path)) {
                safe_path(self.path(), p)?;
                paths.insert(p.clone());
            }
        }
        ensure!(
            paths.is_empty() == d.work().is_none(),
            i18n::ui().cannot_stash_all_current_changes
        );
        let mut t = Pull {
            configurable_recovery: true,
            id: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
                .to_string(),
            branch,
            original: old.into(),
            target: d.fetched().into(),
            stash: d.work().map(String::from),
            rebase: mode == Integration::Rebase,
            phase: Phase::Protect,
            integrated: None,
            operation_head: None,
            staged: vec![],
        };
        ensure!(
            !self.recovery_interrupted(),
            i18n::ui().recovery_interrupted
        );
        task.check_pull()?;
        self.observe_incoming(&t)?;
        // Stop accepting cancellation before publishing refs or touching local changes.
        task.seal(i18n::ui().updating_working_tree)?;
        self.git.pull_refs(&t.prefix(), old, d.work(), true)?;
        if let Err(e) = self.log_pull(&t, true) {
            let _ = self.git.pull_refs(&t.prefix(), old, d.work(), false);
            return Err(e);
        }
        if let Some(id) = d.work() {
            ensure!(
                self.git.text(&["rev-parse", &format!("{id}^1")])?.trim() == old
                    && self.matches_work(Some(id))?,
                i18n::ui().local_changes_differ_pull_stopped
            );
            task.begin(i18n::ui().updating_working_tree)?;
            self.git.protect_clean(&paths)?;
        }
        ensure!(
            self.git.tracked_snapshot()?.is_none(),
            i18n::ui().dirty_tree_before_integration
        );
        task.begin(i18n::ui().integrating_upstream)?;
        t.phase = Phase::Integrate;
        self.log_pull(&t, false)?;
        let result = self
            .check_paths(old, &t.target)
            .and_then(|_| self.git.integrate(d, mode));
        self.after_integration(&mut t, result, task)
    }
    pub(super) fn verify_pull_op(&self, t: &Pull, s: &Status) -> Result<String> {
        let (op, target) = if t.rebase {
            ("rebase", "REBASE_HEAD")
        } else {
            ("merge", "MERGE_HEAD")
        };
        ensure!(
            s.operation.as_deref() == Some(op),
            i18n::ui().git_operation_differs_from_pull_record
        );
        let commit = self
            .git
            .text(&["rev-parse", "--verify", target])?
            .trim()
            .to_owned();
        if t.rebase {
            let path = self.git.git_dir().join("rebase-merge");
            ensure!(
                fs::read_to_string(path.join("orig-head"))?.trim() == t.original
                    && fs::read_to_string(path.join("onto"))?.trim() == t.target
                    && fs::read_to_string(path.join("head-name"))?.trim()
                        == format!("refs/heads/{}", t.branch),
                i18n::ui().rebase_target_changed
            );
            self.git
                .text(&["merge-base", "--is-ancestor", &commit, &t.original])?;
        } else {
            ensure!(
                commit == t.target
                    && s.head.as_deref() == Some(&t.original)
                    && s.branch == t.branch,
                i18n::ui().merge_target_changed
            );
        }
        Ok(commit)
    }
    pub(super) fn staged_keys(s: &Status) -> Vec<String> {
        s.staged
            .iter()
            .zip(&s.index_entries)
            .map(|(f, entry)| format!("{entry} {} {}", f.code, f.path))
            .collect()
    }
    pub(super) fn after_git(&self, t: &mut Pull, result: Result<String>) -> Result<String> {
        self.after_integration(t, result, &Transfer::default())
    }
    fn after_integration(
        &self,
        t: &mut Pull,
        result: Result<String>,
        task: &Transfer,
    ) -> Result<String> {
        let s = self.tracked()?;
        if s.operation.is_some() {
            if s.conflicts > 0 {
                t.operation_head = Some(self.verify_pull_op(t, &s)?);
                t.staged = Self::staged_keys(&s);
                self.log_pull(t, false)?;
                self.show_recovery(t)?;
                bail!(i18n::fmt!(pull_conflicts, s.conflicts))
            }
            return result
                .and_then(|_| anyhow::bail!(i18n::ui().complete_the_current_git_operation));
        }
        ensure!(
            s.branch == t.branch && s.conflicts == 0,
            i18n::ui().branch_changed_check_recovery_record
        );
        let head = s
            .head
            .context(i18n::ui().cannot_verify_integration_result)?;
        if head != t.original {
            self.git
                .text(&["merge-base", "--is-ancestor", &t.target, &head])
                .context(i18n::ui().integration_history_mismatch)?;
            if !t.rebase {
                self.git
                    .text(&["merge-base", "--is-ancestor", &t.original, &head])?;
            }
        }
        t.integrated = Some(head);
        if t.stash.is_none() {
            self.finish(t)?;
            return result;
        }
        task.begin(i18n::ui().pull_restore_files)?;
        t.phase = Phase::Restore;
        self.log_pull(t, false)?;
        let restored = self.restore(t)?;
        result.map(|msg| format!("{msg} · {restored}"))
    }
    fn restore(&self, t: &mut Pull) -> Result<String> {
        let s = self.tracked()?;
        ensure!(
            s.head == t.integrated && s.branch == t.branch && s.operation.is_none(),
            i18n::ui().commit_changed_after_pull_autostash_kept
        );
        let id = t.stash.clone().context(i18n::ui().autostash_missing)?;
        if t.phase == Phase::Restore {
            ensure!(
                s.conflicts == 0 && s.staged.is_empty() && s.unstaged.is_empty(),
                i18n::ui().autostash_retained
            );
            self.check_paths(&t.original, &id)?;
            t.phase = Phase::Applying;
            self.log_pull(t, false)?;
            let result = self.git.restore_work(&id);
            let current = self.tracked()?;
            if current.conflicts > 0 {
                t.phase = Phase::Conflict;
                t.staged = Self::staged_keys(&current);
                self.log_pull(t, false)?;
                self.show_recovery(t)?;
                bail!(i18n::ui().restore_conflicts)
            }
            result.context(i18n::ui().incomplete_restore)?;
        } else {
            ensure!(
                s.conflicts == 0,
                i18n::ui().resolve_remaining_conflicts_first
            );
            if t.phase == Phase::Applying {
                let head = t
                    .integrated
                    .as_deref()
                    .context(i18n::ui().missing_integration_result)?;
                let (merged, conflicts) = self.git.merged_layer(&t.original, head, &id)?;
                ensure!(
                    conflicts.is_empty() && self.git.matches_layer(&merged, false, None)?,
                    i18n::fmt!(interrupted_restore, t.prefix())
                );
            }
        }
        self.restore_staging(t)
    }
    pub(super) fn restore_staging(&self, t: &mut Pull) -> Result<String> {
        let head = t
            .integrated
            .as_deref()
            .context(i18n::ui().integrated_commit_missing)?;
        let s = self.tracked()?;
        ensure!(
            s.operation.is_none()
                && s.branch == t.branch
                && s.head == t.integrated
                && s.conflicts == 0,
            i18n::ui().restore_target_changed
        );
        let stash = t
            .stash
            .as_deref()
            .context(i18n::ui().stash_object_missing)?;
        let index = format!("{stash}^2");
        let staged = self.git.changed_paths(&t.original, &index, false)?;
        let unstaged = self.git.changed_paths(&index, stash, false)?;
        let affected: BTreeSet<_> = staged.union(&unstaged).cloned().collect();
        let (tree, ambiguous) = if staged.is_empty() {
            (head.to_string(), BTreeSet::new())
        } else {
            self.git.merged_layer(&t.original, head, &index)?
        };
        let modified = self.git.changed_paths(head, &tree, false)?;
        ensure!(
            modified.is_subset(&affected)
                && ambiguous.is_subset(&affected)
                && s.staged.iter().all(|f| affected.contains(&f.path)),
            i18n::ui().restore_extra_staging
        );
        // Only a conflicting partial stage loses its boundary. Fully staged resolutions stay staged.
        let fallback: BTreeSet<_> = ambiguous.intersection(&unstaged).cloned().collect();
        let restore: BTreeSet<_> = affected.difference(&ambiguous).cloned().collect();
        for path in ambiguous.difference(&fallback) {
            ensure!(
                s.staged.iter().any(|f| &f.path == path)
                    || !s.unstaged.iter().any(|f| &f.path == path),
                i18n::fmt!(check_staging_of_resolved_file, path)
            );
        }
        let verified = || -> Result<bool> {
            Ok(self.git.matches_layer(&tree, true, Some(&restore))?
                && self.git.matches_layer(head, true, Some(&fallback))?)
        };
        ensure!(
            self.tracked()? == s,
            i18n::ui().index_changed_during_recovery
        );
        if !verified()? {
            let before = Self::staged_keys(&s);
            ensure!(
                t.phase != Phase::Index || before == t.staged,
                i18n::ui().interrupted_index_changed
            );
            t.phase = Phase::Index;
            t.staged = before;
            self.log_pull(t, false)?;
            ensure!(
                self.tracked()? == s,
                i18n::ui().repository_changed_before_write
            );
            self.git.restore_index(&tree, &restore, head, &fallback)?;
            ensure!(verified()?, i18n::ui().unverified_staging);
        }
        let final_s = self.tracked()?;
        ensure!(
            final_s.head == t.integrated
                && final_s.branch == t.branch
                && final_s.conflicts == 0
                && final_s.operation.is_none(),
            i18n::ui().restore_inconsistent
        );
        let message = if fallback.is_empty() {
            i18n::ui().local_changes_and_staging_restored.to_owned()
        } else {
            i18n::fmt!(
                local_changes_restored_fully_unstaged,
                fallback.into_iter().collect::<Vec<_>>().join("、")
            )
        };
        self.finish(t)?;
        Ok(message)
    }
    pub fn resume_pull(&self) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let mut t = self.pull_state()?;
        self.clear_previews();
        match t.phase {
            Phase::Done => {
                self.finish(&mut t)?;
                Ok(i18n::ui().cleanup_complete.into())
            }
            Phase::Protect if self.matches_work(t.stash.as_deref())? => {
                self.finish(&mut t)?;
                Ok(i18n::ui().working_tree_intact_pull_canceled.into())
            }
            Phase::Protect | Phase::Integrate => {
                self.after_git(&mut t, Ok(i18n::ui().integration_verified.into()))
            }
            _ => self.restore(&mut t),
        }
    }
    /// Explicit recovery exit. Never replay a possibly partially applied stash.
    pub fn keep_pull_backup(&self, id: &str) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let mut t = self.pull_state()?;
        let s = self.tracked()?;
        ensure!(
            id == t.id && s.operation.is_none() && s.conflicts == 0,
            i18n::ui().pull_or_git_operation_changed
        );
        let work = t
            .stash
            .clone()
            .context(i18n::ui().no_local_autostash_use_recovery)?;
        self.git.keep_work(&work)?;
        self.finish(&mut t)?;
        self.clear_previews();
        Ok(i18n::fmt!(local_changes_stashed, &work[..8]))
    }
    pub(super) fn execute_with_pull(&self, op: &Action) -> Result<String> {
        if let Action::Pull { branch, upstream } = op {
            ensure!(
                !self.pull_pending()
                    && self.tracked()?.operation.is_none()
                    && self.tracked()?.conflicts == 0,
                i18n::ui().finish_the_operation_first
            );
            let plan = self.sync_plan(SyncRequest::Pull {
                branch: branch.clone(),
                upstream: upstream.clone(),
            })?;
            return match self.git.transfer_plan(&plan, &Default::default(), true)? {
                super::SyncOutcome::Complete(msg) => Ok(msg),
                super::SyncOutcome::Diverged(d) if d.counts().0 == 0 => {
                    self.integrate_guarded(&d, Integration::Merge, &Default::default())
                }
                _ => bail!(i18n::ui().branches_diverged_choose_how_to_integrate),
            };
        }
        if !self.pull_pending() {
            return self.git.apply(op);
        }
        let mut t = self.pull_state()?;
        match op {
            Action::Continue(_) | Action::Abort(_) | Action::Skip(_)
                if t.phase == Phase::Integrate =>
            {
                self.verify_pull_op(&t, &self.tracked()?)?;
                let result = self.git.advance_pull(op);
                self.after_git(&mut t, result)
            }
            Action::Resolve { .. } => {
                let before = self.tracked()?;
                if t.phase == Phase::Integrate {
                    self.verify_pull_op(&t, &before)?;
                } else {
                    ensure!(
                        t.restoring()
                            && before.operation.is_none()
                            && before.head == t.integrated
                            && before.branch == t.branch,
                        i18n::ui().recovery_target_changed
                    );
                }
                let msg = self.git.apply(op)?;
                let after = self.tracked()?;
                if t.restoring() && after.conflicts == 0 {
                    self.restore_staging(&mut t)
                } else {
                    if Self::staged_keys(&before) == t.staged {
                        t.staged = Self::staged_keys(&after);
                        self.log_pull(&t, false)?;
                    }
                    Ok(msg)
                }
            }
            _ => self.git.apply(op),
        }
    }
}

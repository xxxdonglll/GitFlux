//! Freeze the exact paths reviewed by the user. Never expand a folder at write time.
use super::{Cancel, Change, Repository, Status, pull::safe_path};
use anyhow::{Context, Result, ensure};
use git_model::WorktreeAction;
use ring::digest;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

pub struct WorktreePlan {
    root: PathBuf,
    action: WorktreeAction,
    files: Vec<Change>,
    expected: Arc<Status>,
    contents: Vec<Option<digest::Digest>>,
}

impl WorktreePlan {
    pub fn action(&self) -> WorktreeAction {
        self.action
    }
    pub fn files(&self) -> &[Change] {
        &self.files
    }
}

fn fingerprint(root: &Path, file: &Change, opened: SystemTime) -> Result<Option<digest::Digest>> {
    let path = safe_path(root, &file.path)?;
    if file.code == 'D' {
        ensure!(
            !path.try_exists()?,
            i18n::ui().file_reappeared_refresh_and_retry
        );
        return Ok(None);
    }
    let meta = path.symlink_metadata()?;
    ensure!(meta.is_file(), i18n::ui().regular_files_only);
    ensure!(
        meta.modified()? <= opened,
        i18n::ui().file_changed_refresh_and_retry
    );
    let mut input = fs::File::open(path)?;
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            return Ok(Some(hash.finish()));
        }
        hash.update(&buffer[..n]);
    }
}

fn indexed(status: &Status) -> HashMap<&str, &str> {
    status
        .staged
        .iter()
        .zip(&status.index_entries)
        .map(|(file, entry)| (file.path.as_str(), entry.as_str()))
        .collect()
}

impl Repository {
    pub fn prepare_worktree(
        &self,
        action: WorktreeAction,
        files: Vec<Change>,
        expected: Arc<Status>,
        opened: SystemTime,
    ) -> Result<WorktreePlan> {
        ensure!(!files.is_empty(), i18n::ui().no_eligible_work_files);
        let mut remaining: HashSet<_> = expected
            .unstaged
            .iter()
            .filter(|f| action.accepts(f))
            .map(|f| (f.path.as_str(), f.code))
            .collect();
        let mut contents = Vec::with_capacity(files.len());
        for file in &files {
            ensure!(
                action.accepts(file) && remaining.remove(&(file.path.as_str(), file.code)),
                i18n::fmt!(invalid_file_target, file.path)
            );
            contents
                .push(fingerprint(self.path(), file, opened).with_context(|| file.path.clone())?);
        }
        Ok(WorktreePlan {
            root: self.path().to_owned(),
            action,
            files,
            expected,
            contents,
        })
    }

    pub fn execute_worktree(&self, plan: &WorktreePlan) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        ensure!(
            self.path() == plan.root,
            i18n::ui().repository_switched_select_again
        );
        // Hash before re-reading Git so that staging a large file during
        // verification cannot turn a delete into removal of a tracked path.
        for (file, expected) in plan.files.iter().zip(&plan.contents) {
            let actual = fingerprint(self.path(), file, SystemTime::now())
                .with_context(|| file.path.clone())?;
            ensure!(
                actual.as_ref().map(|hash| hash.as_ref())
                    == expected.as_ref().map(|hash| hash.as_ref()),
                i18n::fmt!(changed_refresh_and_retry, file.path)
            );
        }
        // Re-read Git directly, including ignore rules for untracked files.
        let current = match plan.action {
            WorktreeAction::Discard => git_read::tracked_status(&self.git, &Cancel::default())?,
            WorktreeAction::DeleteUntracked => git_read::status(&self.git, &Cancel::default())?,
        };
        let old = &plan.expected;
        ensure!(
            old.head == current.head
                && old.branch == current.branch
                && old.operation == current.operation,
            i18n::ui().repository_changed_refresh_and_retry
        );
        let changes: HashMap<_, _> = current.unstaged.iter().map(|f| (&f.path, f)).collect();
        let before = indexed(old);
        let after = indexed(&current);
        for file in &plan.files {
            ensure!(
                changes.get(&file.path) == Some(&file)
                    && before.get(file.path.as_str()) == after.get(file.path.as_str()),
                i18n::fmt!(file_status_changed, file.path)
            );
        }
        let result = match plan.action {
            WorktreeAction::Discard => self
                .git
                .restore_worktree(&plan.files)
                .map(|_| i18n::fmt!(discarded_unstaged_changes_in_files, plan.files.len())),
            WorktreeAction::DeleteUntracked => self.delete_untracked(&plan.files),
        };
        self.clear_previews();
        result
    }

    fn delete_untracked(&self, files: &[Change]) -> Result<String> {
        for (done, file) in files.iter().enumerate() {
            let path = safe_path(self.path(), &file.path).with_context(|| file.path.clone())?;
            fs::remove_file(path).with_context(|| i18n::fmt!(partial_deletion, done, file.path))?;
        }
        Ok(i18n::fmt!(deleted_untracked_files, files.len()))
    }
}

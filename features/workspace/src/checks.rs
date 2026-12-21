//! A list-mode check is a path in the worktree, never a Git index bit or a
//! row number. A background filter can cheaply share an immutable snapshot.
use crate::PendingList;
use git_model::{Change, Side, Status};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone, Default)]
pub struct CheckedFiles(Arc<HashSet<String>>);

impl CheckedFiles {
    pub fn count(&self) -> usize {
        self.0.len()
    }

    pub fn contains(&self, f: &Change) -> bool {
        f.side == Side::Worktree && f.code != 'U' && self.0.contains(&f.path)
    }

    pub fn toggle(&mut self, f: &Change) {
        if f.side == Side::Worktree && f.code != 'U' {
            let paths = Arc::make_mut(&mut self.0);
            if !paths.remove(&f.path) {
                paths.insert(f.path.clone());
            }
        }
    }

    pub fn all_checked(&self, files: &[Change]) -> bool {
        !files.is_empty() && files.iter().all(|file| self.contains(file))
    }

    /// Fill a partial selection, or clear a fully checked one. Return whether
    /// removing pinned rows may require the filtered list to be rebuilt.
    pub fn toggle_batch(&mut self, files: &[Change]) -> bool {
        let uncheck = self.all_checked(files);
        for file in files {
            if self.contains(file) == uncheck {
                self.toggle(file);
            }
        }
        uncheck
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    // The lower pane contains matches plus previously checked paths. Taking
    // the union also keeps checks made under another filter.
    pub fn select_all(&mut self, status: &Status, list: &PendingList) {
        if !list.split {
            return;
        }
        let paths = Arc::make_mut(&mut self.0);
        let fresh = paths.is_empty();
        paths.reserve(list.pane(Side::Worktree).len().saturating_sub(paths.len()));
        for f in list.worktree(status) {
            if fresh || !paths.contains(&f.path) {
                paths.insert(f.path.clone());
            }
        }
    }

    /// Drop paths which disappeared, moved to the index or became conflicts.
    /// Only call this on a fresh repository snapshot, never on filter changes.
    pub fn reconcile(&mut self, status: &Status) {
        if self.0.is_empty() {
            return;
        }
        let mut keep = HashSet::with_capacity(self.count().min(status.unstaged.len()));
        let paths = Arc::make_mut(&mut self.0);
        for f in &status.unstaged {
            if f.code != 'U'
                && let Some(path) = paths.take(&f.path)
            {
                keep.insert(path);
                if paths.is_empty() {
                    break;
                }
            }
        }
        *paths = keep;
    }

    pub fn batch(&self, status: &Status) -> Vec<Change> {
        let mut batch = Vec::with_capacity(self.count());
        batch.extend(status.unstaged.iter().filter(|f| self.contains(f)).cloned());
        batch
    }
}

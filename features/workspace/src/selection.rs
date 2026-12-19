use crate::PendingList;
use git_model::{Change, Side, Status};
use std::collections::HashSet;

/// Keyboard / pointer highlighting is independent of the Git index.
#[derive(Default)]
pub struct Selection {
    side: Option<Side>,
    anchor: Option<String>,
    paths: HashSet<String>,
}
impl Selection {
    pub fn count(&self) -> usize {
        self.paths.len()
    }
    pub fn includes(&self, f: &Change) -> bool {
        self.side.is_none_or(|side| side == f.side) && self.paths.contains(&f.path)
    }
    pub fn click(
        &mut self,
        status: &Status,
        view: &PendingList,
        i: usize,
        ctrl: bool,
        shift: bool,
    ) -> Option<Change> {
        let file = view.file(status, i)?;
        let side = view.split.then_some(file.side);
        if self.side != side {
            self.paths.clear();
            self.anchor = None;
            self.side = side;
        }
        if !ctrl {
            self.paths.clear()
        }
        if shift
            && let Some(index) = self.anchor.as_ref().and_then(|name| {
                view.pane(file.side)
                    .find(|&j| view.file(status, j).is_some_and(|f| f.path == *name))
            })
        {
            self.paths.extend(
                (index.min(i)..=index.max(i))
                    .filter_map(|j| view.file(status, j).map(|f| f.path.clone())),
            );
        } else {
            self.anchor = Some(file.path.clone());
            if ctrl && self.paths.remove(&file.path) {
                return view
                    .visible()
                    .map(|e| e.primary(status))
                    .find(|f| self.includes(f))
                    .cloned();
            }
            self.paths.insert(file.path.clone());
        }
        Some(file.clone())
    }
    pub fn retain(&mut self, status: &Status, list: &PendingList) {
        if self.paths.is_empty() {
            return;
        }
        let mut kept = HashSet::with_capacity(self.paths.len());
        for e in list.visible() {
            let file = e.primary(status);
            if self.side.is_none_or(|side| side == file.side)
                && let Some(path) = self.paths.take(&file.path)
            {
                kept.insert(path);
            }
            if self.paths.is_empty() {
                break;
            }
        }
        self.paths = kept;
        if self.paths.is_empty() || list.split != self.side.is_some() {
            *self = Self::default();
            return;
        }
        if self
            .anchor
            .as_ref()
            .is_some_and(|a| !self.paths.contains(a))
        {
            self.anchor = None
        }
    }
}

#[test]
fn tree_selection_survives_reordering_and_changes_of_side() {
    use git_model::Side;
    let mut status = Status {
        unstaged: (0..6)
            .map(|i| Change::from_path(format!("src/{i}"), 'M', Side::Worktree))
            .collect(),
        ..Default::default()
    };
    let mut s = Selection::default();
    let v = crate::FileView {
        layout: crate::FileLayout::Tree,
        ..Default::default()
    };
    let list = v.build(&status);
    s.click(&status, &list, 5, false, false);
    s.click(&status, &list, 2, false, true);
    s.click(&status, &list, 4, true, false);
    assert_eq!(s.count(), 3);
    let mut moved = status.unstaged.remove(2);
    moved.side = Side::Index;
    status.staged.push(moved);
    status.unstaged.remove(1);
    status.unstaged.reverse();
    s.retain(&status, &v.build(&status));
    assert_eq!(s.count(), 2);
    assert!(s.includes(&status.staged[0]));
    assert!(s.paths.contains("src/4"));
}
#[test]
fn shift_uses_sorted_visible_rows_without_folder_entries() {
    let status = Status {
        unstaged: ["a/x.txt", "b/hide", "a/b.txt", "z/a.txt"]
            .into_iter()
            .map(|p| Change::from_path(p.into(), 'M', git_model::Side::Worktree))
            .collect(),
        ..Default::default()
    };
    let list = crate::FileView {
        layout: crate::FileLayout::Tree,
        needle: ".txt".into(),
        ..Default::default()
    }
    .build(&status);
    let mut s = Selection::default();
    s.click(&status, &list, 2, false, false);
    s.click(&status, &list, 4, false, true);
    assert_eq!(s.count(), 2);
    assert!(s.includes(&status.unstaged[0]) && s.includes(&status.unstaged[3]));
}

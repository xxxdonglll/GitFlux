use crate::Listing;
use git_model::{Change, Side, Status};
use std::collections::HashSet;

/// Paths, rather than row numbers, identify the files across external updates.
#[derive(Default)]
pub struct Selection {
    side: Option<Side>,
    anchor: Option<String>,
    paths: HashSet<String>,
}
impl Selection {
    pub fn count(&self, side: Side) -> usize {
        if self.side == Some(side) {
            self.paths.len()
        } else {
            0
        }
    }
    pub fn includes(&self, f: &Change) -> bool {
        self.side == Some(f.side) && self.paths.contains(&f.path)
    }
    pub fn click(
        &mut self,
        files: &[Change],
        view: &Listing,
        i: usize,
        ctrl: bool,
        shift: bool,
    ) -> Option<Change> {
        let file = view.file(files, i)?;
        if self.side != Some(file.side) {
            *self = Self {
                side: Some(file.side),
                ..Default::default()
            };
        }
        if !ctrl {
            self.paths.clear()
        }
        if shift
            && let Some(index) = self.anchor.as_ref().and_then(|name| {
                (0..view.rows.len()).find(|&j| view.file(files, j).is_some_and(|f| f.path == *name))
            })
        {
            self.paths.extend(
                (index.min(i)..=index.max(i))
                    .filter_map(|j| view.file(files, j).map(|f| f.path.clone())),
            );
        } else {
            self.anchor = Some(file.path.clone());
            if ctrl && self.paths.remove(&file.path) {
                return view.visible(files).find(|f| self.includes(f)).cloned();
            }
            self.paths.insert(file.path.clone());
        }
        Some(file.clone())
    }
    pub fn retain(&mut self, status: &Status, lists: &[Listing; 2]) {
        if self.paths.is_empty() {
            return;
        }
        let current = match self.side {
            Some(Side::Index) => &status.staged,
            Some(Side::Worktree) => &status.unstaged,
            _ => return,
        };
        self.paths = lists[self.side.unwrap() as usize]
            .visible(current)
            .filter(|f| self.includes(f))
            .map(|f| f.path.clone())
            .collect();
        if self
            .anchor
            .as_ref()
            .is_some_and(|a| !self.paths.contains(a))
        {
            self.anchor = None
        }
    }
    pub fn files(&self, items: &[Change]) -> Vec<Change> {
        items
            .iter()
            .filter(|file| self.includes(file))
            .cloned()
            .collect()
    }
}
#[test]
fn selection_survives_reordering_and_never_crosses_sides() {
    let mut s = Selection::default();
    let files = (0..6)
        .map(|i| Change::from_path(format!("src/{i}"), 'M', Side::Worktree))
        .collect::<Vec<_>>();
    let lists = crate::FileView::default().build(&Status {
        unstaged: files.clone(),
        ..Default::default()
    });
    s.click(&files, &lists[1], 4, false, false);
    s.click(&files, &lists[1], 1, false, true);
    s.click(&files, &lists[1], 3, true, false);
    assert_eq!(
        s.files(&files),
        [files[1].clone(), files[2].clone(), files[4].clone()]
    );
    let mut status = Status {
        unstaged: files,
        ..Default::default()
    };
    status.unstaged.remove(2);
    status.unstaged.reverse();
    s.retain(&status, &crate::FileView::default().build(&status));
    assert_eq!(s.count(Side::Worktree), 2);
    let mut staged = status.unstaged[1].clone();
    staged.side = Side::Index;
    s.click(&[staged], &lists[1], 0, true, true);
    assert_eq!(s.count(Side::Worktree), 0);
    assert_eq!(s.count(Side::Index), 1);
}

#[test]
fn shift_uses_sorted_visible_rows_without_folder_entries() {
    let status = Status {
        unstaged: ["a/x.txt", "b/hide", "a/b.txt", "z/a.txt"]
            .into_iter()
            .map(|p| Change::from_path(p.into(), 'M', Side::Worktree))
            .collect(),
        ..Default::default()
    };
    let view = crate::FileView {
        layout: crate::FileLayout::Tree,
        needle: ".txt".into(),
        ..Default::default()
    };
    let [_, list] = view.build(&status);
    let mut selection = Selection::default();
    selection.click(&status.unstaged, &list, 2, false, false);
    selection.click(&status.unstaged, &list, 4, false, true);
    assert_eq!(
        selection.files(&status.unstaged),
        [status.unstaged[0].clone(), status.unstaged[3].clone()]
    );
}

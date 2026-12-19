//! File lists keep lightweight indices into an immutable Git status snapshot.
use crate::CheckedFiles;
use git_model::{Change, Side, Status};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    #[default]
    Pending,
    Modified,
    Untracked,
    Conflicted,
    Added,
    Deleted,
}
impl Filter {
    pub const ALL: [Self; 6] = [
        Self::Pending,
        Self::Modified,
        Self::Untracked,
        Self::Conflicted,
        Self::Added,
        Self::Deleted,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "待定的文件",
            Self::Modified => "修改的文件",
            Self::Untracked => "未跟踪的文件",
            Self::Conflicted => "冲突的文件",
            Self::Added => "新增的文件",
            Self::Deleted => "删除的文件",
        }
    }
    fn includes(self, c: char) -> bool {
        match self {
            Self::Pending => true,
            Self::Modified => matches!(c, 'M' | 'T' | 'R'),
            Self::Untracked => c == '?',
            Self::Conflicted => c == 'U',
            Self::Added => matches!(c, 'A' | 'C'),
            Self::Deleted => c == 'D',
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    Path,
    ReversePath,
    Name,
    ReverseName,
    #[default]
    Status,
}
impl Order {
    pub const ALL: [Self; 5] = [
        Self::Path,
        Self::ReversePath,
        Self::Name,
        Self::ReverseName,
        Self::Status,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Path => "路径",
            Self::ReversePath => "路径 (反向)",
            Self::Name => "文件名",
            Self::ReverseName => "文件名 (反向)",
            Self::Status => "文件状态",
        }
    }
    fn compare(self, a: &Change, b: &Change) -> Ordering {
        match self {
            Self::Path => a.path.cmp(&b.path),
            Self::ReversePath => b.path.cmp(&a.path),
            Self::Name => leaf(&a.path).cmp(leaf(&b.path)),
            Self::ReverseName => leaf(&b.path).cmp(leaf(&a.path)),
            Self::Status => {
                // Conflicts need attention first. Keep new files after tracked edits.
                // Keep newly tracked files beside their untracked siblings:
                // ticking a new file should not jump it to the top.
                let rank = |code: char| {
                    (
                        code != 'U',
                        matches!(code, '?' | 'A'),
                        if code == '?' { 'A' } else { code },
                    )
                };
                rank(a.code).cmp(&rank(b.code))
            }
        }
        .then_with(|| a.path.cmp(&b.path))
    }
}
pub fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileLayout {
    #[default]
    Single,
    Columns,
    Tree,
}
impl FileLayout {
    pub const ALL: [Self; 3] = [Self::Single, Self::Columns, Self::Tree];
    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "单列",
            Self::Columns => "多列",
            Self::Tree => "树状视图",
        }
    }
}

#[derive(Default, Clone)]
pub struct FileView {
    pub filter: Filter,
    pub order: Order,
    pub layout: FileLayout,
    pub needle: String,
    pub collapsed: HashSet<String>,
}

/// Read-only commit details have just one source, and never use working tree filters.
#[derive(Default, Debug)]
pub struct Listing {
    pub rows: Vec<usize>,
    pub count: usize,
}
impl Listing {
    pub fn file<'a>(&self, items: &'a [Change], row: usize) -> Option<&'a Change> {
        items.get(*self.rows.get(row)?)
    }
    pub fn visible<'a>(&'a self, items: &'a [Change]) -> impl Iterator<Item = &'a Change> {
        self.rows.iter().map(|&i| &items[i])
    }
}

fn matches_path(f: &Change, needle: &str) -> bool {
    let contains = |path: &str| {
        path.contains(needle)
            || ((!path.is_ascii() || path.as_bytes().iter().any(u8::is_ascii_uppercase))
                && path.to_lowercase().contains(needle))
    };
    needle.is_empty() || contains(&f.path) || f.old_path.as_deref().is_some_and(contains)
}

impl FileView {
    pub fn commit_files(items: &[Change], needle: &str, order: Order) -> Listing {
        let needle = needle.to_lowercase().replace('\\', "/");
        let mut rows: Vec<_> = (0..items.len())
            .filter(|&i| matches_path(&items[i], &needle))
            .collect();
        rows.sort_unstable_by(|&i, &j| order.compare(&items[i], &items[j]));
        Listing {
            count: rows.len(),
            rows,
        }
    }
    pub fn filtered(&self) -> bool {
        self.filter != Filter::Pending || !self.needle.is_empty()
    }
}

/// Both indices refer to the same Status snapshot. Keep each side's code and
/// old path intact, particularly when a staged rename has further edits.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    index: Option<usize>,
    work: Option<usize>,
}
impl Entry {
    pub fn change(self, status: &Status, side: Side) -> Option<&Change> {
        match side {
            Side::Index => status.staged.get(self.index?),
            Side::Worktree => status.unstaged.get(self.work?),
            Side::Commit => None,
        }
    }
    pub fn primary(self, status: &Status) -> &Change {
        self.change(status, Side::Worktree)
            .or_else(|| self.change(status, Side::Index))
            .expect("entry has at least one side")
    }
    pub fn partial(self) -> bool {
        self.index.is_some() && self.work.is_some()
    }
    pub fn check(self, status: &Status) -> Check {
        if self.primary(status).code == 'U' {
            Check::Blocked
        } else if self.partial() {
            Check::Mixed
        } else if self.index.is_some() {
            Check::All
        } else {
            Check::None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    None,
    Mixed,
    All,
    Blocked,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Counts {
    pub files: usize,
    pub staged: usize,
    pub partial: usize,
    pub conflicts: usize,
}
impl Counts {
    fn add(&mut self, state: Check) {
        self.files += 1;
        match state {
            Check::All => self.staged += 1,
            Check::Mixed => {
                self.staged += 1;
                self.partial += 1;
            }
            Check::Blocked => self.conflicts += 1,
            Check::None => {}
        }
    }
    pub fn check(self) -> Check {
        if self.files == self.conflicts {
            Check::Blocked
        } else if self.staged == 0 {
            Check::None
        } else if self.files == self.staged + self.conflicts && self.partial == 0 {
            Check::All
        } else {
            Check::Mixed
        }
    }
}

#[derive(Debug)]
pub enum FileRow {
    Folder {
        path: String,
        depth: usize,
        closed: bool,
        scope: std::ops::Range<usize>,
        counts: Counts,
    },
    File {
        index: usize,
        depth: usize,
    },
}

/// Entries include folded leaves. Only the rows vector is affected by folding.
#[derive(Debug, Default)]
pub struct PendingList {
    /// In list mode the first visible.staged rows belong to the upper pane.
    /// A partially staged path has two distinct rows, one per side.
    pub split: bool,
    pub rows: Vec<FileRow>,
    entries: Vec<Entry>,
    pub total: Counts,
    pub matched: Counts,
    pub visible: Counts,
}
impl PendingList {
    pub fn worktree<'a>(&'a self, status: &'a Status) -> impl Iterator<Item = &'a Change> {
        self.entries
            .iter()
            .skip(if self.split { self.visible.staged } else { 0 })
            .filter_map(|entry| entry.change(status, Side::Worktree))
            .filter(|f| f.code != 'U')
    }
    pub fn pane(&self, side: Side) -> std::ops::Range<usize> {
        if !self.split {
            0..self.rows.len()
        } else if side == Side::Index {
            0..self.visible.staged
        } else {
            self.visible.staged..self.rows.len()
        }
    }

    pub fn entry(&self, row: usize) -> Option<Entry> {
        match self.rows.get(row)? {
            FileRow::File { index, .. } => self.entries.get(*index).copied(),
            FileRow::Folder { .. } => None,
        }
    }
    pub fn file<'a>(&self, status: &'a Status, row: usize) -> Option<&'a Change> {
        Some(self.entry(row)?.primary(status))
    }
    pub fn visible(&self) -> impl Iterator<Item = Entry> + '_ {
        self.rows.iter().filter_map(|r| match r {
            FileRow::File { index, .. } => Some(self.entries[*index]),
            FileRow::Folder { .. } => None,
        })
    }
    pub fn scope(&self, folder: Option<usize>) -> &[Entry] {
        match folder {
            None => &self.entries,
            Some(i) => match self.rows.get(i) {
                Some(FileRow::Folder { scope, .. }) => &self.entries[scope.clone()],
                _ => &[],
            },
        }
    }
    pub fn batch(&self, status: &Status, folder: Option<usize>, side: Side) -> Vec<Change> {
        self.scope(folder)
            .iter()
            .filter_map(|e| e.change(status, side))
            .filter(|f| f.code != 'U')
            .cloned()
            .collect()
    }
}

fn directory_order(a: &str, b: &str) -> Ordering {
    let parent = |path: &str| path.rfind('/').unwrap_or(0);
    let (a, b) = (&a[..parent(a)], &b[..parent(b)]);
    if a == b {
        Ordering::Equal
    } else {
        a.split('/').cmp(b.split('/'))
    }
}

impl FileView {
    pub fn build(&self, status: &Status) -> PendingList {
        self.build_with_checks(status, &CheckedFiles::default())
    }

    pub fn build_with_checks(&self, status: &Status, checked: &CheckedFiles) -> PendingList {
        if self.layout == FileLayout::Tree {
            self.tree(status)
        } else {
            self.split_list(status, checked)
        }
    }

    fn split_list(&self, status: &Status, checked: &CheckedFiles) -> PendingList {
        let capacity = status.staged.len() + status.unstaged.len();
        let mut out = PendingList {
            split: true,
            entries: Vec::with_capacity(capacity),
            ..Default::default()
        };
        let needle = self.needle.to_lowercase().replace('\\', "/");
        let staged: HashSet<_> = status.staged.iter().map(|f| f.path.as_str()).collect();
        for (side, changes) in [
            (Side::Index, &status.staged),
            (Side::Worktree, &status.unstaged),
        ] {
            let start = out.entries.len();
            for (i, file) in changes.iter().enumerate() {
                let index = side == Side::Index;
                let entry = Entry {
                    index: index.then_some(i),
                    work: (!index).then_some(i),
                };
                let state = entry.check(status);
                out.total.add(state);
                if !index && staged.contains(file.path.as_str()) {
                    out.total.partial += 1;
                }
                if self.filtered()
                    && !(self.filter.includes(file.code) && matches_path(file, &needle))
                {
                    if !checked.contains(file) {
                        continue;
                    }
                } else {
                    out.matched.add(state);
                }
                out.visible.add(state);
                out.entries.push(entry);
            }
            out.entries[start..]
                .sort_unstable_by(|a, b| self.order.compare(a.primary(status), b.primary(status)));
        }
        out.rows = (0..out.entries.len())
            .map(|index| FileRow::File { index, depth: 0 })
            .collect();
        out
    }

    fn tree(&self, status: &Status) -> PendingList {
        // Hash only the index. A worktree with no staged paths needs no hash table.
        let mut by_path: HashMap<_, _> = status
            .staged
            .iter()
            .enumerate()
            .map(|(i, f)| (f.path.as_str(), i))
            .collect();
        let mut out = PendingList::default();
        out.entries
            .reserve(status.unstaged.len().max(status.staged.len()));
        let needle = self.needle.to_lowercase().replace('\\', "/");
        let mut add = |entry: Entry| {
            let check = entry.check(status);
            out.total.add(check);
            if self.filtered() {
                let mut changes = [
                    entry.change(status, Side::Worktree),
                    entry.change(status, Side::Index),
                ]
                .into_iter()
                .flatten();
                if !changes.clone().any(|f| self.filter.includes(f.code))
                    || !changes.any(|f| matches_path(f, &needle))
                {
                    return;
                }
            }
            out.matched.add(check);
            out.entries.push(entry);
        };
        for (i, f) in status.unstaged.iter().enumerate() {
            add(Entry {
                index: by_path.remove(f.path.as_str()),
                work: Some(i),
            });
        }
        for i in by_path.into_values() {
            add(Entry {
                index: Some(i),
                work: None,
            });
        }
        let order = self.order;
        out.entries.sort_unstable_by(|a, b| {
            let (a, b) = (a.primary(status), b.primary(status));
            let dirs = directory_order(&a.path, &b.path);
            if !dirs.is_eq() {
                return if order == Order::ReversePath {
                    dirs.reverse()
                } else {
                    dirs
                };
            }
            // Siblings share their entire directory prefix. Comparing the full
            // paths also orders their names, without scanning for '/' again.
            match order {
                Order::Name => a.path.cmp(&b.path),
                Order::ReverseName => b.path.cmp(&a.path),
                _ => order.compare(a, b),
            }
        });
        out.rows.reserve(out.entries.len());
        // Component-wise sorting guarantees a contiguous, filtered range for
        // each directory, including all descendants of a collapsed node.
        let mut stack: Vec<(&str, usize)> = Vec::new();
        for (index, entry) in out.entries.iter().enumerate() {
            let path = &entry.primary(status).path;
            let state = entry.check(status);
            let mut hidden = false;
            let mut depth = 0;
            for (end, _) in path.match_indices('/') {
                let dir = &path[..end];
                if stack.get(depth).is_none_or(|(old, _)| *old != dir) {
                    stack.truncate(depth);
                    stack.push((dir, out.rows.len()));
                    out.rows.push(FileRow::Folder {
                        path: dir.into(),
                        depth,
                        closed: self.collapsed.contains(dir),
                        scope: index..index,
                        counts: Counts::default(),
                    });
                }
                if let FileRow::Folder {
                    closed,
                    scope,
                    counts,
                    ..
                } = &mut out.rows[stack[depth].1]
                {
                    scope.end = index + 1;
                    counts.add(state);
                    if *closed {
                        hidden = true;
                        break;
                    }
                }
                depth += 1;
            }
            if !hidden {
                stack.truncate(depth);
                out.rows.push(FileRow::File { index, depth });
                out.visible.add(state);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;

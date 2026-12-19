//! Projections contain row indices into one immutable Status snapshot.
//! Folders never become pathspecs, so a batch only touches visible leaves.
use git_model::{Change, Side, Status};
use std::{cmp::Ordering, collections::HashSet};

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
                let rank = |code: char| (code != 'U', code == '?', code);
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
            Self::Single => "平面列表 (单列)",
            Self::Columns => "平面列表 (多列)",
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
    pub collapsed: [HashSet<String>; 2],
}
#[derive(Debug)]
pub enum FileRow {
    Folder {
        path: String,
        depth: usize,
        closed: bool,
    },
    File {
        index: usize,
        depth: usize,
    },
}
#[derive(Default, Debug)]
pub struct Listing {
    pub rows: Vec<FileRow>,
    pub count: usize,
}

impl Listing {
    pub fn file<'a>(&self, items: &'a [Change], row: usize) -> Option<&'a Change> {
        match self.rows.get(row)? {
            FileRow::File { index, .. } => items.get(*index),
            FileRow::Folder { .. } => None,
        }
    }
    pub fn visible_in(&self, items: &[Change], dir: &str) -> Vec<Change> {
        self.visible(items)
            .filter(|f| f.path.strip_prefix(dir).is_some_and(|p| p.starts_with('/')))
            .cloned()
            .collect()
    }
    pub fn visible<'a>(&'a self, items: &'a [Change]) -> impl Iterator<Item = &'a Change> {
        self.rows.iter().filter_map(|row| match row {
            FileRow::File { index, .. } => items.get(*index),
            _ => None,
        })
    }
}
impl FileView {
    /// History views share the same ordering and path matching without borrowing
    /// the worktree filters or its two sets of folded directories.
    pub fn commit_files(items: &[Change], needle: &str, order: Order) -> Listing {
        Self {
            needle: needle.into(),
            order,
            layout: FileLayout::Single,
            ..Default::default()
        }
        .list(items, Side::Commit)
    }
    pub fn build(&self, status: &Status) -> [Listing; 2] {
        [
            self.list(&status.staged, Side::Index),
            self.list(&status.unstaged, Side::Worktree),
        ]
    }
    pub fn narrow(&self, side: Side) -> bool {
        self.filter != Filter::Pending
            || !self.needle.is_empty()
            || (self.layout == FileLayout::Tree && !self.collapsed[side as usize].is_empty())
    }
    fn list(&self, items: &[Change], side: Side) -> Listing {
        // Porcelain often arrives in path order. Check the boundary between
        // tracked and untracked paths too before skipping the index vector.
        if self.layout != FileLayout::Tree
            && !self.narrow(side)
            && items.is_sorted_by(|a, b| self.order.compare(a, b).is_le())
        {
            return Listing {
                rows: (0..items.len())
                    .map(|index| FileRow::File { index, depth: 0 })
                    .collect(),
                count: items.len(),
            };
        }
        let needle = self.needle.to_lowercase().replace('\\', "/");
        // The common case is an ASCII path already in lower case. Avoid allocating
        // a second path per matching row during incremental searches.
        let contains = |path: &str| {
            if path.is_ascii() && !path.as_bytes().iter().any(u8::is_ascii_uppercase) {
                path.contains(&needle)
            } else {
                path.to_lowercase().contains(&needle)
            }
        };
        let mut indices: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                self.filter.includes(f.code)
                    && (needle.is_empty()
                        || contains(&f.path)
                        || f.old_path.as_ref().is_some_and(|p| contains(p)))
            })
            .map(|(i, _)| i)
            .collect();
        let order = self.order;
        indices.sort_unstable_by(|&i, &j| {
            let a = &items[i];
            let b = &items[j];
            if self.layout == FileLayout::Tree {
                // Compare whole components so a/, a-b/ and a/sub/ cannot interleave.
                let ad = a.path.rsplit_once('/').map(|(p, _)| p);
                let bd = b.path.rsplit_once('/').map(|(p, _)| p);
                if ad != bd {
                    let by_dir = ad
                        .into_iter()
                        .flat_map(|p| p.split('/'))
                        .cmp(bd.into_iter().flat_map(|p| p.split('/')));
                    return if order == Order::ReversePath {
                        by_dir.reverse()
                    } else {
                        by_dir
                    };
                }
            }
            order.compare(a, b)
        });
        if self.layout != FileLayout::Tree {
            return Listing {
                count: indices.len(),
                rows: indices
                    .into_iter()
                    .map(|index| FileRow::File { index, depth: 0 })
                    .collect(),
            };
        }
        // Emit the hierarchy once. An explicit stack avoids recursion for deep paths.
        let collapsed = &self.collapsed[side as usize];
        let mut out = Listing {
            rows: Vec::with_capacity(indices.len()),
            count: 0,
        };
        let mut stack: Vec<(&str, bool)> = Vec::new();
        for index in indices {
            let path = &items[index].path;
            let mut depth = 0;
            let mut hidden = false;
            for (end, _) in path.match_indices('/') {
                let dir = &path[..end];
                if stack.get(depth).is_none_or(|(old, _)| *old != dir) {
                    stack.truncate(depth);
                    let closed = collapsed.contains(dir);
                    stack.push((dir, closed));
                    out.rows.push(FileRow::Folder {
                        path: dir.into(),
                        depth,
                        closed,
                    });
                }
                if stack[depth].1 {
                    hidden = true;
                    break;
                }
                depth += 1;
            }
            if !hidden {
                stack.truncate(depth);
                out.rows.push(FileRow::File { index, depth });
                out.count += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flat_order_checks_untracked_boundary() {
        for paths in [["a", "b", "z"], ["b", "z", "a"]] {
            let s = Status {
                unstaged: paths
                    .into_iter()
                    .enumerate()
                    .map(|(i, path)| {
                        Change::from_path(
                            path.into(),
                            if i == 2 { '?' } else { 'M' },
                            Side::Worktree,
                        )
                    })
                    .collect(),
                ..Default::default()
            };
            let default = FileView::default().build(&s);
            let grouped = default[1]
                .visible(&s.unstaged)
                .map(|f| f.code)
                .collect::<Vec<_>>();
            assert_eq!(grouped, ['M', 'M', '?']);
            let lists = FileView {
                order: Order::Path,
                ..Default::default()
            }
            .build(&s);
            let names = lists[1]
                .visible(&s.unstaged)
                .map(|f| f.path.as_str())
                .collect::<Vec<_>>();
            assert_eq!(names, ["a", "b", "z"]);
        }
    }
    fn fixture() -> Status {
        let unstaged = [
            ("a/b/x.txt", '?'),
            ("a-b/foo", 'M'),
            ("a/z", 'U'),
            ("Root", 'D'),
            ("a/测试.TXT", 'M'),
        ]
        .into_iter()
        .map(|(p, c)| Change::from_path(p.into(), c, Side::Worktree))
        .collect();
        Status {
            unstaged,
            staged: vec![Change::from_path("a/z".into(), 'A', Side::Index)],
            ..Default::default()
        }
    }
    #[test]
    fn nested_folders_are_unique_and_scoped() {
        let s = fixture();
        for order in Order::ALL {
            let mut view = FileView {
                layout: FileLayout::Tree,
                order,
                ..Default::default()
            };
            let [_, all] = view.build(&s);
            assert_eq!((all.rows.len(), all.count), (8, 5));
            view.collapsed[1].insert("a".into());
            let [index, work] = view.build(&s);
            assert_eq!((index.count, work.count), (1, 2));
            assert!(work.visible(&s.unstaged).all(|f| !f.path.starts_with("a/")));
        }
    }
    #[test]
    fn directory_actions_honor_filter_collapsed_descendants_and_path_boundaries() {
        let status = fixture();
        let mut view = FileView {
            layout: FileLayout::Tree,
            ..Default::default()
        };
        view.collapsed[1].insert("a/b".into());
        let [_, work] = view.build(&status);
        let visible = work.visible_in(&status.unstaged, "a");
        assert_eq!(visible.len(), 2);
        assert!(
            visible
                .iter()
                .all(|f| matches!(f.path.as_str(), "a/z" | "a/测试.TXT"))
        );
        view.needle = "txt".into();
        let [_, work] = view.build(&status);
        assert_eq!(work.visible_in(&status.unstaged, "a").len(), 1);
        view.collapsed[1].insert("a".into());
        assert!(
            view.build(&status)[1]
                .visible_in(&status.unstaged, "a")
                .is_empty()
        );
    }
    #[test]
    fn commit_filter_checks_both_rename_paths_and_preserves_input_order() {
        let mut rename = Change::from_path("moved/z.rs".into(), 'R', Side::Commit);
        rename.old_path = Some("旧目录/测试.RS".into());
        let files = [
            rename,
            Change::from_path("moved/a.rs".into(), 'A', Side::Commit),
        ];
        let filtered = FileView::commit_files(&files, r"旧目录\测试.rs", Order::Path);
        assert_eq!(filtered.count, 1);
        assert_eq!(filtered.file(&files, 0).unwrap().path, "moved/z.rs");
        let all = FileView::commit_files(&files, "moved", Order::Name);
        assert_eq!(all.file(&files, 0).unwrap().path, "moved/a.rs");
        assert_eq!(files[0].path, "moved/z.rs");
    }
    #[test]
    fn filter_by_code_unicode_and_windows_path() {
        let s = fixture();
        let mut view = FileView {
            needle: r"A\测试.txt".into(),
            order: Order::Name,
            ..Default::default()
        };
        let [_, work] = view.build(&s);
        assert_eq!(work.count, 1);
        assert_eq!(work.file(&s.unstaged, 0).unwrap().path, "a/测试.TXT");
        view.needle.clear();
        for (filter, count) in Filter::ALL.into_iter().zip([5, 2, 1, 1, 0, 1]) {
            view.filter = filter;
            assert_eq!(view.build(&s)[1].count, count);
        }
    }
}

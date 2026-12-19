use super::*;
fn file(path: &str, code: char, side: Side) -> Change {
    Change::from_path(path.into(), code, side)
}
fn fixture() -> Status {
    Status {
        staged: vec![
            file("a/b/x.txt", 'M', Side::Index),
            file("a/done.txt", 'A', Side::Index),
        ],
        unstaged: [
            ("a/b/x.txt", 'M'),
            ("a-b/foo.txt", 'M'),
            ("a/z", 'U'),
            ("Root", 'D'),
            ("a/测试.TXT", '?'),
        ]
        .into_iter()
        .map(|(p, c)| file(p, c, Side::Worktree))
        .collect(),
        ..Default::default()
    }
}
fn folder(list: &PendingList, path: &str) -> usize {
    list.rows
        .iter()
        .position(|row| matches!(row,FileRow::Folder{path:p,..} if p==path))
        .unwrap()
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
        let all = view.build(&s);
        assert_eq!((all.rows.len(), all.visible.files), (9, 6));
        assert_eq!(
            all.visible,
            Counts {
                files: 6,
                staged: 2,
                partial: 1,
                conflicts: 1
            }
        );
        view.collapsed.insert("a".into());
        let list = view.build(&s);
        assert_eq!((list.visible.files, list.visible.staged), (2, 0));
        assert_eq!(all.total, list.matched);
        let i = folder(&list, "a");
        assert_eq!(list.scope(Some(i)).len(), 4);
        assert!(
            matches!(list.rows[i],FileRow::Folder{counts,..} if counts.check()==Check::Mixed && counts.partial==1)
        );
        let staged = list.batch(&s, Some(i), Side::Worktree);
        assert_eq!(staged.len(), 2);
        assert!(
            staged
                .iter()
                .all(|f| matches!(f.path.as_str(), "a/b/x.txt" | "a/测试.TXT"))
        );
    }
}
#[test]
fn directory_actions_include_folded_matches_and_preserve_hidden_paths() {
    let s = fixture();
    let mut view = FileView {
        layout: FileLayout::Tree,
        needle: "x.txt".into(),
        ..Default::default()
    };
    for path in ["a/b", "a"] {
        view.collapsed.insert(path.into());
        let list = view.build(&s);
        assert_eq!(list.visible.files, 0);
        assert_eq!(list.matched.files, 1);
        let i = folder(&list, "a");
        assert_eq!(list.batch(&s, Some(i), Side::Index), s.staged[..1]);
        assert_eq!(list.batch(&s, Some(i), Side::Worktree), s.unstaged[..1]);
    }
}
#[test]
fn staged_rename_keeps_old_path_only_on_index_side() {
    let mut s = fixture();
    s.staged[0].code = 'R';
    s.staged[0].old_path = Some("old/file.rs".into());
    let list = FileView {
        layout: FileLayout::Tree,
        needle: "old/".into(),
        ..Default::default()
    }
    .build(&s);
    assert_eq!(list.visible.files, 1);
    let entry = list.visible().next().unwrap();
    assert_eq!(entry.check(&s), Check::Mixed);
    assert_eq!(entry.primary(&s), &s.unstaged[0]);
    assert_eq!(entry.change(&s, Side::Index), Some(&s.staged[0]));
}
#[test]
fn flat_order_checks_untracked_boundary() {
    let mut s = fixture();
    s.unstaged.reverse();
    let list = FileView::default().build(&s);
    assert_eq!(list.file(&s, 2).unwrap().code, 'U');
    assert_eq!(list.file(&s, 6).unwrap().code, '?');
    let list = FileView {
        order: Order::Path,
        ..Default::default()
    }
    .build(&s);
    for side in [Side::Index, Side::Worktree] {
        assert!(
            list.pane(side)
                .map(|i| &list.file(&s, i).unwrap().path)
                .is_sorted()
        );
    }
    assert_eq!((list.visible.files, list.total.partial), (7, 1));
}
#[test]
fn filter_by_code_unicode_and_windows_path() {
    let s = fixture();
    let mut view = FileView {
        needle: r"A\测试.txt".into(),
        order: Order::Name,
        ..Default::default()
    };
    let list = view.build(&s);
    assert_eq!(list.visible.files, 1);
    assert_eq!(list.file(&s, 0).unwrap().path, "a/测试.TXT");
    view.needle.clear();
    for (filter, count) in Filter::ALL.into_iter().zip([7, 3, 1, 1, 1, 1]) {
        view.filter = filter;
        assert_eq!(view.build(&s).visible.files, count);
    }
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
fn new_file_keeps_its_position_when_checked() {
    let mut s = fixture();
    let names = |s: &Status| {
        FileView {
            layout: FileLayout::Tree,
            ..Default::default()
        }
        .build(s)
        .visible()
        .map(|e| e.primary(s).path.clone())
        .collect::<Vec<_>>()
    };
    let before = names(&s);
    let f = s.unstaged.pop().unwrap();
    s.staged.push(file(&f.path, 'A', Side::Index));
    assert_eq!(before, names(&s));
}
#[test]
fn check_state_is_scoped_to_eligible_changes() {
    let mut s = Status {
        unstaged: vec![file("conflict", 'U', Side::Worktree)],
        ..Default::default()
    };
    let view = FileView {
        layout: FileLayout::Tree,
        ..Default::default()
    };
    let list = view.build(&s);
    assert_eq!(list.matched.check(), Check::Blocked);
    assert!(list.batch(&s, None, Side::Worktree).is_empty());
    s.staged.push(file("src/a", 'M', Side::Index));
    assert_eq!(view.build(&s).matched.check(), Check::All);
    s.unstaged.push(file("src/a", 'M', Side::Worktree));
    assert_eq!(view.build(&s).matched.check(), Check::Mixed);
    s.staged.clear();
    assert_eq!(view.build(&s).matched.check(), Check::None);
}

#[test]
fn split_panes_keep_sides_independent_for_partial_files() {
    let mut s = fixture();
    s.staged[0].code = 'A';
    let view = FileView {
        filter: Filter::Added,
        ..Default::default()
    };
    let mut checked = CheckedFiles::default();
    let list = view.build(&s);
    assert_eq!(list.pane(Side::Index), 0..2);
    assert!(list.pane(Side::Worktree).is_empty());
    checked.select_all(&s, &list);
    assert_eq!(checked.count(), 0);
    checked.toggle(&s.unstaged[0]);
    let list = view.build_with_checks(&s, &checked);
    assert_eq!(list.matched.files, 2);
    assert_eq!(list.visible.files, 3);
    assert_eq!(list.file(&s, 2), Some(&s.unstaged[0]));
    assert!(!checked.contains(&s.staged[0]));
    assert_eq!(checked.batch(&s), s.unstaged[..1]);
}

#[test]
fn search_pins_checks_but_does_not_expand_the_tree_scope() {
    let s = fixture();
    let mut checks = CheckedFiles::default();
    checks.toggle(&s.unstaged[3]);
    let mut view = FileView {
        needle: "foo.txt".into(),
        ..Default::default()
    };
    let list = view.build_with_checks(&s, &checks);
    assert_eq!((list.matched.files, list.visible.files), (1, 2));
    checks.select_all(&s, &list);
    assert_eq!(checks.count(), 2);
    assert_eq!(
        checks.batch(&s),
        vec![s.unstaged[1].clone(), s.unstaged[3].clone()]
    );
    view.layout = FileLayout::Tree;
    let tree = view.build_with_checks(&s, &checks);
    assert_eq!(tree.batch(&s, None, Side::Worktree), s.unstaged[1..2]);
    assert_eq!(tree.matched.check(), Check::None);
    view.layout = FileLayout::List;
    let restored = view.build_with_checks(&s, &checks);
    assert_eq!((restored.matched.files, restored.visible.files), (1, 2));
    assert_eq!(checks.count(), 2);
    checks.clear();
    assert_eq!(view.build_with_checks(&s, &checks).visible.files, 1);
    assert!(checks.batch(&s).is_empty());
}

#[test]
fn refresh_drops_staged_deleted_and_conflicting_checks_without_selecting_new_files() {
    let mut s = fixture();
    let mut checks = CheckedFiles::default();
    checks.select_all(&s, &FileView::default().build(&s));
    assert_eq!(checks.count(), 4);
    let snapshot = checks.clone();
    s.unstaged.remove(0);
    s.unstaged.pop();
    s.unstaged[0].code = 'U';
    s.unstaged.reverse();
    s.unstaged.push(file("new", '?', Side::Worktree));
    checks.reconcile(&s);
    assert_eq!(checks.count(), 1);
    assert_eq!(checks.batch(&s)[0].path, "Root");
    assert_eq!(snapshot.count(), 4);
    s.unstaged.push(file("a/b/x.txt", 'M', Side::Worktree));
    checks.reconcile(&s);
    assert_eq!(checks.count(), 1);
}

#[test]
fn selection_cannot_cross_panes_or_mark_both_sides_of_one_file() {
    let s = fixture();
    let list = FileView::default().build(&s);
    let mut selection = crate::Selection::default();
    let find = |f: &Change| {
        (0..list.rows.len())
            .find(|&i| list.file(&s, i) == Some(f))
            .unwrap()
    };
    selection.click(&s, &list, find(&s.staged[0]), false, false);
    assert!(!selection.includes(&s.unstaged[0]));
    selection.click(&s, &list, find(&s.unstaged[0]), true, true);
    assert_eq!(selection.count(), 1);
    assert!(!selection.includes(&s.staged[0]));
    assert!(selection.includes(&s.unstaged[0]));
}

#[test]
fn tree_keeps_directory_order_when_sorting_by_leaf() {
    let s = Status {
        unstaged: ["b/7", "a/z", "a/b", "b/1", "root"]
            .into_iter()
            .map(|p| file(p, '?', Side::Worktree))
            .collect(),
        ..Default::default()
    };
    for (order, expected) in [
        (Order::Name, ["root", "a/b", "a/z", "b/1", "b/7"]),
        (Order::ReverseName, ["root", "a/z", "a/b", "b/7", "b/1"]),
    ] {
        let view = FileView {
            layout: FileLayout::Tree,
            order,
            ..Default::default()
        };
        let list = view.build(&s);
        assert!(
            list.visible()
                .map(|e| e.primary(&s).path.as_str())
                .eq(expected)
        );
    }
}

#[test]
fn switching_modes_preserves_type_filter_search_and_checks() {
    let s = fixture();
    let mut checks = CheckedFiles::default();
    checks.toggle(&s.unstaged[1]);
    let mut view = FileView {
        filter: Filter::Untracked,
        needle: "测试".into(),
        ..Default::default()
    };
    assert_eq!(view.layout, FileLayout::List);
    for layout in [FileLayout::List, FileLayout::Tree, FileLayout::List] {
        view.layout = layout;
        let list = view.build_with_checks(&s, &checks);
        let split = layout == FileLayout::List;
        assert_eq!(list.split, split);
        assert_eq!(list.matched.files, 1);
        assert_eq!(list.visible.files, if split { 2 } else { 1 });
        assert!(list.visible().any(|e| e.primary(&s) == &s.unstaged[4]));
        assert_eq!(checks.batch(&s), s.unstaged[1..2]);
    }
}

#[test]
fn history_retains_its_own_file_sort_options() {
    let files = [
        file("z/a", 'M', Side::Commit),
        file("a/b", 'A', Side::Commit),
        file("b/c", 'D', Side::Commit),
    ];
    for (order, expected) in [
        (Order::Path, [1, 2, 0]),
        (Order::ReversePath, [0, 2, 1]),
        (Order::Name, [0, 1, 2]),
        (Order::ReverseName, [2, 1, 0]),
        (Order::Status, [2, 0, 1]),
    ] {
        assert!(Order::ALL.contains(&order));
        assert_eq!(FileView::commit_files(&files, "", order).rows, expected);
    }
}

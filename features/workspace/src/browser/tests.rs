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
        needle: "old/".into(),
        ..Default::default()
    }
    .build(&s);
    assert_eq!(list.visible.files, 1);
    let entry = list.entry(0).unwrap();
    assert_eq!(entry.check(&s), Check::Mixed);
    assert_eq!(entry.primary(&s), &s.unstaged[0]);
    assert_eq!(entry.change(&s, Side::Index), Some(&s.staged[0]));
}
#[test]
fn flat_order_checks_untracked_boundary() {
    let mut s = fixture();
    s.unstaged.reverse();
    let list = FileView::default().build(&s);
    assert_eq!(list.file(&s, 0).unwrap().code, 'U');
    assert_eq!(list.file(&s, 5).unwrap().code, '?');
    let list = FileView {
        order: Order::Path,
        ..Default::default()
    }
    .build(&s);
    assert!(list.visible().map(|e| &e.primary(&s).path).is_sorted());
    assert_eq!(list.visible.files, 6);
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
    for (filter, count) in Filter::ALL.into_iter().zip([6, 2, 1, 1, 1, 1]) {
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
        FileView::default()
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
    let view = FileView::default();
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

use super::{CheckedFiles, DeleteUntracked, Discard, FileMenu, Selection, Target};
use git_model::{Change, Side, Status};
use workspace::{FileLayout, FileView};

fn file(path: &str, code: char) -> Change {
    Change::from_path(path.into(), code, Side::Worktree)
}

fn labels(menu: &FileMenu) -> Vec<String> {
    let mut entries = vec![
        ("stage", "暂存文件".into()),
        ("path", "复制文件路径".into()),
    ];
    menu.add_entries(&mut entries);
    entries
        .into_iter()
        .map(|(_, label)| label.to_string())
        .collect()
}

#[test]
fn shift_click_uses_the_whole_highlight_and_preserves_other_checks() {
    let status = Status {
        unstaged: ["a", "b", "c", "d"].map(|p| file(p, 'M')).into(),
        ..Default::default()
    };
    let list = FileView::default().build(&status);
    let mut selection = Selection::default();
    selection.click(&status, &list, 0, false, false);
    selection.click(&status, &list, 2, false, true);
    let menu = |index: usize, checked: &CheckedFiles| {
        FileMenu::new(
            &Target::File(status.unstaged[index].clone()),
            &status,
            &list,
            &selection,
            checked,
            1,
        )
        .unwrap()
    };
    let mut checked = CheckedFiles::default();
    checked.toggle(&status.unstaged[1]);
    checked.toggle(&status.unstaged[3]);
    for index in 0..3 {
        let group = menu(index, &checked);
        assert_eq!(group.files, status.unstaged[..3]);
        assert!(group.confirm(Discard));
        assert_eq!(
            labels(&group),
            ["勾选文件（3）", "丢弃改动（3）", "复制文件路径"]
        );
    }
    let outside = menu(3, &checked);
    assert_eq!(outside.files, status.unstaged[3..]);
    assert!(!outside.confirm(Discard));
    assert_eq!(labels(&outside), ["取消勾选", "丢弃改动", "复制文件路径"]);
    assert!(!checked.toggle_batch(&menu(1, &checked).files));
    assert_eq!(checked.count(), 4);
    assert_eq!(labels(&menu(0, &checked))[0], "取消勾选（3）");
    assert!(checked.toggle_batch(&menu(2, &checked).files));
    assert_eq!(checked.batch(&status), status.unstaged[3..]);
}

#[test]
fn ctrl_mixed_selection_separates_commands_even_if_only_one_file_qualifies() {
    let status = Status {
        unstaged: vec![file("a", 'M'), file("b", 'M'), file("c", '?')],
        ..Default::default()
    };
    let list = FileView::default().build(&status);
    let mut selection = Selection::default();
    let clicked = Target::File(status.unstaged[2].clone());
    let menu = |s: &Selection| {
        FileMenu::new(&clicked, &status, &list, s, &CheckedFiles::default(), 0).unwrap()
    };
    let single = menu(&selection);
    assert_eq!(labels(&single), ["勾选文件", "删除文件", "复制文件路径"]);
    assert!(single.confirm(DeleteUntracked));
    selection.click(&status, &list, 0, false, false);
    selection.click(&status, &list, 2, true, false);
    let mixed = menu(&selection);
    assert_eq!(
        labels(&mixed),
        [
            "勾选文件（2）",
            "丢弃改动（1）",
            "删除文件（1）",
            "复制文件路径"
        ]
    );
    assert!(mixed.confirm(Discard) && mixed.confirm(DeleteUntracked));
    assert_eq!(mixed.files, [file("a", 'M'), file("c", '?')]);
}

#[test]
fn folder_includes_filtered_and_folded_files_but_skips_non_targets() {
    let status = Status {
        unstaged: vec![
            file("src/a.md", 'M'),
            file("src/sub/a.txt", 'D'),
            file("src/new", '?'),
            file("src/conflict", 'U'),
            file("src-other/a.txt", 'M'),
        ],
        staged: vec![Change::from_path("src/staged".into(), 'M', Side::Index)],
        ..Default::default()
    };
    let view = FileView {
        layout: FileLayout::Tree,
        needle: "a.txt".into(),
        collapsed: ["src".into()].into(),
        ..Default::default()
    };
    let menu = FileMenu::new(
        &Target::Folder("src".into()),
        &status,
        &view.build(&status),
        &Selection::default(),
        &CheckedFiles::default(),
        0,
    )
    .unwrap();
    assert_eq!(menu.files, status.unstaged[..2]);
    assert_eq!((menu.hidden, menu.discard, menu.delete), (2, 2, 0));
    assert!(menu.confirm(Discard));
    assert_eq!(labels(&menu)[2], "丢弃目录改动（2）");
}

#[test]
fn partial_file_uses_worktree_only_in_tree_or_lower_pane() {
    let staged = Change::from_path("a".into(), 'M', Side::Index);
    let status = Status {
        staged: vec![staged.clone()],
        unstaged: vec![file("a", 'M')],
        ..Default::default()
    };
    let menu = |layout| {
        FileMenu::new(
            &Target::File(staged.clone()),
            &status,
            &FileView {
                layout,
                ..Default::default()
            }
            .build(&status),
            &Selection::default(),
            &CheckedFiles::default(),
            1,
        )
    };
    assert!(menu(FileLayout::List).is_none());
    let tree = menu(FileLayout::Tree).unwrap();
    assert_eq!(tree.files, status.unstaged);
    assert_eq!(tree.discard, 1);
    assert_eq!(tree.uncheck, None);
}

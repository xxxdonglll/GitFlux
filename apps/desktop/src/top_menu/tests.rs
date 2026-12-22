use super::{Change, GROUPS, Page, Refs, Scope, Side, Status, id, registered_commands};

fn scope<'a>(page: Page, status: &'a Status, refs: &'a Refs) -> Scope<'a> {
    Scope {
        page,
        repository: page != Page::Home,
        status,
        refs,
        file: None,
        stash: false,
        can_discard: false,
        can_blame: false,
        unstage_matches: false,
        last_push: false,
    }
}

fn rows(scope: &Scope<'_>, group: &'static str) -> Vec<&'static str> {
    scope
        .items(&registered_commands(), group)
        .map(|c| c.id)
        .collect()
}

#[test]
fn removed_entries_stay_registered_and_keep_their_shortcuts() {
    let registry = registered_commands();
    let mut hidden = registry
        .commands()
        .iter()
        .filter(|c| c.menu.is_empty())
        .map(|c| c.id)
        .collect::<Vec<_>>();
    hidden.sort_unstable();
    assert_eq!(
        hidden,
        [
            "all",
            "applystash",
            "branch",
            "close",
            "commit",
            "criteria",
            "current",
            "deletebranch",
            "explorer",
            "fetch",
            "git-credentials",
            "history",
            "jump",
            "merge",
            "merge-external",
            "organize",
            "pick",
            "pull",
            "push",
            "remote",
            "rename",
            "repo-user",
            "revert",
            "search",
            "stash",
            "tag",
            "undo-local",
        ]
    );
    for c in registry.commands() {
        if !c.shortcut.is_empty() {
            assert_eq!(registry.for_key(c.shortcut), Some(c.id));
        }
        assert!(c.menu.is_empty() || GROUPS.iter().any(|(group, _)| c.menu == *group));
    }
    for (key, command) in [
        ("ctrl-o", "open"),
        ("ctrl-w", "close"),
        ("ctrl-1", "commit"),
        ("ctrl-2", "history"),
        ("ctrl-f", "search"),
        ("ctrl-g", "jump"),
        ("ctrl-shift-a", "stageall"),
        ("f1", "about"),
        ("f5", "refresh"),
    ] {
        assert_eq!(registry.for_key(key), Some(command));
    }
    for ((group, _), expected) in GROUPS.iter().zip([4, 9, 9, 8]) {
        assert_eq!(
            registry
                .commands()
                .iter()
                .filter(|c| c.menu == *group && c.id != "stats")
                .count(),
            expected
        );
    }
}

#[test]
fn only_nonempty_groups_are_exposed_and_keep_their_access_keys() {
    let registry = registered_commands();
    let status = Status::default();
    let refs = Refs::default();
    let home = scope(Page::Home, &status, &refs);
    assert_eq!(rows(&home, id::FILE), ["open", "quit"]);
    let open = home.items(&registry, id::FILE).next().unwrap();
    assert_eq!(open.label, id::ADD_LOCAL_REPOSITORY);
    assert_eq!(rows(&home, id::TOOLS), ["settings", "about"]);
    assert_eq!(
        home.groups(&registry).collect::<Vec<_>>(),
        [(id::FILE, "F"), (id::TOOLS, "T")]
    );
    let history = scope(Page::History, &status, &refs);
    assert_eq!(
        rows(&history, id::FILE),
        ["create", "open", "clone", "quit"]
    );
    assert_eq!(rows(&history, id::REPOSITORY), ["refresh"]);
    assert!(!rows(&history, id::TOOLS).contains(&"settings"));
    assert_eq!(
        history.groups(&registry).collect::<Vec<_>>(),
        [(id::FILE, "F"), (id::REPOSITORY, "R"), (id::TOOLS, "T")]
    );
    assert_eq!(GROUPS[2], (id::ACTIONS, "A"));
}

#[test]
fn file_and_stash_commands_only_fill_gaps_in_the_page() {
    let file = Change::from_path("main.rs".into(), 'M', Side::Worktree);
    let staged = Change::from_path("config.rs".into(), 'M', Side::Index);
    let status = Status {
        staged: vec![staged.clone()],
        unstaged: vec![file.clone()],
        ..Default::default()
    };
    let refs = Refs::default();
    let mut view = scope(Page::Files, &status, &refs);
    assert!(rows(&view, id::ACTIONS).is_empty());
    view.file = Some(&file);
    assert_eq!(rows(&view, id::ACTIONS), ["copy-path"]);
    view.can_discard = true;
    view.can_blame = true;
    assert_eq!(rows(&view, id::ACTIONS), ["copy-path", "discard"]);
    view.file = Some(&staged);
    assert_eq!(rows(&view, id::ACTIONS), ["copy-path", "blame"]);
    view.file = None;
    view.unstage_matches = true;
    assert_eq!(rows(&view, id::ACTIONS), ["unstageall"]);
    view.file = Some(&file);
    for page in [Page::History, Page::Search, Page::Stash] {
        view.page = page;
        assert_eq!(rows(&view, id::ACTIONS), ["stageall", "unstageall"]);
    }
    view.stash = true;
    let registry = registered_commands();
    let labels = view
        .items(&registry, id::ACTIONS)
        .map(|c| c.label)
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        [
            id::COPY_STASH_ID,
            id::STAGE_REPOSITORY,
            id::UNSTAGE_REPOSITORY
        ]
    );
}

#[test]
fn operation_commands_follow_the_git_operation_and_skip_the_files_banner() {
    let refs = Refs::default();
    for op in ["merge", "rebase", "cherry-pick", "revert"] {
        for conflicts in [0, 1] {
            let status = Status {
                operation: Some(op.into()),
                conflicts,
                ..Default::default()
            };
            let actions = rows(&scope(Page::History, &status, &refs), id::ACTIONS);
            assert!(actions.contains(&"abort"));
            assert_eq!(actions.contains(&"continue"), conflicts == 0);
            assert_eq!(actions.contains(&"skip"), op != "merge");
            assert!(rows(&scope(Page::Files, &status, &refs), id::ACTIONS).is_empty());
        }
    }
}

#[test]
fn advanced_sync_requires_the_corresponding_remote_tag_or_push() {
    let refs = Refs {
        remote_names: vec!["origin".into()],
        ..Default::default()
    };
    let status = Status::default();
    assert_eq!(
        rows(&scope(Page::History, &status, &refs), id::REPOSITORY),
        ["refresh", "fetch-tags", "remote-edit", "remote-remove"]
    );
    let refs = Refs {
        tags: vec!["v1".into()],
        ..refs
    };
    let status = Status {
        upstream: "origin/main".into(),
        head: Some("abc".into()),
        ..status
    };
    let mut history = scope(Page::History, &status, &refs);
    history.last_push = true;
    let items = rows(&history, id::REPOSITORY);
    for id in ["verify-push", "push-tag", "push-lease"] {
        assert!(items.contains(&id));
    }
}

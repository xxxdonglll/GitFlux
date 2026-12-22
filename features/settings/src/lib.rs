use extension_api::{Command, Module};
use platform::limits::MAX_FETCH_MINUTES;
pub fn module() -> Module {
    Module {
        panels: &["settings"],
        commands: &[
            Command {
                id: "terminal",
                label: i18n::id::TERMINAL,
                menu: i18n::id::TOOLS,
                shortcut: "ctrl-`",
                icon: "terminal",
                needs_repo: true,
            },
            Command {
                id: "explorer",
                label: i18n::id::FILE_EXPLORER,
                menu: "",
                shortcut: "ctrl-e",
                icon: "folder-open",
                needs_repo: true,
            },
            Command {
                id: "edit-current",
                label: i18n::id::OPEN_WORKING_FILE_IN_EDITOR,
                menu: i18n::id::TOOLS,
                shortcut: "ctrl-alt-e",
                icon: "pencil",
                needs_repo: true,
            },
            Command {
                id: "diff-external",
                label: i18n::id::EXTERNAL_DIFF,
                menu: i18n::id::TOOLS,
                shortcut: "ctrl-alt-d",
                icon: "file-diff",
                needs_repo: true,
            },
            Command {
                id: "merge-external",
                label: i18n::id::RESOLVE_WITH_EXTERNAL_TOOL,
                menu: "",
                shortcut: "",
                icon: "merge",
                needs_repo: true,
            },
            Command {
                id: "repo-user",
                label: i18n::id::REPOSITORY_IDENTITY,
                menu: "",
                shortcut: "",
                icon: "user",
                needs_repo: true,
            },
            Command {
                id: "global-user",
                label: i18n::id::GLOBAL_GIT_IDENTITY,
                menu: i18n::id::TOOLS,
                shortcut: "",
                icon: "user",
                needs_repo: true,
            },
            Command {
                id: "settings",
                label: i18n::id::OPTIONS,
                menu: i18n::id::TOOLS,
                shortcut: "ctrl-,",
                icon: "settings",
                needs_repo: false,
            },
            Command {
                id: "about",
                label: i18n::id::ABOUT_GITFLUX,
                menu: i18n::id::TOOLS,
                shortcut: "f1",
                icon: "info",
                needs_repo: false,
            },
        ],
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Git,
    Display,
    Tools,
    Repository,
    Ai,
    CommitRules,
    Updates,
}
pub const TABS: [(Page, &str); 7] = [
    (Page::Git, i18n::id::GIT_IDENTITY),
    (Page::Display, i18n::id::APPEARANCE_DIFF),
    (Page::Tools, i18n::id::EXTERNAL_TOOLS),
    (Page::Repository, i18n::id::REPO_SYNC),
    (Page::Ai, "AI"),
    (Page::CommitRules, i18n::id::AI_RULES_TITLE),
    (Page::Updates, i18n::id::UPDATES),
];

pub fn fetch_minutes(value: &str, trusted: bool) -> Result<u16, String> {
    let minutes = value
        .parse::<u16>()
        .map_err(|_| i18n::fmt!(fetch_interval_input, MAX_FETCH_MINUTES))?;
    if minutes > MAX_FETCH_MINUTES {
        return Err(i18n::fmt!(fetch_interval_max, MAX_FETCH_MINUTES));
    }
    if minutes > 0 && !trusted {
        return Err(i18n::ui()
            .auto_fetch_requires_a_trusted_repository
            .to_owned());
    }
    Ok(minutes)
}
#[test]
fn commit_rules_are_accessible_between_ai_and_updates() {
    let pages = TABS.map(|(page, _)| page);
    assert!(
        pages
            .windows(3)
            .any(|w| w == [Page::Ai, Page::CommitRules, Page::Updates])
    );
    assert_eq!(pages.iter().filter(|&&p| p == Page::CommitRules).count(), 1);
}

#[test]
fn no_automatic_access_without_trust() {
    assert_eq!(fetch_minutes("0", false), Ok(0));
    assert!(fetch_minutes("5", false).is_err());
    assert_eq!(
        fetch_minutes(&MAX_FETCH_MINUTES.to_string(), true),
        Ok(MAX_FETCH_MINUTES)
    );
    assert!(fetch_minutes(&(MAX_FETCH_MINUTES + 1).to_string(), true).is_err());
    assert_eq!(fetch_minutes("15", true), Ok(15));
}

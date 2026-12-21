use extension_api::{Command, Module};
mod filter;
pub use filter::matching_refs;
mod tree;
pub use tree::{BranchRow, BranchTrees};
mod history_edit;
pub use history_edit::*;
pub fn module() -> Module {
    Module {
        panels: &[],
        commands: &[
            Command {
                id: "undo-local",
                label: i18n::id::UNDO_LAST_UNPUSHED_COMMIT,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "undo-2",
                needs_repo: true,
            },
            Command {
                id: "organize",
                label: i18n::id::ORGANIZE_COMMITS_SQUASH_REORDER,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "git-commit-horizontal",
                needs_repo: true,
            },
            Command {
                id: "skip",
                label: i18n::id::SKIP_CURRENT_COMMIT,
                menu: i18n::id::ACTIONS,
                shortcut: "",
                icon: "play",
                needs_repo: true,
            },
            Command {
                id: "rename",
                label: i18n::id::RENAME_BRANCH_MENU,
                menu: i18n::id::EDIT,
                shortcut: "",
                icon: "pencil",
                needs_repo: true,
            },
            Command {
                id: "branch",
                label: i18n::id::BRANCH,
                menu: i18n::id::REPOSITORY,
                shortcut: "ctrl-b",
                icon: "git-branch",
                needs_repo: true,
            },
            Command {
                id: "switch",
                label: i18n::id::CHECK_OUT_BRANCH,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "git-branch-plus",
                needs_repo: true,
            },
            Command {
                id: "merge",
                label: i18n::id::MERGE,
                menu: i18n::id::REPOSITORY,
                shortcut: "ctrl-m",
                icon: "git-merge",
                needs_repo: true,
            },
            Command {
                id: "rebase",
                label: i18n::id::REBASE,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "git-pull-request",
                needs_repo: true,
            },
            Command {
                id: "tag",
                label: i18n::id::TAG_DIALOG,
                menu: i18n::id::REPOSITORY,
                shortcut: "ctrl-t",
                icon: "tag",
                needs_repo: true,
            },
            Command {
                id: "pick",
                label: i18n::id::CHERRY_PICK,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "git-commit-horizontal",
                needs_repo: true,
            },
            Command {
                id: "revert",
                label: i18n::id::REVERT_COMMIT,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "undo-2",
                needs_repo: true,
            },
            Command {
                id: "deletebranch",
                label: i18n::id::DELETE_MERGED_BRANCH_MENU,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "git-branch-minus",
                needs_repo: true,
            },
        ],
    }
}

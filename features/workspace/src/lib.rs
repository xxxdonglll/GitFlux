mod browser;
mod checks;
pub use checks::CheckedFiles;
mod selection;
pub use browser::{
    Check, Counts, Entry, FileLayout, FileRow, FileView, Filter, Listing, Order, PendingList, leaf,
};
use extension_api::{Command, Module};
pub use selection::Selection;
pub fn module() -> Module {
    Module {
        panels: &["workspace", "diff"],
        commands: &[
            Command {
                id: "discard",
                label: i18n::id::DISCARD,
                menu: i18n::id::ACTIONS,
                shortcut: "",
                icon: "trash",
                needs_repo: true,
            },
            Command {
                id: "commit",
                label: i18n::id::COMMIT,
                menu: i18n::id::ACTIONS,
                shortcut: "ctrl-1",
                icon: "square-check",
                needs_repo: true,
            },
            Command {
                id: "stageall",
                label: i18n::id::STAGE_ALL,
                menu: i18n::id::ACTIONS,
                shortcut: "ctrl-shift-a",
                icon: "list-plus",
                needs_repo: true,
            },
            Command {
                id: "unstageall",
                label: i18n::id::UNSTAGE_EVERYTHING,
                menu: i18n::id::ACTIONS,
                shortcut: "",
                icon: "list-minus",
                needs_repo: true,
            },
            Command {
                id: "stash",
                label: i18n::id::STASH,
                menu: i18n::id::ACTIONS,
                shortcut: "ctrl-shift-s",
                icon: "archive",
                needs_repo: true,
            },
            Command {
                id: "applystash",
                label: i18n::id::APPLY_LATEST_STASH,
                menu: i18n::id::ACTIONS,
                shortcut: "",
                icon: "archive-restore",
                needs_repo: true,
            },
            Command {
                id: "continue",
                label: i18n::id::CONTINUE_OPERATION,
                menu: i18n::id::ACTIONS,
                shortcut: "",
                icon: "play",
                needs_repo: true,
            },
            Command {
                id: "abort",
                label: i18n::id::ABORT_OPERATION,
                menu: i18n::id::ACTIONS,
                shortcut: "",
                icon: "octagon-x",
                needs_repo: true,
            },
        ],
    }
}

pub fn status_color(c: char) -> u32 {
    match c {
        'A' => 0x15834e,
        '?' => 0x6452c1,
        'M' => 0xe29412,
        'D' | 'U' => 0xcf4343,
        'R' => 0x916bba,
        _ => 0x1467c9,
    }
}
mod patch;
pub use patch::PatchInfo;

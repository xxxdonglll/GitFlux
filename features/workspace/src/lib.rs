mod browser;
mod selection;
pub use browser::{FileLayout, FileRow, FileView, Filter, Listing, Order, leaf};
use extension_api::{Command, Module};
pub use selection::Selection;
pub fn module() -> Module {
    Module {
        panels: &["workspace", "diff"],
        commands: &[
            Command {
                id: "discard",
                label: "丢弃",
                menu: "操作",
                shortcut: "",
                icon: "trash",
                needs_repo: true,
            },
            Command {
                id: "commit",
                label: "提交",
                menu: "操作",
                shortcut: "ctrl-1",
                icon: "square-check",
                needs_repo: true,
            },
            Command {
                id: "stageall",
                label: "暂存所有",
                menu: "操作",
                shortcut: "ctrl-shift-a",
                icon: "list-plus",
                needs_repo: true,
            },
            Command {
                id: "unstageall",
                label: "取消所有暂存",
                menu: "操作",
                shortcut: "",
                icon: "list-minus",
                needs_repo: true,
            },
            Command {
                id: "stash",
                label: "贮藏",
                menu: "操作",
                shortcut: "ctrl-shift-s",
                icon: "archive",
                needs_repo: true,
            },
            Command {
                id: "applystash",
                label: "应用最新贮藏",
                menu: "操作",
                shortcut: "",
                icon: "archive-restore",
                needs_repo: true,
            },
            Command {
                id: "continue",
                label: "继续当前操作",
                menu: "操作",
                shortcut: "",
                icon: "play",
                needs_repo: true,
            },
            Command {
                id: "abort",
                label: "中止当前操作",
                menu: "操作",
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
pub fn file_key(change: &git_model::Change) -> (&str, git_model::Side) {
    (&change.path, change.side)
}

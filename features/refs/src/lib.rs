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
                label: "撤销最后一次未推送提交…",
                menu: "仓库",
                shortcut: "",
                icon: "undo-2",
                needs_repo: true,
            },
            Command {
                id: "organize",
                label: "整理本地提交（压缩、重排）…",
                menu: "仓库",
                shortcut: "",
                icon: "git-commit-horizontal",
                needs_repo: true,
            },
            Command {
                id: "skip",
                label: "跳过当前提交…",
                menu: "操作",
                shortcut: "",
                icon: "play",
                needs_repo: true,
            },
            Command {
                id: "rename",
                label: "重命名分支…",
                menu: "编辑",
                shortcut: "",
                icon: "pencil",
                needs_repo: true,
            },
            Command {
                id: "branch",
                label: "分支",
                menu: "仓库",
                shortcut: "ctrl-b",
                icon: "git-branch",
                needs_repo: true,
            },
            Command {
                id: "switch",
                label: "检出分支",
                menu: "仓库",
                shortcut: "",
                icon: "git-branch-plus",
                needs_repo: true,
            },
            Command {
                id: "merge",
                label: "合并",
                menu: "仓库",
                shortcut: "ctrl-m",
                icon: "git-merge",
                needs_repo: true,
            },
            Command {
                id: "rebase",
                label: "变基",
                menu: "仓库",
                shortcut: "",
                icon: "git-pull-request",
                needs_repo: true,
            },
            Command {
                id: "tag",
                label: "标签",
                menu: "仓库",
                shortcut: "ctrl-t",
                icon: "tag",
                needs_repo: true,
            },
            Command {
                id: "pick",
                label: "遴选",
                menu: "仓库",
                shortcut: "",
                icon: "git-commit-horizontal",
                needs_repo: true,
            },
            Command {
                id: "revert",
                label: "回滚提交…",
                menu: "仓库",
                shortcut: "",
                icon: "undo-2",
                needs_repo: true,
            },
            Command {
                id: "deletebranch",
                label: "删除已合并分支",
                menu: "仓库",
                shortcut: "",
                icon: "git-branch-minus",
                needs_repo: true,
            },
        ],
    }
}

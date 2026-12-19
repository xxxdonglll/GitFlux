use extension_api::{Command, Module};
use std::path::{Path, PathBuf};

/// Add just enough parent directories to tell same-name worktrees apart.
pub fn tab_label(path: &Path, tabs: &[PathBuf]) -> String {
    let mut label = path
        .file_name()
        .map(PathBuf::from)
        .unwrap_or_else(|| path.to_owned());
    if let Some(parent) = path.parent() {
        for component in parent.components().rev() {
            if !tabs
                .iter()
                .any(|other| other != path && other.ends_with(&label))
            {
                break;
            }
            label = PathBuf::from(component.as_os_str()).join(label);
        }
    }
    label.to_string_lossy().into_owned()
}

#[test]
fn names_include_the_first_distinct_parent() {
    let paths = [
        PathBuf::from("a/src/core"),
        PathBuf::from("b/src/core"),
        PathBuf::from("b/docs"),
    ];
    assert_ne!(tab_label(&paths[0], &paths), tab_label(&paths[1], &paths));
    assert_eq!(tab_label(&paths[2], &paths), "docs");
}
pub fn module() -> Module {
    Module {
        panels: &["repositories"],
        commands: &[
            Command {
                id: "open",
                label: "添加仓库",
                menu: "文件",
                shortcut: "ctrl-o",
                icon: "folder-open",
                needs_repo: false,
            },
            Command {
                id: "create",
                label: "创建仓库",
                menu: "文件",
                shortcut: "ctrl-n",
                icon: "folder-plus",
                needs_repo: false,
            },
            Command {
                id: "clone",
                label: "克隆",
                menu: "文件",
                shortcut: "ctrl-shift-o",
                icon: "copy",
                needs_repo: false,
            },
            Command {
                id: "close",
                label: "关闭标签",
                menu: "文件",
                shortcut: "ctrl-w",
                icon: "x",
                needs_repo: true,
            },
            Command {
                id: "quit",
                label: "退出",
                menu: "文件",
                shortcut: "alt-f4",
                icon: "log-out",
                needs_repo: false,
            },
        ],
    }
}

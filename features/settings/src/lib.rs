use extension_api::{Command, Module};
pub fn module() -> Module {
    Module {
        panels: &["settings"],
        commands: &[
            Command {
                id: "terminal",
                label: "命令行模式",
                menu: "工具",
                shortcut: "ctrl-`",
                icon: "terminal",
                needs_repo: true,
            },
            Command {
                id: "explorer",
                label: "资源管理器",
                menu: "工具",
                shortcut: "ctrl-e",
                icon: "folder-open",
                needs_repo: true,
            },
            Command {
                id: "edit-current",
                label: "用编辑器打开工作文件",
                menu: "工具",
                shortcut: "ctrl-alt-e",
                icon: "pencil",
                needs_repo: true,
            },
            Command {
                id: "diff-external",
                label: "外部差异对比",
                menu: "工具",
                shortcut: "ctrl-alt-d",
                icon: "file-diff",
                needs_repo: true,
            },
            Command {
                id: "merge-external",
                label: "外部工具解决冲突",
                menu: "工具",
                shortcut: "",
                icon: "merge",
                needs_repo: true,
            },
            Command {
                id: "repo-user",
                label: "当前仓库提交身份",
                menu: "工具",
                shortcut: "",
                icon: "user",
                needs_repo: true,
            },
            Command {
                id: "global-user",
                label: "全局 Git 提交身份",
                menu: "工具",
                shortcut: "",
                icon: "user",
                needs_repo: true,
            },
            Command {
                id: "settings",
                label: "选项",
                menu: "工具",
                shortcut: "ctrl-,",
                icon: "settings",
                needs_repo: false,
            },
            Command {
                id: "about",
                label: "关于GitFlux",
                menu: "帮助",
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
    Updates,
}
pub const TABS: [(Page, &str); 6] = [
    (Page::Git, "Git 与身份"),
    (Page::Display, "外观与差异"),
    (Page::Tools, "外部工具"),
    (Page::Repository, "仓库与同步"),
    (Page::Ai, "AI"),
    (Page::Updates, "软件更新"),
];

pub fn fetch_minutes(value: &str, trusted: bool) -> Result<u16, &'static str> {
    let minutes = value
        .parse::<u16>()
        .map_err(|_| "请输入 0 到 1440 的整数")?;
    if minutes > 1440 {
        return Err("自动获取的最长间隔为 1440 分钟");
    }
    if minutes > 0 && !trusted {
        return Err("仅对已信任的仓库启用自动获取");
    }
    Ok(minutes)
}
#[test]
fn no_automatic_access_without_trust() {
    assert_eq!(fetch_minutes("0", false), Ok(0));
    assert!(fetch_minutes("5", false).is_err());
    assert!(fetch_minutes("1441", true).is_err());
    assert_eq!(fetch_minutes("15", true), Ok(15));
}

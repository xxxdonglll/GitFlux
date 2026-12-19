use extension_api::{Command, Module};
use git_model::SyncRequest;
pub fn module() -> Module {
    Module {
        panels: &[],
        commands: &[
            Command {
                id: "pull",
                label: "拉取",
                menu: "仓库",
                shortcut: "ctrl-shift-l",
                icon: "arrow-down",
                needs_repo: true,
            },
            Command {
                id: "push",
                label: "推送",
                menu: "仓库",
                shortcut: "ctrl-shift-p",
                icon: "arrow-up",
                needs_repo: true,
            },
            Command {
                id: "fetch",
                label: "获取",
                menu: "仓库",
                shortcut: "ctrl-shift-f",
                icon: "cloud-download",
                needs_repo: true,
            },
            Command {
                id: "remote",
                label: "添加远端",
                menu: "仓库",
                shortcut: "",
                icon: "cloud",
                needs_repo: true,
            },
            Command {
                id: "fetch-tags",
                label: "获取分支与标签",
                menu: "仓库",
                shortcut: "",
                icon: "cloud-download",
                needs_repo: true,
            },
            Command {
                id: "push-tag",
                label: "推送指定标签",
                menu: "仓库",
                shortcut: "",
                icon: "tag",
                needs_repo: true,
            },
            Command {
                id: "push-lease",
                label: "受保护推送…",
                menu: "仓库",
                shortcut: "",
                icon: "arrow-up",
                needs_repo: true,
            },
            Command {
                id: "verify-push",
                label: "核实上次推送",
                menu: "仓库",
                shortcut: "",
                icon: "check",
                needs_repo: true,
            },
            Command {
                id: "remote-edit",
                label: "修改远端地址",
                menu: "仓库",
                shortcut: "",
                icon: "cloud",
                needs_repo: true,
            },
            Command {
                id: "remote-remove",
                label: "移除远端",
                menu: "仓库",
                shortcut: "",
                icon: "trash-2",
                needs_repo: true,
            },
        ],
    }
}

/// Avoid silently preferring origin in a repository with several remotes.
pub fn preferred(names: &[String], upstream: &str) -> String {
    if names.len() == 1 {
        return names[0].clone();
    }
    let mut matching = names.iter().filter(|name| {
        upstream
            .strip_prefix(name.as_str())
            .is_some_and(|s| s.starts_with('/'))
    });
    match (matching.next(), matching.next()) {
        (Some(one), None) => one.clone(),
        _ => String::new(),
    }
}

pub fn action_name(op: &SyncRequest) -> &'static str {
    match op {
        SyncRequest::Fetch { tags: false, .. } => "获取分支",
        SyncRequest::Fetch { tags: true, .. } => "获取分支与标签",
        SyncRequest::Pull { .. } => "拉取",
        SyncRequest::Push { lease: false, .. } => "推送",
        SyncRequest::Push { lease: true, .. } => "受保护推送",
        SyncRequest::Publish { .. } => "首次推送并跟踪",
        SyncRequest::PushTag { .. } => "推送指定标签",
        SyncRequest::SetUrl { .. } => "修改远端地址",
        SyncRequest::Remove { .. } => "移除远端",
    }
}
pub fn describe(op: &SyncRequest) -> String {
    match op {
        SyncRequest::Fetch { tags, .. } => if *tags {
            "同时获取全部标签。已有同名标签不强制覆盖。"
        } else {
            "只获取选定远端的分支，保留现有标签。"
        }
        .into(),
        SyncRequest::Pull { branch, upstream } => {
            format!("{upstream} → {branch}\n可以快进时直接更新。若已分叉，可选择合并或变基。")
        }
        SyncRequest::Push {
            branch,
            upstream,
            lease,
        } => format!(
            "{branch} → {upstream}\n{}",
            if *lease {
                "可能改写远端历史。只有远端仍指向下列预期提交才允许覆盖。"
            } else {
                "远端领先或已分叉时将拒绝推送。"
            }
        ),
        SyncRequest::Publish {
            branch,
            remote,
            destination,
        } => format!("{branch} → {remote}/{destination}\n成功后设置上游分支。"),
        SyncRequest::PushTag { tag, .. } => format!("仅推送标签 {tag}，不覆盖同名标签。"),
        SyncRequest::SetUrl { url, .. } => format!("新地址  {url}\n之后获取和推送将使用新地址。"),
        SyncRequest::Remove { .. } => {
            "将移除本地远端配置和对应跟踪引用。服务器上的仓库保持不变。".into()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiple_remotes_require_unambiguous_tracking() {
        let names = [
            "origin".to_owned(),
            "team".to_owned(),
            "team/archive".to_owned(),
        ];
        assert_eq!(preferred(&names, "team/main"), "team");
        assert_eq!(preferred(&names, "team/archive/main"), "");
        assert_eq!(preferred(&names, ""), "");
        assert_eq!(preferred(&names[..1], ""), "origin");
    }
}

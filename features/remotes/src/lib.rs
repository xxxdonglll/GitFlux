use extension_api::{Command, Module};
use git_model::SyncRequest;
pub fn module() -> Module {
    Module {
        panels: &[],
        commands: &[
            Command {
                id: "pull",
                label: i18n::id::PULL,
                menu: "",
                shortcut: "ctrl-shift-l",
                icon: "arrow-down",
                needs_repo: true,
            },
            Command {
                id: "push",
                label: i18n::id::PUSH,
                menu: "",
                shortcut: "ctrl-shift-p",
                icon: "arrow-up",
                needs_repo: true,
            },
            Command {
                id: "fetch",
                label: i18n::id::FETCH,
                menu: "",
                shortcut: "ctrl-shift-f",
                icon: "cloud-download",
                needs_repo: true,
            },
            Command {
                id: "remote",
                label: i18n::id::ADD_REMOTE,
                menu: "",
                shortcut: "",
                icon: "cloud",
                needs_repo: true,
            },
            Command {
                id: "fetch-tags",
                label: i18n::id::FETCH_BRANCHES_AND_TAGS,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "cloud-download",
                needs_repo: true,
            },
            Command {
                id: "push-tag",
                label: i18n::id::PUSH_TAG,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "tag",
                needs_repo: true,
            },
            Command {
                id: "push-lease",
                label: i18n::id::PUSH_WITH_LEASE,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "arrow-up",
                needs_repo: true,
            },
            Command {
                id: "verify-push",
                label: i18n::id::VERIFY_LAST_PUSH,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "check",
                needs_repo: true,
            },
            Command {
                id: "git-credentials",
                label: i18n::id::SAVE_GIT_CREDENTIALS,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "user",
                needs_repo: true,
            },
            Command {
                id: "remote-edit",
                label: i18n::id::CHANGE_REMOTE_URL,
                menu: i18n::id::REPOSITORY,
                shortcut: "",
                icon: "cloud",
                needs_repo: true,
            },
            Command {
                id: "remote-remove",
                label: i18n::id::REMOVE_REMOTE,
                menu: i18n::id::REPOSITORY,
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
        SyncRequest::Fetch { tags: false, .. } => i18n::ui().fetch_branches,
        SyncRequest::Fetch { tags: true, .. } => i18n::ui().fetch_branches_and_tags,
        SyncRequest::Pull { .. } => i18n::ui().pull,
        SyncRequest::Push { lease: false, .. } => i18n::ui().push,
        SyncRequest::Push { lease: true, .. } => i18n::ui().push_lease_title,
        SyncRequest::Publish { .. } => i18n::ui().push_and_set_upstream,
        SyncRequest::PushTag { .. } => i18n::ui().push_tag,
        SyncRequest::SetUrl { .. } => i18n::ui().change_remote_url,
        SyncRequest::Remove { .. } => i18n::ui().remove_remote,
    }
}
pub fn describe(op: &SyncRequest) -> String {
    match op {
        SyncRequest::Fetch { tags, .. } => if *tags {
            i18n::ui().fetch_tag_policy
        } else {
            i18n::ui().fetch_only_branches_from_this_remote_keep
        }
        .into(),
        SyncRequest::Pull { branch, upstream } => {
            i18n::fmt!(pull_strategy, upstream, branch)
        }
        SyncRequest::Push {
            branch,
            upstream,
            lease,
        } => format!(
            "{branch} → {upstream}\n{}",
            if *lease {
                i18n::ui().lease_warning
            } else {
                i18n::ui().push_diverged_warning
            }
        ),
        SyncRequest::Publish {
            branch,
            remote,
            destination,
        } => i18n::fmt!(set_upstream_on_success, branch, remote, destination),
        SyncRequest::PushTag { tag, .. } => i18n::fmt!(push_tag_scope, tag),
        SyncRequest::SetUrl { url, .. } => i18n::fmt!(new_remote_url, url),
        SyncRequest::Remove { .. } => i18n::ui().remove_remote_warning.into(),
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

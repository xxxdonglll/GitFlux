//! Only the title bar uses these visibility rules. Registered shortcuts, toolbar
//! buttons and context menus keep their own availability and execution paths.
use super::*;
use extension_api::Command;
use i18n::id;

#[cfg(test)]
mod tests;

const GROUPS: [(&str, &str); 4] = [
    (id::FILE, "F"),
    (id::REPOSITORY, "R"),
    (id::ACTIONS, "A"),
    (id::TOOLS, "T"),
];

struct Scope<'a> {
    page: Page,
    repository: bool,
    status: &'a Status,
    refs: &'a Refs,
    file: Option<&'a Change>,
    stash: bool,
    can_discard: bool,
    can_blame: bool,
    unstage_matches: bool,
    last_push: bool,
}

impl<'s> Scope<'s> {
    fn shows(&self, command: &Command) -> bool {
        if command.needs_repo && !self.repository {
            return false;
        }
        let files = self.page == Page::Files;
        let status = self.status;
        let remote = !self.refs.remote_names.is_empty();
        let idle = status.operation.is_none() && status.conflicts == 0;
        match command.id {
            "create" | "clone" => self.repository, // Otherwise on the welcome toolbar.
            "settings" => self.page == Page::Home,
            "switch" => idle && !self.refs.branches.is_empty(),
            "rebase" => {
                idle && status.head.is_some() && self.refs.branch_info.contains_key(&status.branch)
            }
            "fetch-tags" | "git-credentials" | "remote-edit" | "remote-remove" => remote,
            "push-tag" => remote && !self.refs.tags.is_empty(),
            "push-lease" => idle && controls::status_allows(status, command.id),
            "verify-push" => self.last_push,
            "copy" => self.page == Page::Stash && self.stash,
            "copy-path" => files && self.file.is_some(),
            "blame" => {
                files
                    && self.can_blame
                    && self
                        .file
                        .is_some_and(|f| f.side == Side::Index && matches!(f.code, 'M' | 'D'))
            }
            "discard" => {
                files
                    && self.can_discard
                    && self
                        .file
                        .is_some_and(|f| f.side == Side::Worktree && f.code == 'M')
            }
            // List select-all and the tree header already cover the current filter.
            // Never offer a whole-repository stage while conflicts are unresolved.
            "stageall" => !files && status.conflicts == 0 && !status.unstaged.is_empty(),
            "unstageall" => {
                if files {
                    self.unstage_matches
                } else {
                    !status.staged.is_empty()
                }
            }
            "continue" | "skip" | "abort" => !files && controls::status_allows(status, command.id),
            // Conflicts have their own editing controls and context menu.
            "edit-current" => self.file.is_some_and(|f| !matches!(f.code, 'D' | 'U')),
            "diff-external" => self.file.is_some_and(|f| f.code != 'U'),
            _ => true,
        }
    }

    fn items<'a>(
        &'a self,
        registry: &'a Registry,
        group: &'static str,
    ) -> impl Iterator<Item = Command> + 'a {
        registry
            .commands()
            .iter()
            .filter(move |c| c.menu == group && self.shows(c))
            .copied()
            .map(move |mut c| {
                c.label = match c.id {
                    "copy" => id::COPY_STASH_ID,
                    "switch" => id::SWITCH_BY_NAME,
                    "stageall" => id::STAGE_REPOSITORY,
                    "unstageall" if self.page == Page::Files => id::UNSTAGE_MATCHES,
                    "unstageall" => id::UNSTAGE_REPOSITORY,
                    _ => c.label,
                };
                c
            })
    }

    fn groups(
        self,
        registry: &'s Registry,
    ) -> impl Iterator<Item = (&'static str, &'static str)> + 's {
        GROUPS
            .into_iter()
            .filter(move |(group, _)| self.items(registry, group).next().is_some())
    }
}

// Freeze the rows and their targets together. A refresh must never turn a
// highlighted row (or a mouse-down awaiting mouse-up) into another operation.
pub(super) struct OpenMenu {
    pub id: &'static str,
    pub items: Vec<Command>,
    page: Page,
    repo: u64,
    diff: u64,
    files: u64,
    status: Arc<Status>,
}

impl Desktop {
    fn menu_scope(&self) -> Scope<'_> {
        let files = self.page == Page::Files;
        let multi = self.files_selected.count() > 1;
        let matched = self.browser.list.matched;
        Scope {
            page: self.page,
            repository: self.repo.is_some(),
            status: &self.status,
            refs: &self.refs,
            file: self
                .selected
                .as_ref()
                .filter(|_| self.page != Page::Home && !(files && (multi || self.browser.pending))),
            stash: self.stash.is_some(),
            can_discard: self.blame.is_none()
                && !self.refreshing_diff
                && !self.patch_info.starts.is_empty(),
            can_blame: self.blame.is_none() && self.status.head.is_some(),
            // With multiple highlighted rows the tree button switches to "unstage selected".
            unstage_matches: multi
                && !self.browser.pending
                && !self.list_mode()
                && matched.staged > 0
                && matched.check() != workspace::Check::All,
            last_push: self.sync.last_push.is_some(),
        }
    }

    pub(super) fn top_menus(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        self.menu_scope().groups(&self.commands)
    }

    pub(super) fn menu_key(&self, key: &str) -> Option<&'static str> {
        self.top_menus()
            .find(|(_, k)| k.eq_ignore_ascii_case(key))
            .map(|(group, _)| group)
    }

    pub(super) fn menu_id(&self) -> Option<&'static str> {
        self.menu.as_ref().map(|menu| menu.id)
    }

    pub(super) fn toggle_menu(&mut self, id: &'static str) {
        self.context = None;
        self.keys_state.clear_menu();
        self.menu = if self.menu_id() == Some(id) {
            None
        } else {
            let items: Vec<_> = self.menu_scope().items(&self.commands, id).collect();
            (!items.is_empty()).then(|| {
                Arc::new(OpenMenu {
                    id,
                    items,
                    page: self.page,
                    repo: self.epoch.repo,
                    diff: self.epoch.diff,
                    files: self.browser.generation,
                    status: self.status.clone(),
                })
            })
        };
    }

    pub(super) fn dismiss_stale_menu(&mut self) -> bool {
        let Some(m) = &self.menu else { return false };
        if self.form.is_none()
            && self.organizer.is_none()
            && m.page == self.page
            && m.repo == self.epoch.repo
            && m.diff == self.epoch.diff
            && m.files == self.browser.generation
            && Arc::ptr_eq(&m.status, &self.status)
            && self
                .menu_scope()
                .items(&self.commands, m.id)
                .eq(m.items.iter().copied())
        {
            return false;
        }
        self.menu = None;
        self.keys_state.clear_menu();
        true
    }

    pub(super) fn activate_menu(
        &mut self,
        menu: &Arc<OpenMenu>,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dismiss_stale_menu() {
            cx.notify();
        } else if self
            .menu
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, menu))
            && let Some(cmd) = menu.items.get(index)
            && self.command_enabled(cmd.id)
        {
            self.trigger(cmd.id, w, cx);
        }
    }
}

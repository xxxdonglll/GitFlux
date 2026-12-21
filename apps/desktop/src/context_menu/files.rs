use super::*;
use git_model::WorktreeAction::{self, DeleteUntracked, Discard};
use repo_session::WorktreePlan;
use std::time::SystemTime;
use workspace::{CheckedFiles, PendingList, Selection};
#[cfg(test)]
mod tests;

// Staged files and conflicts can have a path action without a batch menu.
// Resolve it once for stable menu indices, then revalidate before opening.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum FilePathAction {
    Hidden,
    Copy,
    Reveal { path: PathBuf, generation: u64 },
}

impl FilePathAction {
    fn new(
        target: &Target,
        page: Page,
        root: Option<&Path>,
        selected: usize,
        generation: Option<u64>,
    ) -> Self {
        let Target::File(file) = target else {
            return Self::Hidden;
        };
        if page != Page::Files {
            return Self::Copy;
        }
        if selected > 1 || file.code == 'D' {
            return Self::Hidden;
        }
        let (Some(root), Some(generation)) = (root, generation) else {
            return Self::Hidden;
        };
        let Ok(path) = native::work_file(root, &file.path) else {
            return Self::Hidden;
        };
        // Git returns forward slashes even on Windows. Explorer expects a native path.
        match std::path::absolute(path) {
            Ok(path) => Self::Reveal { path, generation },
            Err(_) => Self::Hidden,
        }
    }

    pub(super) fn entry(&self) -> Option<(&'static str, SharedString)> {
        match self {
            Self::Hidden => None,
            Self::Copy => Some(("path", i18n::ui().copy_file_path.into())),
            Self::Reveal { .. } => Some(("reveal-file", i18n::ui().open_file_location.into())),
        }
    }
}

impl Desktop {
    pub(super) fn file_path_action(&self, target: &Target) -> FilePathAction {
        FilePathAction::new(
            target,
            self.page,
            self.repo.as_ref().map(Repository::path),
            self.files_selected.count(),
            (!self.browser.pending).then_some(self.browser.generation),
        )
    }
}

/// Freeze both the menu labels and the paths at popup time. A refresh must
/// never turn the same menu row into a different destructive operation.
pub(super) struct FileMenu {
    pub(super) generation: u64,
    opened: SystemTime,
    files: Vec<Change>,
    folder: Option<String>,
    batch: bool,
    hidden: usize,
    uncheck: Option<bool>,
    discard: usize,
    delete: usize,
}

impl FileMenu {
    pub(super) fn new(
        target: &Target,
        status: &Status,
        list: &PendingList,
        selection: &Selection,
        checked: &CheckedFiles,
        generation: u64,
    ) -> Option<Self> {
        let opened = SystemTime::now();
        let (files, batch, folder, hidden) = match target {
            Target::Folder(dir) => {
                let prefix = format!("{dir}/");
                let matches = |f: &Change| f.path.starts_with(&prefix) && Discard.accepts(f);
                let files: Vec<_> = status
                    .unstaged
                    .iter()
                    .filter(|f| matches(f))
                    .cloned()
                    .collect();
                let visible = list
                    .visible()
                    .filter_map(|e| e.change(status, Side::Worktree))
                    .filter(|f| matches(f))
                    .count();
                let hidden = files.len().saturating_sub(visible);
                (files, true, Some(dir.clone()), hidden)
            }
            Target::File(clicked)
                if clicked.side == Side::Worktree
                    || (!list.split && clicked.side == Side::Index) =>
            {
                let batch = selection.count() > 1 && selection.includes(clicked);
                let files = if batch {
                    list.visible()
                        .filter_map(|e| e.change(status, Side::Worktree))
                        .filter(|f| f.code != 'U' && selection.includes(f))
                        .cloned()
                        .collect()
                } else if clicked.side == Side::Worktree {
                    if clicked.code == 'U' {
                        return None;
                    }
                    vec![clicked.clone()]
                } else {
                    // A tree row can be previewing its staged side.
                    vec![
                        status
                            .unstaged
                            .iter()
                            .find(|f| f.path == clicked.path && f.code != 'U')?
                            .clone(),
                    ]
                };
                (files, batch, None, 0)
            }
            _ => return None,
        };
        let uncheck = (list.split && !files.is_empty()).then(|| checked.all_checked(&files));
        let discard = files.iter().filter(|f| Discard.accepts(f)).count();
        let delete = files.iter().filter(|f| DeleteUntracked.accepts(f)).count();
        Some(Self {
            generation,
            opened,
            files,
            folder,
            batch,
            hidden,
            uncheck,
            discard,
            delete,
        })
    }

    pub(super) fn add_entries(&self, entries: &mut Vec<(&'static str, SharedString)>) {
        let label = |name: &'static str, count| -> SharedString {
            if self.batch {
                format!("{name}（{count}）").into()
            } else {
                name.into()
            }
        };
        let mut at = if self.folder.is_some() { 2 } else { 1 };
        if let Some(uncheck) = self.uncheck {
            let name = if uncheck {
                i18n::ui().uncheck
            } else {
                i18n::ui().check_file
            };
            let entry = ("check-files", label(name, self.files.len()));
            if entries.first().is_some_and(|e| e.0 == "stage") {
                entries[0] = entry;
            } else {
                entries.insert(0, entry);
            }
        }
        if self.discard > 0 {
            let name = if self.folder.is_some() {
                i18n::ui().discard_folder_changes
            } else {
                i18n::ui().discard_edits
            };
            entries.insert(at, ("discard-files", label(name, self.discard)));
            at += 1;
        }
        if self.delete > 0 {
            entries.insert(
                at,
                ("delete-files", label(i18n::ui().delete_file, self.delete)),
            );
        }
    }

    fn confirm(&self, action: WorktreeAction) -> bool {
        self.batch || action == DeleteUntracked
    }

    pub(super) fn activate(
        mut self,
        cmd: &str,
        s: &mut Desktop,
        cx: &mut Context<Desktop>,
    ) -> bool {
        let action = match cmd {
            "check-files" => {
                s.toggle_list_batch(&self.files, cx);
                return true;
            }
            "discard-files" => Discard,
            "delete-files" => DeleteUntracked,
            _ => return false,
        };
        let Some(repo) = s.repo.clone() else {
            return true;
        };
        let confirm = self.confirm(action);
        self.files.retain(|f| action.accepts(f));
        let expected = s.status.clone();
        s.busy = true;
        s.info(i18n::ui().checking_files);
        engine::worker(
            cx,
            move || repo.prepare_worktree(action, self.files, expected, self.opened),
            move |s, result, cx| {
                s.busy = false;
                match result {
                    Ok(plan) if confirm => {
                        s.info("");
                        s.confirm_worktree(plan, self.folder, self.hidden);
                    }
                    Ok(plan) => s.execute_worktree(plan, cx),
                    Err(e) => {
                        s.fail(format!("{e:#}"));
                        s.refresh(false, cx);
                    }
                }
            },
        );
        true
    }
}

impl Desktop {
    fn confirm_worktree(&mut self, plan: WorktreePlan, folder: Option<String>, hidden: usize) {
        use std::fmt::Write;
        let count = plan.files().len();
        let (title, mut prompt) = match plan.action() {
            DeleteUntracked => (
                i18n::ui().delete_file,
                i18n::fmt!(delete_untracked_warning, count),
            ),
            Discard => (
                i18n::ui().discard_edits,
                i18n::fmt!(discard_files_warning, count),
            ),
        };
        if let Some(dir) = folder {
            let _ = write!(prompt, "{}", i18n::fmt!(folder_including_subfolders, dir));
        }
        if hidden > 0 {
            let _ = write!(prompt, "{}", i18n::fmt!(hidden_files_notice, hidden));
        }
        prompt.push('\n');
        for file in plan.files() {
            let _ = write!(prompt, "\n{}", file.path);
        }
        self.confirm_action(title, prompt, FormAction::Worktree(plan));
    }

    pub(crate) fn execute_worktree(&mut self, plan: WorktreePlan, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.info(i18n::ui().processing_files);
        engine::worker(
            cx,
            move || repo.execute_worktree(&plan),
            |s, result, cx| {
                s.busy = false;
                match result {
                    Ok(message) => s.info(message),
                    Err(err) => s.fail(format!("{err:#}")),
                }
                s.refresh(false, cx);
            },
        );
    }
}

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
            Self::Copy => Some(("path", "复制文件路径".into())),
            Self::Reveal { .. } => Some(("reveal-file", "打开文件位置".into())),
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
                "取消勾选"
            } else {
                "勾选文件"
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
                "丢弃目录改动"
            } else {
                "丢弃改动"
            };
            entries.insert(at, ("discard-files", label(name, self.discard)));
            at += 1;
        }
        if self.delete > 0 {
            entries.insert(at, ("delete-files", label("删除文件", self.delete)));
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
        s.info("正在核对文件…");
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
                "删除文件",
                format!("将从磁盘删除 {count} 个未跟踪文件。Git 无法恢复这些文件。"),
            ),
            Discard => (
                "丢弃改动",
                format!("将丢弃 {count} 个文件的未暂存改动，保留已暂存内容。此操作无法撤销。"),
            ),
        };
        if let Some(dir) = folder {
            let _ = write!(prompt, "\n目录 {dir}/（含子目录）");
        }
        if hidden > 0 {
            let _ = write!(prompt, "\n其中 {hidden} 个文件因折叠或筛选未显示。");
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
        self.info("正在处理文件…");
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

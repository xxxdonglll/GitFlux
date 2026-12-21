use super::{Cancel, Repository};
use anyhow::{Context, Result, ensure};
use git_model::{Action, LocalHistory, UndoPlan};

impl Repository {
    fn clean_branch(&self, c: &Cancel) -> Result<git_model::Status> {
        let s = git_read::tracked_status(&self.git, c)?;
        ensure!(
            s.operation.is_none()
                && s.conflicts == 0
                && s.staged.is_empty()
                && s.unstaged.is_empty(),
            i18n::ui().finish_the_operation_and_commit_or_stash
        );
        ensure!(
            s.head.is_some() && s.branch != "HEAD (detached)",
            i18n::ui().pull_requires_local_branch
        );
        Ok(s)
    }
    pub fn plan_rebase(&self, target: &str, c: &Cancel) -> Result<git_model::RebasePlan> {
        let status = self.clean_branch(c)?;
        self.git
            .plan_rebase(status.branch, status.head.unwrap(), target, c)
    }
    pub fn unpublished(&self, head: &str, c: &Cancel) -> Result<bool> {
        self.git.unpublished(head, c)
    }
    pub fn plan_undo(&self, c: &Cancel) -> Result<UndoPlan> {
        self.git.plan_undo(c)
    }
    pub fn local_history(&self, c: &Cancel) -> Result<LocalHistory> {
        let s = git_read::tracked_status(&self.git, c)?;
        ensure!(
            s.operation.is_none() && s.conflicts == 0,
            i18n::ui().finish_or_abort_the_operation_and_resolve
        );
        let head = s
            .head
            .as_deref()
            .context(i18n::ui().branch_has_no_commits)?;
        ensure!(
            !s.upstream.is_empty() && s.ahead > 0 && s.behind == 0,
            i18n::ui().unverified_unpushed_range
        );
        self.git.local_history(&s.branch, head, c)
    }
    pub(super) fn verify_operation(&self, op: &Action) -> Result<()> {
        let c = Cancel::default();
        match op {
            Action::StageAll | Action::Stage(_) | Action::UnstageAll | Action::Unstage(_) => {
                // Bulk add/reset can silently mark conflicted paths resolved.
                let data =
                    self.git
                        .query(&["ls-files", "--unmerged", "-z"], &c, 64 * 1024 * 1024)?;
                if !data.is_empty() {
                    let blocked = match op {
                        Action::Stage(files) | Action::Unstage(files) => {
                            let paths: std::collections::HashSet<_> = files
                                .iter()
                                .flat_map(|f| std::iter::once(&f.path).chain(f.old_path.iter()))
                                .map(String::as_str)
                                .collect();
                            std::str::from_utf8(&data)?.split_terminator('\0').any(|r| {
                                r.split_once('\t')
                                    .is_none_or(|(_, path)| paths.contains(path))
                            })
                        }
                        _ => true,
                    };
                    ensure!(!blocked, i18n::ui().review_conflicts_first);
                }
            }
            Action::Rebase(plan) => {
                let s = self.clean_branch(&c)?;
                ensure!(
                    s.branch == plan.branch && s.head.as_ref() == Some(&plan.head),
                    i18n::ui().branch_or_commit_changed_preview_again
                );
            }
            Action::Rewrite { plan, .. } => {
                ensure!(
                    self.local_history(&c)? == **plan,
                    i18n::ui().rewrite_scope_changed
                );
            }
            Action::Resolve {
                conflict,
                operation,
                head,
                ..
            } => {
                let s = git_read::tracked_status(&self.git, &c)?;
                ensure!(
                    s.operation == *operation && s.head == *head && s.unmerged.contains(conflict),
                    i18n::ui().conflict_changed
                );
            }
            Action::Continue(expected) | Action::Abort(expected) | Action::Skip(expected) => {
                let s = git_read::tracked_status(&self.git, &c)?;
                ensure!(
                    s.operation.as_ref() == Some(expected),
                    i18n::ui().operation_changed_refresh
                );
                if matches!(op, Action::Continue(_)) {
                    ensure!(s.conflicts == 0, i18n::ui().unresolved_conflicts_remain);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

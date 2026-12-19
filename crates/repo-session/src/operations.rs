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
            "请先完成当前操作，提交或贮藏已跟踪的改动"
        );
        ensure!(
            s.head.is_some() && s.branch != "HEAD (detached)",
            "请先检出有提交的本地分支"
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
            "请先完成或中止当前操作并处理全部冲突"
        );
        let head = s.head.as_deref().context("当前分支没有提交")?;
        ensure!(
            !s.upstream.is_empty() && s.ahead > 0 && s.behind == 0,
            "没有可核实的未推送提交。请确认已设置上游、抓取远端，且分支仅领先上游"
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
                    ensure!(!blocked, "请先逐个检查冲突文件，并使用「标记解决」");
                }
            }
            Action::Rebase(plan) => {
                let s = self.clean_branch(&c)?;
                ensure!(
                    s.branch == plan.branch && s.head.as_ref() == Some(&plan.head),
                    "当前分支或提交已经改变，请重新预览"
                );
            }
            Action::Rewrite { plan, .. } => {
                ensure!(
                    self.local_history(&c)? == **plan,
                    "分支或可改写范围已经变化，请重新预览"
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
                    "冲突内容或当前操作已改变，请刷新后重新选择"
                );
            }
            Action::Continue(expected) | Action::Abort(expected) | Action::Skip(expected) => {
                let s = git_read::tracked_status(&self.git, &c)?;
                ensure!(
                    s.operation.as_ref() == Some(expected),
                    "当前操作已改变，请刷新"
                );
                if matches!(op, Action::Continue(_)) {
                    ensure!(s.conflicts == 0, "仍有未解决的冲突");
                }
            }
            _ => {}
        }
        Ok(())
    }
}

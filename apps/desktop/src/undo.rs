//! Single-step undo is independent of the multi-commit organizer.
use super::*;
use git_model::UndoPlan;

#[derive(Default)]
pub(super) struct UndoState {
    check: Cancel,
    unpublished: bool,
    pending: Option<Arc<UndoPlan>>,
    pub(super) inserted: Option<String>,
}

impl UndoState {
    pub(super) fn cancel(&mut self) {
        self.check.cancel();
        *self = Self::default();
    }
}

fn prompt(plan: &UndoPlan) -> String {
    let title: String = plan
        .message
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(70)
        .collect();
    let target = match plan.parents.as_slice() {
        [] => "这是首次提交。撤销后当前分支没有提交，保留分支名称。".to_string(),
        [parent] => format!("当前分支将退回 {}。", &parent[..8]),
        [parent, ..] => format!(
            "这是合并提交。将退回合并前的 {} 并移除合并关系。合入的改动与冲突解决结果保留，普通提交无法恢复合并关系。",
            &parent[..8]
        ),
    };
    format!(
        "分支 {}  ·  {}  {title}\n\n{target}\n文件和暂存区内容保留，撤回的改动可在「已暂存文件」查看。原提交将保存在「历史备份」。\n\n仅核对本地远程跟踪记录。若有远程仓库，请确认已抓取最新记录。",
        plan.branch,
        &plan.head[..8]
    )
}

fn can_fill(current: &str, previous: Option<&str>, composing: bool) -> bool {
    !composing && (current.is_empty() || previous == Some(current))
}

impl Desktop {
    // Never walk remote history while rendering a button. Reuse the check across
    // ordinary file changes, invalidate on HEAD or reference refresh.
    pub(super) fn check_undo(&mut self, cx: &mut Context<Self>) {
        let token = engine::next(&mut self.undo.check);
        self.undo.unpublished = false;
        let (Some(repo), Some(head)) = (self.repo.clone(), self.status.head.clone()) else {
            return;
        };
        if self.status.branch == "HEAD (detached)" {
            return;
        }
        let cancel = token.clone();
        engine::worker(
            cx,
            move || repo.unpublished(&head, &token),
            move |s, result, _| {
                if !cancel.cancelled() {
                    match result {
                        Ok(allowed) => s.undo.unpublished = allowed,
                        Err(err) if err.is::<repo_session::MissingGit>() => {}
                        Err(err) => s.fail(format!("无法核对撤销范围：{err:#}")),
                    }
                }
            },
        );
    }

    pub(super) fn can_undo(&self) -> bool {
        self.status_current
            && self.ai.pull.is_none()
            && self.undo.unpublished
            && self.status.head.is_some()
            && self.status.branch != "HEAD (detached)"
            && self.status.operation.is_none()
            && self.status.conflicts == 0
            && !(self.page == Page::Files && self.browser.pending)
    }

    pub(super) fn preview_undo(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy || self.form.is_some() || self.organizer.is_some() || !self.can_undo() {
            return;
        }
        let previous = self.status.clone();
        self.busy = true;
        self.info("正在核对最新提交…");
        engine::worker(
            cx,
            move || repo.plan_undo(&Cancel::default()),
            move |s, result, cx| {
                s.busy = false;
                match result {
                    Ok(plan)
                        if plan.branch == previous.branch
                            && Some(&plan.head) == previous.head.as_ref() =>
                    {
                        s.info("就绪");
                        s.ask("撤销上次提交", prompt(&plan), Op::Undo(plan.into()));
                        return;
                    }
                    Ok(_) => s.fail("当前分支或提交已变化，请重新确认"),
                    Err(e) => s.fail(format!("{e:#}")),
                }
                s.refresh(true, cx);
            },
        );
        cx.notify();
    }

    pub(super) fn after_undo(&mut self, plan: Arc<UndoPlan>, cx: &mut Context<Self>) {
        self.amend = None;
        self.undo.pending = Some(plan);
        self.undo.check.cancel();
        self.undo.unpublished = false;
        self.browser.view.layout = workspace::FileLayout::List;
        self.browser.view.filter = workspace::Filter::Pending;
        self.browser.view.needle.clear();
        self.file_scroll = Default::default();
        self.enter_files(cx);
    }

    // The worker has no Window. Consume its result once, after the current
    // repository's draft has been selected in render.
    pub(super) fn restore_undo_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.undo.pending.take() else {
            return;
        };
        self.browser.input.update(cx, |v, c| v.set_value("", w, c));
        let previous = self.undo.inserted.take();
        let draft = self.draft.read(cx);
        if can_fill(
            draft.value().as_ref(),
            previous.as_deref(),
            draft.is_composing(),
        ) {
            self.draft
                .update(cx, |d, c| d.set_value(plan.message.clone(), w, c));
            self.undo.inserted = Some(plan.message.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::can_fill;

    #[test]
    fn only_replace_empty_or_unedited_undo_drafts() {
        assert!(can_fill("", None, false));
        assert!(can_fill("标题\n\n正文", Some("标题\n\n正文"), false));
        assert!(!can_fill("手动输入", None, false));
        assert!(!can_fill("提交说明已改", Some("提交说明"), false));
        assert!(!can_fill("", None, true));
        assert!(!can_fill("说明", Some("说明"), true));
    }
}

use super::*;

pub struct Amend {
    head: String,
    branch: String,
    inserted: Option<String>,
}
impl Desktop {
    pub fn toggle_amend(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.cancel_ai();
        cx.notify();
        if let Some(previous) = self.amend.take() {
            if let Some(original) = previous.inserted {
                self.draft.update(cx, |draft, cx| {
                    if !draft.is_composing() && draft.value().as_ref() == original {
                        draft.set_value("", w, cx);
                    }
                });
            }
            return;
        }
        let (Some(head), Some(repo)) = (self.status.head.clone(), self.repo.clone()) else {
            self.fail(i18n::ui().no_commit_to_amend_on_this_branch);
            return;
        };
        if self.status.operation.is_some() || self.status.conflicts != 0 {
            self.fail(i18n::ui().finish_pending_operation);
            return;
        }
        self.amend = Some(Amend {
            head: head.clone(),
            branch: self.status.branch.clone(),
            inserted: None,
        });
        if !self.draft.read(cx).value().is_empty() {
            return;
        }
        let generation = self.epoch.repo;
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let revision = head.clone();
            let message = executor
                .spawn(async move { repo.commit_message(&revision, &Cancel::default()) })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if generation != s.epoch.repo
                    || s.busy
                    || s.status.head.as_ref() != Some(&head)
                    || s.amend.as_ref().is_none_or(|a| a.head != head)
                {
                    return;
                }
                match message {
                    Ok(text)
                        if s.draft.read(cx).value().is_empty()
                            && !s.draft.read(cx).is_composing() =>
                    {
                        s.draft.update(cx, |d, c| d.set_value(text.clone(), w, c));
                        if let Some(a) = &mut s.amend {
                            a.inserted = Some(text);
                        }
                    }
                    Err(e) => s.fail(e),
                    _ => {}
                }
                cx.notify()
            });
        })
        .detach();
    }

    pub fn can_commit(&self) -> bool {
        self.page == Page::Files
            && self.ai.pull.is_none()
            && !self.global_busy()
            && !self.browser.pending
            && self.status.conflicts == 0
            && self.status.operation.is_none()
            && (!self.status.staged.is_empty() || self.amend.is_some())
    }

    pub fn submit_commit(&mut self, cx: &mut Context<Self>) {
        if self.busy
            || !self.can_commit()
            || self.form.is_some()
            || self.draft.read(cx).is_composing()
        {
            return;
        }
        cx.notify();
        let message = self.draft.read(cx).value().to_string();
        if message.trim().is_empty() {
            self.fail(i18n::ui().enter_a_commit_message);
            return;
        }
        let mut warnings = Vec::new();
        if let Some(amend) = &self.amend {
            if Some(&amend.head) != self.status.head.as_ref()
                || amend.branch != self.status.branch
                || self.status.operation.is_some()
            {
                self.fail(i18n::ui().amend_target_changed);
                return;
            }
            warnings.push(i18n::fmt!(amend_warning, amend.branch, &amend.head[..8]));
        }
        let total = self.status.staged.len();
        let hidden = total.saturating_sub(self.browser.list.visible.staged);
        if hidden > 0 {
            warnings.push(i18n::fmt!(hidden_staged_warning, hidden, total));
        }
        let op = Op::Commit {
            message,
            amend: self.amend.is_some(),
            expected: self.status.clone(),
        };
        if warnings.is_empty() {
            self.run(op, cx);
        } else {
            warnings.push(i18n::ui().continue_label.into());
            self.ask(i18n::ui().confirm_commit, warnings.join("\n"), op);
        }
    }
}

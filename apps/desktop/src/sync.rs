//! Remote dialogs own the confirmed plan. All Git work stays off the GPUI thread.
use super::*;
use engine::worker;
use git_model::{Integration, SyncRequest as Request};
use repo_session::{Divergence, Progress, ResumeSync, SyncOutcome, SyncPlan, Transfer};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LoginPrompt {
    Available,
    Used,
}

#[derive(Default)]
pub(super) struct SyncUi {
    pub(super) task: Option<Transfer>,
    pub(super) progress: Progress,
    serial: u64,
    pub(super) plan: Option<(SyncPlan, LoginPrompt)>,
    pub(super) last_push: Option<SyncPlan>,
    divergence: Option<Divergence>,
}

impl Desktop {
    pub(super) fn start_transfer(&mut self, cx: &mut Context<Self>) -> Transfer {
        self.track_transfer(Transfer::default(), cx)
    }
    pub(super) fn track_transfer(&mut self, t: Transfer, cx: &mut Context<Self>) -> Transfer {
        self.busy = true;
        self.info(i18n::ui().preparing_transfer);
        self.sync.task = Some(t.clone());
        self.sync.progress = t.progress();
        self.sync.serial += 1;
        let serial = self.sync.serial;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(75))
                    .await;
                if !this
                    .update(cx, |s, cx| {
                        let Some(t) = &s.sync.task else { return false };
                        if s.sync.serial != serial {
                            return false;
                        }
                        let p = t.progress();
                        if p != s.sync.progress {
                            s.sync.progress = p;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
        t
    }
    pub(super) fn cancel_transfer(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = &self.sync.task {
            t.cancel();
            self.sync.progress = t.progress();
            cx.notify()
        }
    }
    pub(super) fn request_sync(&mut self, op: Request, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.info(i18n::ui().checking_remote_and_refs);
        self.repo_window_worker(
            w,
            cx,
            move || repo.sync_plan(op),
            |s, result, w, cx| {
                s.busy = false;
                match result {
                    Ok(plan) => s.confirm_sync(plan, LoginPrompt::Available, cx),
                    Err(e) => s.prompt_or_fail(e, false, w, cx),
                }
            },
        );
    }

    fn confirm_sync(&mut self, plan: SyncPlan, login: LoginPrompt, cx: &mut Context<Self>) {
        let mut prompt = i18n::fmt!(
            remote_url,
            plan.remote(),
            plan.endpoint(),
            remotes::describe(plan.op())
        );
        if !plan.source().is_empty() {
            prompt.push_str(&i18n::fmt!(
                local_object_target_ref,
                plan.source(),
                plan.target()
            ));
        }
        if matches!(plan.op(), Request::Pull { .. }) {
            prompt.push_str(i18n::ui().autostash_hint);
        }
        if let Some(oid) = plan.expected() {
            prompt.push_str(&i18n::fmt!(expected_remote, oid))
        }
        self.form = Some(Form {
            id: "sync-confirm",
            title: i18n::fmt!(confirm_action, remotes::action_name(plan.op())),
            prompt,
            fields: vec![],
            action: None,
        });
        self.sync.plan = Some((plan, login));
        timings::mark("sync_confirmation_ready");
        self.info(i18n::ui().review_remote_url_and_operation_scope);
        cx.notify()
    }
    pub(super) fn submit_sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((plan, login)) = self.sync.plan.take() {
            self.run_sync(plan, login, w, cx);
        }
    }
    pub(super) fn resume_sync(&mut self, next: ResumeSync, w: &mut Window, cx: &mut Context<Self>) {
        match next {
            ResumeSync::Confirm(plan) => self.confirm_sync(plan, LoginPrompt::Used, cx),
            ResumeSync::Retry(plan) => self.run_sync(plan, LoginPrompt::Used, w, cx),
            ResumeSync::VerifyPush(plan) => {
                self.sync.last_push = Some(plan);
                self.verify_push(cx);
            }
        }
    }
    fn run_sync(
        &mut self,
        plan: SyncPlan,
        login: LoginPrompt,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        let task = self.start_transfer(cx);
        self.sync.divergence = None;
        let push = plan.is_push();
        let draft = self.draft.read(cx).value().to_string();
        let pulling = matches!(plan.op(), Request::Pull { .. });
        if push {
            self.sync.last_push = Some(plan.clone())
        }
        self.repo_window_worker(
            w,
            cx,
            move || repo.synchronize_with_draft(&plan, &task, &draft),
            move |s, result, w, cx| {
                let cancelled = s.sync.task.take().is_some_and(|t| t.progress().cancelled);
                s.busy = false;
                match result {
                    Ok(SyncOutcome::Complete(msg)) => s.info(msg),
                    Ok(SyncOutcome::Diverged(d)) => {
                        let p = d.plan();
                        let (ahead, behind) = d.counts();
                        s.keys_state.integration = None;
                        s.form = Some(Form {
                            id: "sync-diverged",
                            title: i18n::ui().branches_have_diverged.into(),
                            prompt: i18n::fmt!(
                                divergence_prompt,
                                ahead,
                                behind,
                                p.remote(),
                                p.target(),
                                p.source(),
                                d.fetched()
                            ),
                            action: None,
                            fields: vec![],
                        });
                        s.info(i18n::ui().upstream_fetched_choose_how_to_integrate);
                        timings::mark("pull_diverged");
                        s.sync.divergence = Some(d);
                    }
                    Err(_) if cancelled && pulling => s.info(i18n::ui().pull_stopped_before_merge),
                    Err(e)
                        if !cancelled
                            && login == LoginPrompt::Available
                            && e.downcast_ref::<repo_session::SyncLogin>()
                                .is_some_and(|l| l.confirmed()) =>
                    {
                        s.prompt_or_fail(e, true, w, cx);
                        return;
                    }
                    Err(e) if e.is::<repo_session::PushNotSent>() => {
                        if e.is::<repo_session::SyncLogin>() {
                            s.fail(i18n::ui().push_login_failed);
                        } else {
                            s.fail(format!("{e:#}"));
                        }
                    }
                    Err(e) if push => {
                        let msg = i18n::fmt!(verify_push_hint, e);
                        s.fail(&msg);
                        s.form = Some(Form {
                            id: "sync-verify",
                            title: i18n::ui().push_unconfirmed.into(),
                            prompt: msg,
                            action: None,
                            fields: vec![],
                        });
                    }
                    Err(e) => {
                        s.fail(format!("{e:#}"));
                        if pulling {
                            s.enter_files(cx)
                        }
                    }
                }
                s.refresh(true, cx);
            },
        )
    }
    pub(super) fn verify_push(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (Some(repo), Some(plan)) = (self.repo.clone(), self.sync.last_push.clone()) else {
            return;
        };
        let task = self.start_transfer(cx);
        worker(
            cx,
            move || repo.verify_push(&plan, &task),
            |s, result, _| {
                s.busy = false;
                s.sync.task = None;
                let message = match result {
                    Ok(v) => {
                        s.info(&v);
                        v
                    }
                    Err(e) => {
                        let m = format!("{e:#}");
                        s.fail(&m);
                        m
                    }
                };
                s.form = Some(Form {
                    id: "about",
                    title: i18n::ui().remote_verification.into(),
                    prompt: message,
                    action: None,
                    fields: vec![],
                });
            },
        )
    }
    pub(super) fn cancel_sync_dialog(&mut self) {
        if let Some(login) = self.form.as_ref().and_then(Form::sync_login) {
            self.info(if matches!(login.resume(), ResumeSync::VerifyPush(_)) {
                i18n::ui().verify_login_cancelled
            } else {
                i18n::ui().sync_login_cancelled
            });
        }
        self.sync.divergence = None;
        self.sync.plan = None;
        self.keys_state.integration = None;
    }
    pub(super) fn preview_pull(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (Some(repo), Some(d)) = (self.repo.clone(), self.sync.divergence.take()) else {
            return;
        };
        self.form = None;
        self.focus.focus(w, cx);
        self.busy = true;
        self.info(i18n::ui().reading_local_only_commits);
        let generation = self.epoch.repo;
        worker(
            cx,
            move || repo.preview_pull_rebase(d, &Cancel::default()),
            move |s, result, cx| {
                if generation != s.epoch.repo {
                    return;
                }
                s.busy = false;
                match result {
                    Ok(d) => {
                        let Some(plan) = d.preview() else {
                            return s.fail(i18n::ui().rebase_preview_unavailable_pull_again);
                        };
                        let (ahead, behind) = d.counts();
                        let prompt = i18n::fmt!(
                            local_only_upstream_only,
                            ahead,
                            behind,
                            history_edit::rebase_prompt(plan)
                        );
                        s.sync.divergence = Some(d);
                        s.keys_state.confirm = false;
                        s.form = Some(Form {
                            id: "pull-rebase",
                            title: i18n::ui().confirm_pull_with_rebase.into(),
                            prompt,
                            fields: vec![],
                            action: None,
                        });
                        s.info(i18n::ui().review_commit_range_and_recovery_options);
                        timings::mark("pull_rebase_preview");
                    }
                    Err(e) => s.fail(format!("{e:#}")),
                }
                cx.notify()
            },
        );
        cx.notify();
    }
    pub(super) fn integrate_pull(
        &mut self,
        mode: Integration,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let (Some(repo), Some(d)) = (self.repo.clone(), self.sync.divergence.take()) else {
            return;
        };
        self.form = None;
        self.focus.focus(w, cx);
        let task = self.start_transfer(cx);
        let draft = self.draft.read(cx).value().to_string();
        worker(
            cx,
            move || repo.integrate_with_transfer(&d, mode, &draft, &task),
            |s, result, cx| {
                let cancelled = s.sync.task.take().is_some_and(|t| t.progress().cancelled);
                s.busy = false;
                match result {
                    Ok(v) => {
                        timings::mark("pull_integrated");
                        s.info(v)
                    }
                    Err(_) if cancelled => s.info(i18n::ui().pull_stopped_before_merge),
                    Err(e) => {
                        s.fail(format!("{e:#}"));
                        s.enter_files(cx)
                    }
                }
                s.refresh(true, cx);
            },
        );
        cx.notify()
    }
    pub(super) fn remote_options(&self, mut body: Div, cx: &mut Context<Self>) -> Div {
        let Some(f) = &self.form else { return body };
        if !(f.id == "git-credentials" && f.action.is_none())
            && !matches!(
                f.id,
                "push" | "fetch" | "fetch-tags" | "remote-edit" | "remote-remove" | "push-tag"
            )
        {
            return body;
        }
        let Some(field) = f.fields.first() else {
            return body;
        };
        let mut choices = row().flex_wrap().gap(px(5.));
        for name in self.refs.remote_names.iter().take(8) {
            let value = name.clone();
            let field = field.clone();
            choices = choices.child(
                row()
                    .id(format!("choose-remote-{name}"))
                    .bg(rgb(palette().tint))
                    .text_color(rgb(palette().link))
                    .px(px(7.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .max_w(px(195.))
                    .cursor_pointer()
                    .child(ellipsis(name.clone()))
                    .on_click(cx.listener(move |_, _, w, cx| {
                        field.update(cx, |f, c| f.set_value(value.clone(), w, c))
                    })),
            )
        }
        body = body.child(choices);
        body
    }
}

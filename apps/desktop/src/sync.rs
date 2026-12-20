//! Remote dialogs own the confirmed plan. All Git work stays off the GPUI thread.
use super::*;
use engine::worker;
use git_model::{Integration, SyncRequest as Request};
use repo_session::{Divergence, Progress, SyncOutcome, SyncPlan, Transfer};

#[derive(Default)]
pub(super) struct SyncUi {
    pub(super) task: Option<Transfer>,
    pub(super) progress: Progress,
    serial: u64,
    pub(super) plan: Option<SyncPlan>,
    pub(super) last_push: Option<SyncPlan>,
    divergence: Option<Divergence>,
}

impl Desktop {
    pub(super) fn start_transfer(&mut self, cx: &mut Context<Self>) -> Transfer {
        self.track_transfer(Transfer::default(), cx)
    }
    pub(super) fn track_transfer(&mut self, t: Transfer, cx: &mut Context<Self>) -> Transfer {
        self.busy = true;
        self.info("正在准备传输…");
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
    pub(super) fn request_sync(&mut self, op: Request, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.info("正在核对实际远端和引用…");
        worker(
            cx,
            move || repo.sync_plan(op),
            |s, result, cx| {
                s.busy = false;
                let plan = match result {
                    Ok(plan) => plan,
                    Err(e) => {
                        s.fail(format!("{e:#}"));
                        return;
                    }
                };
                let mut prompt = format!(
                    "远端  {}\n地址  {}\n\n{}",
                    plan.remote(),
                    plan.endpoint(),
                    remotes::describe(plan.op())
                );
                if !plan.source().is_empty() {
                    prompt.push_str(&format!(
                        "\n本地对象  {}\n目标引用  {}",
                        plan.source(),
                        plan.target()
                    ));
                }
                if matches!(plan.op(), Request::Pull { .. }) {
                    prompt.push_str(
                        "\n\n有已跟踪的本地改动时会自动贮藏，整合后恢复。未跟踪文件保留原位。",
                    );
                }
                if let Some(oid) = plan.expected() {
                    prompt.push_str(&format!("\n预期远端  {oid}"))
                }
                s.form = Some(Form {
                    id: "sync-confirm",
                    title: format!("确认{}", remotes::action_name(plan.op())),
                    prompt,
                    fields: vec![],
                    action: None,
                });
                s.sync.plan = Some(plan);
                timings::mark("sync_confirmation_ready");
                s.info("请核对远端地址和操作范围");
                cx.notify()
            },
        )
    }
    pub(super) fn submit_sync(&mut self, cx: &mut Context<Self>) {
        let (Some(repo), Some(plan)) = (self.repo.clone(), self.sync.plan.take()) else {
            return;
        };
        if self.busy {
            return;
        }
        let task = self.start_transfer(cx);
        self.sync.divergence = None;
        let push = plan.is_push();
        let pulling = matches!(plan.op(), Request::Pull { .. });
        if push {
            self.sync.last_push = Some(plan.clone())
        }
        worker(
            cx,
            move || repo.synchronize(&plan, &task),
            move |s, result, cx| {
                s.sync.task = None;
                s.busy = false;
                match result {
                    Ok(SyncOutcome::Complete(msg)) => s.info(msg),
                    Ok(SyncOutcome::Diverged(d)) => {
                        let p = d.plan();
                        let (ahead, behind) = d.counts();
                        s.keys_state.integration = None;
                        s.form = Some(Form {
                            id: "sync-diverged",
                            title: "本地与上游已分叉".into(),
                            prompt: format!(
                                "{} · {}\n本地  {}（独有 {ahead} 条）\n上游  {}（独有 {behind} 条）\n\n合并会保留双方提交并创建合并提交。选择「预览变基…」检查将重放的提交和恢复方式。取消将保留已获取的远端引用和当前本地分支。",
                                p.remote(),
                                p.target(),
                                p.source(),
                                d.fetched()
                            ),
                            action: None,
                            fields: vec![],
                        });
                        s.info("已获取上游提交，请选择整合方式");
                        timings::mark("pull_diverged");
                        s.sync.divergence = Some(d);
                    }
                    Err(e) if push => {
                        let msg = format!(
                            "{e:#}\n请先核实远端引用，再决定是否需要推送。核实只读取目标，不会重试写入。"
                        );
                        s.fail(&msg);
                        s.form = Some(Form {
                            id: "sync-verify",
                            title: "推送未确认".into(),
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
                    title: "远端核实结果".into(),
                    prompt: message,
                    action: None,
                    fields: vec![],
                });
            },
        )
    }
    pub(super) fn cancel_sync_dialog(&mut self) {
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
        self.info("正在读取本地独有提交…");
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
                            return s.fail("未生成变基预览，请重新拉取");
                        };
                        let (ahead, behind) = d.counts();
                        let prompt = format!(
                            "本地独有 {ahead} 条，上游独有 {behind} 条。\n{}",
                            history_edit::rebase_prompt(plan)
                        );
                        s.sync.divergence = Some(d);
                        s.keys_state.confirm = false;
                        s.form = Some(Form {
                            id: "pull-rebase",
                            title: "确认拉取并变基".into(),
                            prompt,
                            fields: vec![],
                            action: None,
                        });
                        s.info("请核对提交范围与恢复方式");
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
        self.busy = true;
        self.info("正在整合上游提交…");
        worker(
            cx,
            move || repo.integrate(&d, mode),
            |s, result, cx| {
                s.busy = false;
                match result {
                    Ok(v) => {
                        timings::mark("pull_integrated");
                        s.info(v)
                    }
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
        if !matches!(
            f.id,
            "push" | "fetch" | "fetch-tags" | "remote-edit" | "remote-remove" | "push-tag"
        ) {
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

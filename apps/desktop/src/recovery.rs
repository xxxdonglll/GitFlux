//! Pull checkpoints are separate from undo's commit-only branch entries.
use super::*;
use repo_session::{RecoveryGroup, RecoveryPlan};

#[derive(Default)]
pub(super) struct Panel {
    groups: Vec<RecoveryGroup>,
    selection: Option<(usize, usize)>,
    plan: Option<Arc<RecoveryPlan>>,
    diff: Option<(String, String)>,
    wait: Option<&'static str>,
    error: String,
    writing: bool,
    request: Cancel,
}

pub(super) fn time(seconds: u64) -> String {
    jiff::Timestamp::from_second(seconds as i64)
        .map(|at| {
            at.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}
fn label(group: &RecoveryGroup, n: usize) -> String {
    let point = &group.points[n];
    let t = i18n::ui();
    let phase = match point.phase.as_str() {
        "pull" => return t.recovery_before_pull.into(),
        "backup" => return t.recovery_safety.into(),
        "merge" => t.merge,
        "rebase" => t.rebase,
        _ => t.restore_local_changes,
    };
    let ordinal = n + usize::from(group.points[0].phase != "pull");
    format!("{} #{ordinal} · {phase}", t.recovery_before_ai)
}
impl Desktop {
    pub(super) fn check_recovery_on_open(&self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone().filter(|r| r.recovery_interrupted()) else {
            return;
        };
        let epoch = self.epoch.repo;
        engine::worker(
            cx,
            move || repo.check_recovery(),
            move |s, result, _| {
                if s.epoch.repo == epoch && result.is_err() {
                    s.fail(i18n::ui().recovery_interrupted);
                }
            },
        );
    }
    pub(super) fn open_recovery(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy || self.form.is_some() || self.ai.active() {
            return;
        }
        self.recovery = Panel {
            wait: Some(i18n::ui().loading),
            ..Default::default()
        };
        self.form = Some(Form {
            id: "pull-recovery",
            title: i18n::ui().recovery_title.into(),
            prompt: String::new(),
            fields: vec![],
            action: None,
        });
        self.focus.focus(w, cx);
        let request = self.recovery.request.clone();
        self.repo_window_worker(
            w,
            cx,
            move || repo.recovery_groups(),
            move |s, result, _, _| {
                if request.cancelled() {
                    return;
                }
                s.recovery.wait = None;
                match result {
                    Ok(groups) => {
                        s.recovery.groups = groups;
                        timings::mark("recovery_list_ready");
                    }
                    Err(e) => s.recovery.error = format!("{e:#}"),
                }
            },
        );
        cx.notify();
    }
    pub(super) fn close_recovery(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.recovery.writing {
            return;
        }
        self.recovery.request.cancel();
        self.recovery = Default::default();
        self.form = None;
        self.focus.focus(w, cx);
        cx.notify();
    }
    fn review_recovery(&mut self, g: usize, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let id = self.recovery.groups[g].id.clone();
        let draft = self.draft.read(cx).value().to_string();
        let view = &mut self.recovery;
        let request = engine::next(&mut view.request);
        view.selection = Some((g, n));
        view.wait = Some(i18n::ui().recovery_check);
        view.error.clear();
        view.plan = None;
        view.diff = None;
        self.repo_window_worker(
            w,
            cx,
            move || repo.plan_recovery(&id, n, &draft),
            move |s, result, _, _| {
                if request.cancelled() {
                    return;
                }
                s.recovery.wait = None;
                match result {
                    Ok(plan) => {
                        timings::mark(if plan.reason.is_some() {
                            "recovery_read_only"
                        } else {
                            "recovery_ready"
                        });
                        s.recovery.plan = Some(Arc::new(plan));
                    }
                    Err(e) => s.recovery.error = format!("{e:#}"),
                }
            },
        );
        cx.notify();
    }
    fn recovery_file(&mut self, file: String, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(plan)) = (self.repo.clone(), self.recovery.plan.clone()) else {
            return;
        };
        let request = engine::next(&mut self.recovery.request);
        self.recovery.wait = Some(i18n::ui().loading_diff);
        self.repo_window_worker(
            w,
            cx,
            move || repo.recovery_diff(&plan, &file).map(|data| (file, data)),
            move |s, out, _, _| {
                if request.cancelled() {
                    return;
                }
                s.recovery.wait = None;
                match out {
                    Ok(v) => s.recovery.diff = Some(v),
                    Err(e) => s.recovery.error = format!("{e:#}"),
                }
            },
        );
        cx.notify();
    }
    fn keep_interrupted_state(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(plan)) = (self.repo.clone(), self.recovery.plan.clone()) else {
            return;
        };
        if self.busy || !plan.interrupted_backup {
            return;
        }
        let draft = self.draft.read(cx).value().to_string();
        self.busy = true;
        self.recovery.writing = true;
        self.recovery.wait = Some(i18n::ui().loading);
        self.repo_window_worker(
            w,
            cx,
            move || repo.keep_interrupted_state(&plan, &draft),
            |s, result, w, cx| {
                s.busy = false;
                s.recovery.writing = false;
                s.recovery.wait = None;
                match result {
                    Ok(()) => {
                        s.close_recovery(w, cx);
                        s.info(i18n::ui().recovery_ack);
                    }
                    Err(e) => s.recovery.error = format!("{e:#}"),
                }
            },
        );
        cx.notify();
    }
    fn apply_recovery(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(plan)) = (self.repo.clone(), self.recovery.plan.clone()) else {
            return;
        };
        if self.busy
            || self.recovery.wait.is_some()
            || plan.reason.is_some()
            || self.draft.read(cx).is_composing()
        {
            return;
        }
        let draft = self.draft.read(cx).value().to_string();
        self.busy = true;
        self.recovery.writing = true;
        self.recovery.wait = Some(i18n::ui().recovery_writing);
        self.repo_window_worker(
            w,
            cx,
            move || repo.restore_recovery(&plan, &draft),
            |s, result, w, cx| {
                s.busy = false;
                s.recovery.writing = false;
                s.recovery.wait = None;
                s.recovery.plan = None;
                match result {
                    Ok(text) => {
                        timings::mark("recovery_restored");
                        s.close_recovery(w, cx);
                        s.amend = None;
                        s.invalidate_description();
                        s.undo.cancel();
                        s.draft.update(cx, |field, cx| field.set_value(text, w, cx));
                        s.browser.view.filter = workspace::Filter::Pending;
                        s.browser.view.needle.clear();
                        s.browser
                            .input
                            .update(cx, |field, cx| field.set_value("", w, cx));
                        s.enter_files(cx);
                        s.info(i18n::ui().recovery_done);
                    }
                    Err(e) => s.recovery.error = format!("{e:#}"),
                }
                s.refresh(true, cx);
            },
        );
        cx.notify();
    }
    pub(super) fn recovery_modal(&self, cx: &mut Context<Self>) -> Div {
        let view = &self.recovery;
        let p = palette();
        let t = i18n::ui();
        let mut body = col().gap(px(9.));
        let mut footer = row().gap(px(8.)).justify_end().flex_shrink_0();
        if let Some((i, n)) = view.selection {
            let g = &view.groups[i];
            let pt = &g.points[n];
            body = body.child(
                ellipsis(format!(
                    "{}   ·   {}   ·   {}",
                    g.branch,
                    time(pt.time),
                    label(g, n)
                ))
                .text_color(rgb(p.link)),
            );
            if !view.writing {
                footer = footer.child(button("points", t.recovery_list, false).on_click(
                    cx.listener(|s, _, _, cx| {
                        s.recovery.request.cancel();
                        s.recovery.selection = None;
                        s.recovery.diff = None;
                        s.recovery.plan = None;
                        s.recovery.error.clear();
                        s.recovery.wait = None;
                        cx.notify();
                    }),
                ));
            }
        }
        if let Some(wait) = view.wait {
            body = body.child(div().p(px(16.)).text_color(rgb(p.link)).child(wait));
        } else if !view.error.is_empty() {
            body = body.child(div().text_color(rgb(p.warning)).child(view.error.clone()));
        } else if let Some((name, diff)) = &view.diff {
            body = body
                .child(div().child(name.clone()).font_weight(FontWeight::SEMIBOLD))
                .child(
                    div()
                        .rounded(px(6.))
                        .bg(rgb(p.panel))
                        .p(px(10.))
                        .child(diff.clone()),
                );
            footer = footer.child(button("review", t.recovery_preview, false).on_click(
                cx.listener(|s, _, _, cx| {
                    s.recovery.diff = None;
                    cx.notify();
                }),
            ));
        } else if let Some(plan) = &view.plan {
            if let Some(msg) = &plan.reason {
                body = body.child(
                    div()
                        .rounded(px(6.))
                        .bg(rgb(p.warning_bg))
                        .p(px(10.))
                        .text_color(rgb(p.warning))
                        .child(msg.clone()),
                );
            } else {
                body = body.child(
                    div()
                        .bg(rgb(p.tint))
                        .rounded(px(6.))
                        .p(px(10.))
                        .child(t.recovery_notice),
                );
            }
            if plan.reason.as_deref() == Some(t.recovery_interrupted) {
                body = body.child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(t.recovery_compare_backup),
                );
            }
            let mut links = plan.links_to_restore().peekable();
            if links.peek().is_some() {
                let mut notice = col()
                    .gap(px(5.))
                    .rounded(px(6.))
                    .bg(rgb(p.warning_bg))
                    .p(px(10.))
                    .child(
                        div()
                            .text_color(rgb(p.warning))
                            .child(t.recovery_link_notice),
                    );
                for (name, target) in links {
                    notice = notice.child(div().child(format!("{name} · {target}")));
                }
                body = body.child(notice);
            }
            if !plan.commits.is_empty() {
                body = body
                    .child(div().child(format!(
                        "{}  ·  {}",
                        t.recovery_commits,
                        plan.commits.len()
                    )))
                    .child(
                        div().text_color(rgb(p.muted)).child(
                            plan.commits
                                .iter()
                                .map(|s| &s[..12])
                                .collect::<Vec<_>>()
                                .join("   "),
                        ),
                    );
            }
            body = body.child(div().child(format!(
                "{}  ·  {}",
                t.recovery_diff_title,
                plan.changes.len()
            )));
            if plan.changes.is_empty() {
                body = body.child(div().text_color(rgb(p.muted)).child(t.recovery_no_files));
            }
            for (i, name) in plan.changes.iter().enumerate() {
                let file = name.clone();
                body = body.child(
                    row()
                        .id(("recovery-diff", i))
                        .w_full()
                        .gap(px(8.))
                        .cursor_pointer()
                        .hover(|el| el.bg(rgb(p.hover)))
                        .py(px(3.))
                        .child(ellipsis(name.clone()).flex_1())
                        .child(ellipsis(t.recovery_preview).text_color(rgb(p.link)))
                        .on_click(
                            cx.listener(move |s, _, w, cx| s.recovery_file(file.clone(), w, cx)),
                        ),
                );
            }
        } else {
            if view.groups.is_empty() {
                body = body.child(
                    div()
                        .py(px(18.))
                        .text_color(rgb(p.muted))
                        .child(t.recovery_empty),
                );
            }
            let mut count = 0;
            for (i, g) in view.groups.iter().enumerate() {
                let mut group = col()
                    .flex_shrink_0()
                    .bg(rgb(p.panel))
                    .p(px(10.))
                    .rounded(px(7.))
                    .gap(px(6.))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(icon("git-branch", 14., p.link))
                            .child(ellipsis(g.branch.clone()).font_weight(FontWeight::SEMIBOLD))
                            .child(ellipsis(time(g.points[0].time)).text_color(rgb(p.muted))),
                    );
                for (n, pt) in g.points.iter().enumerate().rev() {
                    count += 1;
                    let latest = n + 1 == g.points.len() && !g.backup;
                    let title = if n > 0 {
                        format!("{}   ·   {}", label(g, n), time(pt.time))
                    } else {
                        label(g, n)
                    };
                    group = group.child(
                        row().gap(px(8.)).child(ellipsis(title).flex_1()).child(
                            button(
                                ("recovery-point", count as usize),
                                t.recovery_preview,
                                latest,
                            )
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.review_recovery(i, n, w, cx)),
                            ),
                        ),
                    );
                }
                body = body.child(group);
            }
        }
        if !view.writing {
            footer = footer.child(
                button("close", t.close, false)
                    .on_click(cx.listener(|s, _, w, cx| s.close_recovery(w, cx))),
            );
            if view.wait.is_none()
                && view.diff.is_none()
                && let Some((i, n)) = view.selection
            {
                if view.error.is_empty() && view.plan.as_ref().is_some_and(|p| p.interrupted_backup)
                {
                    footer = footer.child(
                        button("keep-current", t.recovery_accept_current, false)
                            .on_click(cx.listener(|s, _, w, cx| s.keep_interrupted_state(w, cx))),
                    );
                } else if view.error.is_empty()
                    && view.plan.as_ref().is_some_and(|p| p.reason.is_none())
                {
                    footer = footer.child(
                        button("restore", t.recovery_confirm, true)
                            .on_click(cx.listener(|s, _, w, cx| s.apply_recovery(w, cx))),
                    );
                } else {
                    footer =
                        footer.child(button("recheck", t.recovery_check_again, false).on_click(
                            cx.listener(move |s, _, w, cx| s.review_recovery(i, n, w, cx)),
                        ));
                }
            }
        }
        let panel = col()
            .w(px(706.))
            .max_w(relative(0.97))
            .max_h(relative(0.93))
            .gap(px(13.))
            .p(px(18.))
            .text_size(px(13.))
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .shadow_lg()
            .child(
                row()
                    .gap(px(9.))
                    .flex_shrink_0()
                    .child(icon("archive-restore", 18., p.link))
                    .child(
                        ellipsis(t.recovery_title)
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .child(divider())
            .child(
                div()
                    .id((
                        "recovery-scroll",
                        usize::from(view.selection.is_some()) + usize::from(view.diff.is_some()),
                    ))
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(divider())
            .child(footer);
        row()
            .absolute()
            .inset_0()
            .top(px(layout::TITLE))
            .occlude()
            .justify_center()
            .bg(rgba(p.scrim))
            .child(panel)
    }
}

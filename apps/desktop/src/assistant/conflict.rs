//! A task owns its event stream and preview. Closing it never invokes Git.
use super::*;
use ai::FileProgress;
use repo_session::{ConflictActivity, ConflictPreview, PreviewOptions};
use std::{sync::Mutex, time::Instant};

struct Activity {
    started: Instant,
    elapsed: Option<Duration>,
    round: usize,
    files: usize,
    resolved: usize,
    skipped: usize,
    file: String,
    status: String,
    feedback: String,
    log: Vec<(u64, String)>,
}
impl Activity {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            elapsed: None,
            round: 0,
            files: 0,
            resolved: 0,
            skipped: 0,
            file: String::new(),
            status: i18n::ui().checking_conflicts.into(),
            feedback: String::new(),
            log: vec![],
        }
    }
    fn record(&mut self, event: ConflictActivity) {
        use ConflictActivity::*;
        let msg = match event {
            Round(n, count, phase) => {
                self.round = n;
                self.files = count;
                self.resolved = 0;
                self.skipped = 0;
                self.feedback.clear();
                self.file.clear();
                i18n::fmt!(ai_round_type, n, phase)
            }
            File(FileProgress::Reading(path)) => {
                self.file = path.clone();
                i18n::fmt!(ai_read_file, path)
            }
            File(FileProgress::Solved(path, note)) => {
                self.file = path.clone();
                self.resolved += 1;
                self.feedback = note;
                i18n::fmt!(ai_solved_file, path)
            }
            File(FileProgress::Feedback(note)) => {
                self.feedback = note.clone();
                note
            }
            Skipped(path, why) => {
                self.skipped += 1;
                self.file = path.clone();
                self.feedback = why.clone();
                i18n::fmt!(ai_skip_file, path, why)
            }
            Related(path) => i18n::fmt!(related_fix, path),
            Lookup(path) => i18n::fmt!(ai_read_file, path),
            Status(msg) => msg,
        };
        if self.log.last().is_none_or(|(_, prev)| prev != &msg) {
            self.log
                .push((self.started.elapsed().as_secs(), msg.clone()));
        }
        self.status = msg;
    }
}

pub(super) struct Live {
    activity: Arc<Mutex<Activity>>,
    expanded: bool,
    preview: Option<ConflictPreview>,
    failure: Option<String>,
    applying: bool,
    selected: Option<(usize, usize, String)>,
}
fn clock(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}
impl Desktop {
    pub(super) fn start_conflict(&mut self, repo: Repository, cx: &mut Context<Self>) {
        let Some(service) = self.ai_service(Purpose::Conflict) else {
            return self.fail(i18n::ui().configure_ai_first);
        };
        let id = self.ai.pull.clone();
        let target = self.status.clone();
        let epoch = self.epoch.repo;
        let access = self.prefs.ai_access;
        let selection = self.prefs.ai.clone();
        let language = self.prefs.ai_language;
        let checks = self
            .prefs
            .projects
            .get(repo.path())
            .filter(|p| p.trusted)
            .map(|p| repo_session::Verification {
                checker: (!p.ai_check.as_os_str().is_empty()).then(|| p.ai_check.clone()),
                unity: (!p.unity_merge.as_os_str().is_empty()).then(|| p.unity_merge.clone()),
            })
            .unwrap_or_default();
        self.cancel_ai();
        let token = Cancel::default();
        self.ai.job = Some(token.clone());
        self.ai.solving = true;
        self.busy = true;
        let activity = Arc::new(Mutex::new(Activity::new()));
        self.ai.conflict = Some(Live {
            activity: activity.clone(),
            expanded: false,
            preview: None,
            failure: None,
            applying: false,
            selected: None,
        });
        self.form = Some(Form {
            id: "ai-conflict",
            title: i18n::ui().resolve_with_ai.into(),
            fields: vec![],
            action: None,
            prompt: String::new(),
        });
        let watch = token.clone();
        cx.spawn(async move |this, cx| {
            while !watch.cancelled() {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    watch.cancel();
                    break;
                }
            }
        })
        .detach();
        let c = token.clone();
        engine::worker(
            cx,
            move || {
                i18n::with_output(language, || {
                    let model = provider(service, &selection, &c)?;
                    repo.preview_conflicts(
                        &target,
                        id.as_deref(),
                        PreviewOptions {
                            access,
                            checks: &checks,
                            model: model.as_ref(),
                            cancel: &c,
                            observer: &|e| {
                                if !c.cancelled()
                                    && let Ok(mut a) = activity.lock()
                                {
                                    a.record(e)
                                }
                            },
                        },
                    )
                })
            },
            move |s, result, cx| {
                if token.cancelled() || s.epoch.repo != epoch {
                    return;
                }
                token.cancel();
                s.ai.job = None;
                let Some(live) = s.ai.conflict.as_mut() else {
                    return;
                };
                if let Ok(mut a) = live.activity.lock() {
                    a.elapsed = Some(a.started.elapsed())
                }
                match result {
                    Ok(plan) => live.preview = Some(plan),
                    Err(e) => {
                        live.failure = Some(format!("{e:#}"));
                        s.refresh_bindings(cx)
                    }
                }
            },
        );
        cx.notify();
    }
    pub(crate) fn close_conflict(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(live) = &self.ai.conflict else {
            return false;
        };
        if live.applying {
            return true;
        }
        if let Some(job) = self.ai.job.take() {
            job.cancel()
        }
        self.ai.conflict = None;
        self.ai.solving = false;
        self.busy = false;
        self.form = None;
        self.keys_state.confirm = false;
        self.focus.focus(w, cx);
        self.info(i18n::ui().ai_cancelled_preview);
        self.refresh(true, cx);
        cx.notify();
        true
    }
    fn approve_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let Some(live) = self.ai.conflict.as_mut() else {
            return;
        };
        let Some(preview) = live.preview.take() else {
            return;
        };
        live.applying = true;
        let language = self.prefs.ai_language;
        let epoch = self.epoch.repo;
        engine::worker(
            cx,
            move || {
                Ok(i18n::with_output(language, || {
                    repo.apply_conflict_preview(preview)
                }))
            },
            move |s, out, cx| {
                if s.epoch.repo != epoch {
                    return;
                }
                let result = out.and_then(|report| {
                    s.ai.draft_language = language;
                    s.ai.draft_notes.extend(report.draft);
                    report.result
                });
                s.finish_resolution(result, true, cx);
            },
        );
        cx.notify();
    }

    pub(crate) fn conflict_modal(&self, cx: &mut Context<Self>) -> Div {
        let Some(live) = self.ai.conflict.as_ref() else {
            return div();
        };
        let p = palette();
        let t = i18n::ui();
        let activity = live.activity.lock().unwrap_or_else(|e| e.into_inner());
        let a = &*activity;
        let elapsed = clock(a.elapsed.unwrap_or_else(|| a.started.elapsed()).as_secs());
        let review = live
            .preview
            .as_ref()
            .is_some_and(ConflictPreview::can_apply);
        let partial = live
            .preview
            .as_ref()
            .is_some_and(|p| !p.skipped().is_empty());
        let heading = if live.applying {
            t.ai_applying
        } else if partial && !review {
            t.ai_manual_remaining
        } else if review {
            t.ai_wait_confirm
        } else if live.failure.is_some() {
            t.ai_blocked
        } else {
            &a.status
        };
        let header = row()
            .gap(px(10.))
            .flex_shrink_0()
            .child(icon("sparkles", 18., p.link))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(16.))
                    .child(t.resolve_with_ai),
            )
            .child(
                ellipsis(
                    self.repo
                        .as_ref()
                        .and_then(|r| r.path().file_name())
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                )
                .text_color(rgb(p.muted))
                .flex_1(),
            )
            .when(!live.applying, |r| {
                r.child(
                    row()
                        .id("close-conflict")
                        .size(px(28.))
                        .justify_center()
                        .cursor_pointer()
                        .rounded(px(6.))
                        .hover(|d| d.bg(rgb(p.hover)))
                        .child(icon("x", 17., p.muted))
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.close_conflict(w, cx);
                        })),
                )
            });
        let mut body = col().gap(px(10.)).flex_shrink_0().child(
            row()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if live.failure.is_some() {
                            p.warning
                        } else {
                            p.text
                        }))
                        .child(heading.to_owned()),
                )
                .child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(i18n::fmt!(ai_clock, elapsed)),
                ),
        );
        if let Some(plan) = &live.preview {
            body = body.child(self.conflict_files(plan, live, cx));
        } else if !live.applying {
            if a.files > 0 {
                body = body
                    .child(
                        div()
                            .h(px(5.))
                            .w_full()
                            .rounded(px(3.))
                            .bg(rgb(p.border))
                            .child(div().h_full().rounded(px(3.)).bg(rgb(p.link)).w(relative(
                                ((a.resolved + a.skipped) as f32 / a.files as f32).min(1.0),
                            ))),
                    )
                    .child(
                        row()
                            .gap(px(10.))
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(if a.skipped > 0 {
                                i18n::fmt!(ai_partial_count, a.resolved, a.skipped)
                            } else {
                                i18n::fmt!(ai_round_files, a.round, a.resolved, a.files)
                            })
                            .child(ellipsis(a.file.clone()).flex_1()),
                    );
            }
            if let Some(err) = &live.failure {
                body = body.child(
                    div()
                        .rounded(px(6.))
                        .bg(rgb(p.warning_bg))
                        .p(px(12.))
                        .child(err.clone()),
                );
            } else if !a.feedback.is_empty() {
                body = body.child(
                    col()
                        .gap(px(4.))
                        .rounded(px(6.))
                        .bg(rgb(p.tint))
                        .p(px(12.))
                        .child(div().text_color(rgb(p.link)).child(t.ai_feedback))
                        .child(a.feedback.clone()),
                );
            }
        }
        if !live.applying && !a.log.is_empty() {
            body = body.child(
                row()
                    .child(t.ai_events)
                    .child(flex())
                    .when(a.log.len() > 3, |r| {
                        r.child(
                            button(
                                "ai-log",
                                if live.expanded {
                                    t.ai_recent.to_string()
                                } else {
                                    i18n::fmt!(ai_show_all, a.log.len())
                                },
                                false,
                            )
                            .h(px(25.))
                            .text_color(rgb(p.link))
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some(v) = &mut s.ai.conflict {
                                    v.expanded = !v.expanded
                                }
                                cx.notify();
                            })),
                        )
                    }),
            );
            for (sec, msg) in a
                .log
                .iter()
                .rev()
                .take(if live.expanded { a.log.len() } else { 3 })
            {
                body = body.child(
                    row()
                        .gap(px(10.))
                        .items_start()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.muted))
                                .child(clock(*sec)),
                        )
                        .child(div().flex_1().min_w_0().child(msg.clone())),
                );
            }
        }
        let footer = row()
            .gap(px(9.))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(if live.applying {
                        t.ai_applying
                    } else {
                        t.ai_isolated
                    }),
            )
            .when(!live.applying, |r| {
                r.child(
                    button(
                        "ai-drop",
                        if live.preview.is_some() || live.failure.is_some() {
                            t.ai_abandon
                        } else {
                            t.ai_hand_over
                        },
                        false,
                    )
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.close_conflict(w, cx);
                    })),
                )
            })
            .when(review, |r| {
                r.child(
                    button(
                        "ai-approve",
                        if partial {
                            t.ai_apply_partial
                        } else {
                            t.ai_apply_preview
                        },
                        true,
                    )
                    .on_click(cx.listener(|s, _, _, cx| s.approve_conflict(cx))),
                )
            });
        let panel = col()
            .w(px(678.))
            .max_w(relative(0.97))
            .max_h(relative(0.95))
            .gap(px(13.))
            .p(px(18.))
            .text_size(px(13.))
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .shadow_lg()
            .child(header)
            .child(divider())
            .child(
                div()
                    .id(("conflict-body", usize::from(review)))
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

    fn conflict_files(&self, plan: &ConflictPreview, live: &Live, cx: &mut Context<Self>) -> Div {
        let t = i18n::ui();
        let p = palette();
        let conflicts = plan.files().filter(|v| v.3).count();
        let mut list = col()
            .gap(px(7.))
            .child(i18n::fmt!(
                ai_preview_totals,
                plan.rounds(),
                conflicts,
                plan.files().count() - conflicts
            ))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(t.ai_preview_verified),
            );
        if !plan.skipped().is_empty() {
            let mut skipped = col()
                .p(px(10.))
                .gap(px(6.))
                .rounded(px(6.))
                .bg(rgb(p.warning_bg))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.warning))
                        .child(i18n::fmt!(
                            ai_partial_count,
                            conflicts,
                            plan.skipped().len()
                        )),
                )
                .child(div().text_size(px(12.)).child(if plan.can_apply() {
                    t.ai_partial_preview
                } else {
                    t.ai_no_apply
                }));
            for (path, why) in plan.skipped() {
                skipped = skipped
                    .child(div().text_color(rgb(p.warning)).child(path.clone()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(why.clone()),
                    );
            }
            list = list.child(skipped);
        }
        let mut group = None;
        for (n, (i, j, path, is_conflict, reason)) in plan.files().enumerate() {
            if group != Some((i, is_conflict)) {
                group = Some((i, is_conflict));
                list = list
                    .child(div().pt(px(6.)).text_color(rgb(p.link)).child(i18n::fmt!(
                        ai_round_type,
                        i + 1,
                        if is_conflict { t.ai_fix } else { t.ai_related }
                    )))
                    .child(divider());
            }
            let selected = live
                .selected
                .as_ref()
                .filter(|(a, b, _)| (*a, *b) == (i, j));
            list = list.child(
                row()
                    .id(("preview-file", n))
                    .gap(px(5.))
                    .py(px(4.))
                    .cursor_pointer()
                    .hover(|r| r.bg(rgb(p.hover)))
                    .child(icon(
                        if selected.is_some() {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        14.,
                        p.muted,
                    ))
                    .child(div().flex_1().child(path.to_owned()))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(live) = &mut s.ai.conflict
                            && let Some(plan) = &live.preview
                        {
                            live.selected = if live
                                .selected
                                .as_ref()
                                .is_some_and(|(a, b, _)| (*a, *b) == (i, j))
                            {
                                None
                            } else {
                                plan.diff(i, j).map(|d| (i, j, d))
                            };
                        }
                        cx.notify();
                    })),
            );
            list = list.child(
                div()
                    .pl(px(19.))
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(reason.to_owned()),
            );
            if let Some((_, _, diff)) = selected {
                list = list.child(
                    div()
                        .id(("conflict-diff", n))
                        .bg(rgb(p.panel))
                        .p(px(10.))
                        .overflow_x_scroll()
                        .child(col().text_size(px(12.)).whitespace_nowrap().children(
                            diff.lines().map(|line| {
                                let color = match line.as_bytes().first() {
                                    Some(b'+') => p.success,
                                    Some(b'-') => p.danger,
                                    Some(b'@') => p.link,
                                    _ => p.text,
                                };
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(color))
                                    .child(line.to_owned())
                            }),
                        )),
                );
            }
        }
        list.child(divider()).child(
            div()
                .text_color(rgb(p.muted))
                .text_size(px(12.))
                .child(plan.summary().to_owned()),
        )
    }
}

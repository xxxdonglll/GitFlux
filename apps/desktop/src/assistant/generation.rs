//! Session-only generation and resume. Only the worker owns AI input.
use super::*;
use ai::{Analysis, AnalysisPhase, AnalysisProgress};
use std::{sync::Mutex, time::Instant};

#[derive(Clone)]
struct Target {
    status: Arc<Status>,
    amend: bool,
    service: AiService,
    selection: native::AiPreferences,
    rules: ai_core::rules::CommitRules,
    access: ai_core::RepoAccess,
    language: i18n::Language,
    draft: String,
}
impl Target {
    fn valid(&self, s: &Desktop) -> bool {
        self.amend == s.amend.is_some()
            && self.status.same_commit_target(&s.status)
            && self.selection == s.prefs.ai
            && self.rules == s.prefs.commit_rules
            && self.access == s.prefs.ai_access
            && self.language == s.prefs.ai_language
    }
}
struct Meter {
    since: Instant,
    progress: AnalysisProgress,
    details: Vec<ai::Detail>,
}
impl Meter {
    fn update(&mut self, mut event: AnalysisProgress) {
        self.since = Instant::now();
        for (i, d) in event.changes.drain(..) {
            if let Some(old) = self.details.get_mut(i) {
                *old = d
            } else {
                self.details.push(d)
            }
        }
        self.progress = event;
    }
}

pub(super) struct Live {
    target: Target,
    expanded: bool,
    paused: Option<Box<Analysis>>,
    meter: Arc<Mutex<Meter>>,
}
enum Outcome {
    Paused(Box<Analysis>, String),
    Done(ai::Summary),
}

pub(super) fn usage(requests: usize, tokens: Option<u64>) -> String {
    let mut line = i18n::fmt!(ai_calls, requests);
    if let Some(n) = tokens {
        line.push_str(" · ");
        line.push_str(&i18n::fmt!(ai_usage, n))
    }
    line
}

impl Desktop {
    pub(super) fn recheck_generation(&mut self) {
        if self
            .ai
            .generation
            .as_ref()
            .is_some_and(|g| !g.target.valid(self))
        {
            self.invalidate_description();
            self.fail(i18n::ui().ai_resume_changed);
        }
    }
    pub(super) fn generate_message(&mut self, resume: bool, cx: &mut Context<Self>) {
        if self.ai.solving {
            return;
        }
        if !resume && self.ai.generation.take().is_some() {
            if let Some(job) = self.ai.job.take() {
                job.cancel()
            }
            self.info(i18n::ui().ai_cancel_notice);
            cx.notify();
            return;
        }
        if self.ai.job.is_some() || self.busy || !self.status_current || self.form.is_some() {
            return;
        }
        self.recheck_generation();
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if !self.can_commit() {
            return;
        }
        let Some(service) = self.ai_service(Purpose::Description) else {
            self.fail(i18n::ui().configure_ai_first);
            return;
        };
        if !resume {
            self.ai.generation = Some(Live {
                target: Target {
                    status: self.status.clone(),
                    amend: self.amend.is_some(),
                    service,
                    selection: self.prefs.ai.clone(),
                    rules: self.prefs.commit_rules.clone(),
                    access: self.prefs.ai_access,
                    language: self.prefs.ai_language,
                    draft: self.draft.read(cx).value().to_string(),
                },
                expanded: false,
                paused: None,
                meter: Arc::new(Mutex::new(Meter {
                    since: Instant::now(),
                    progress: Default::default(),
                    details: vec![],
                })),
            });
            self.ai.report = ReportView::default();
        }
        let Some(live) = self.ai.generation.as_mut() else {
            return;
        };
        if service != live.target.service {
            self.invalidate_description();
            self.fail(i18n::ui().ai_resume_changed);
            cx.notify();
            return;
        }
        let paused = live.paused.take();
        if resume && paused.is_none() {
            return;
        }
        let meter = live.meter.clone();
        if let Ok(mut m) = meter.lock() {
            m.since = Instant::now();
            m.progress.phase = AnalysisPhase::Preparing;
            m.progress.current.clear();
        }
        let target = live.target.clone();
        let token = Cancel::default();
        let c = token.clone();
        self.ai.job = Some(token.clone());
        self.ai.candidate = None;
        self.info(i18n::ui().generating_a_message_from_your_changes);
        // The provider may not send a single event while it is thinking.
        let watch = token.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                if watch.cancelled() || this.update(cx, |_, cx| cx.notify()).is_err() {
                    watch.cancel();
                    break;
                }
            }
        })
        .detach();
        engine::worker(
            cx,
            move || {
                i18n::with_output(target.language, || {
                    let prepared =
                        repo.prepare_message(&target.status, target.amend, &target.rules, &c)?;
                    let mut analysis = if let Some(previous) = paused {
                        previous.verify(&prepared)?;
                        drop(prepared);
                        previous
                    } else {
                        Box::new(Analysis::new(prepared)?)
                    };
                    let model = provider(target.service, &target.selection, &c)?;
                    let answer = repo.analyze_message(
                        &mut analysis,
                        target.access,
                        model.as_ref(),
                        &c,
                        &mut |progress| {
                            if let Ok(mut m) = meter.lock() {
                                m.update(progress)
                            }
                        },
                    );
                    repo.verify_message(&target.status, &c)?;
                    match answer {
                        Ok(mut answer) => {
                            answer.message =
                                repo_session::preserve_resolutions(&answer.message, &target.draft);
                            Ok(Outcome::Done(answer))
                        }
                        Err(e) if e.is::<ai_core::TemporaryFailure>() => {
                            Ok(Outcome::Paused(analysis, e.root_cause().to_string()))
                        }
                        Err(e) => Err(e),
                    }
                })
            },
            move |s, result, cx| {
                if token.cancelled() {
                    return;
                }
                token.cancel();
                s.ai.job = None;
                let Some(mut live) = s.ai.generation.take() else {
                    return;
                };
                if !live.target.valid(s) || s.busy && !s.options.saving {
                    s.fail(i18n::ui().ai_target_changed);
                    return;
                }
                match result {
                    Ok(Outcome::Done(answer)) => {
                        s.ai.candidate = Some(Candidate {
                            target: live.target.status,
                            amend: live.target.amend,
                            draft: live.target.draft,
                            answer,
                            arrived: true,
                        });
                    }
                    Ok(Outcome::Paused(job, msg)) => {
                        live.paused = Some(job);
                        s.ai.generation = Some(live);
                        s.fail(format!("{} · {msg}", i18n::ui().ai_paused));
                    }
                    Err(e) => {
                        s.refresh_bindings(cx);
                        s.fail(format!("{e:#}"))
                    }
                }
            },
        );
        cx.notify();
    }

    pub(crate) fn generation_panel(&self, height: f32, cx: &mut Context<Self>) -> Option<Div> {
        let live = self.ai.generation.as_ref()?;
        let m = live.meter.lock().ok()?;
        let status = &m.progress;
        let elapsed = m.since.elapsed().as_secs();
        let paused = live.paused.is_some();
        let p = palette();
        let t = i18n::ui();
        let label = if paused {
            t.ai_paused.to_string()
        } else {
            match status.phase {
                AnalysisPhase::Preparing => t.ai_preparing.into(),
                AnalysisPhase::Catalog => t.ai_sending_catalog.into(),
                AnalysisPhase::Reading => t.ai_lookup.into(),
                AnalysisPhase::Filling => t.ai_fill_missing.into(),
                AnalysisPhase::Summarizing => t.ai_synthesizing.into(),
                AnalysisPhase::Retry(delay) => {
                    let seconds = delay.as_secs() + u64::from(delay.subsec_nanos() != 0);
                    i18n::fmt!(ai_retrying, seconds.saturating_sub(elapsed))
                }
            }
        };
        let mode = if live.target.rules.full_analysis {
            t.ai_complete
        } else {
            t.ai_rule_balance
        };
        let color = if paused { p.warning } else { p.link };
        let mut top = row()
            .gap(px(9.))
            .child(icon("sparkles", 14., color))
            .child(
                div()
                    .text_color(rgb(color))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            )
            .child(ellipsis(status.current.clone()).flex_1())
            .child(div().text_color(rgb(p.muted)).child(mode));
        if paused {
            top = top.child(
                button("ai-resume", t.ai_resume, true)
                    .h(px(24.))
                    .on_click(cx.listener(|s, _, _, cx| s.generate_message(true, cx))),
            );
        } else if !matches!(status.phase, AnalysisPhase::Retry(_)) {
            top = top.child(i18n::fmt!(ai_elapsed, elapsed));
        }
        let mut panel = col()
            .gap(px(5.))
            .flex_shrink_0()
            .text_size(px(12.))
            .child(top);
        if status.total > 0 {
            let ratio = status.complete as f32 / status.total as f32;
            panel = panel.child(
                div()
                    .rounded(px(3.))
                    .h(px(4.))
                    .w_full()
                    .bg(rgb(p.border))
                    .child(
                        div()
                            .rounded(px(3.))
                            .h_full()
                            .w(relative(ratio))
                            .bg(rgb(color)),
                    ),
            );
        }
        panel = panel.child(
            row()
                .gap(px(10.))
                .child(
                    row()
                        .id("ai-progress-details")
                        .gap(px(4.))
                        .cursor_pointer()
                        .child(icon(
                            if live.expanded {
                                "chevron-up"
                            } else {
                                "chevron-down"
                            },
                            13.,
                            p.link,
                        ))
                        .child(t.ai_progress_detail)
                        .on_click(cx.listener(|s, _, _, cx| {
                            if let Some(live) = &mut s.ai.generation {
                                live.expanded = !live.expanded;
                            }
                            cx.notify();
                        })),
                )
                .when(status.total > 0, |r| {
                    r.child(i18n::fmt!(ai_sent_files, status.complete, status.total))
                })
                .child(flex())
                .child(ellipsis(usage(status.requests, status.tokens)).text_color(rgb(p.muted))),
        );
        if live.expanded && !m.details.is_empty() {
            panel = panel.child(
                col()
                    .id("live-analysis-list")
                    .max_h(px((height - 540.).clamp(92., 208.)))
                    .overflow_y_scroll()
                    .child(self.coverage_report(&m.details, false, cx)),
            );
        }
        Some(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::{AnalysisProgress, Instant, Meter, usage};
    #[test]
    fn meter_keeps_prior_rows_and_omits_unreported_tokens() {
        let mut meter = Meter {
            since: Instant::now(),
            progress: Default::default(),
            details: vec![],
        };
        let entry = |coverage| ai::Detail {
            path: "Panel.cs".into(),
            coverage,
            reason: String::new(),
            rule: None,
        };
        meter.update(AnalysisProgress {
            changes: vec![
                (0, entry(ai::Coverage::Pending)),
                (1, entry(ai::Coverage::Skipped)),
            ],
            ..Default::default()
        });
        meter.update(AnalysisProgress {
            changes: vec![(0, entry(ai::Coverage::Partial))],
            ..Default::default()
        });
        assert_eq!(meter.details.len(), 2);
        assert_eq!(meter.details[1].coverage, ai::Coverage::Skipped);
        assert_eq!(meter.details[0].coverage, ai::Coverage::Partial);
        assert_eq!(usage(1, None), i18n::fmt!(ai_calls, 1));
        assert!(usage(2, Some(151)).contains("151"));
    }
}

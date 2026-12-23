use super::*;
use conflict_agent::{TrialFailure, TrialProgress};
use std::time::Instant;

pub(super) enum Outcome {
    Passed(String),
    Failed(TrialFailure),
    Cancelled,
}

pub(super) struct Trial {
    started: Instant,
    pub(super) progress: TrialProgress,
    pub(super) result: Option<(Duration, Outcome)>,
    expanded: bool,
}
impl Trial {
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            progress: TrialProgress::default(),
            result: None,
            expanded: false,
        }
    }
    pub(super) fn finish(&mut self, outcome: Outcome) {
        self.result = Some((self.started.elapsed(), outcome));
    }
    pub(super) fn retryable(&self) -> bool {
        matches!(
            self.result,
            Some((_, Outcome::Failed(_) | Outcome::Cancelled))
        )
    }
    pub(super) fn view(&self, cx: &mut Context<Desktop>) -> Div {
        let t = i18n::ui();
        let p = palette();
        let (elapsed, outcome) = self.result.as_ref().map_or_else(
            || (self.started.elapsed(), None),
            |(d, result)| (*d, Some(result)),
        );
        let (title, color, hint) = match outcome {
            None => (t.agent_testing, p.link, self.progress.stage().label()),
            Some(Outcome::Passed(model)) => (t.agent_ok, p.success, model.as_str()),
            Some(Outcome::Failed(_)) => (
                t.agent_trial_failed,
                p.danger,
                self.progress.stage().label(),
            ),
            Some(Outcome::Cancelled) => (t.agent_trial_cancelled, p.muted, ""),
        };
        let mut panel = col()
            .flex_shrink_0()
            .gap(px(4.))
            .rounded(px(6.))
            .px(px(10.))
            .py(px(7.))
            .text_size(px(12.))
            .bg(rgb(if matches!(outcome, Some(Outcome::Failed(_))) {
                p.error_bg
            } else {
                p.panel
            }))
            .child(
                row()
                    .gap(px(7.))
                    .child(div().rounded_full().size(px(7.)).bg(rgb(color)))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(color))
                            .child(title),
                    )
                    .child(ellipsis(hint.to_owned()).flex_1())
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(p.muted))
                            .child(i18n::fmt!(
                                agent_trial_time,
                                format!("{:.1}", elapsed.as_secs_f32())
                            )),
                    ),
            );
        if let Some(Outcome::Failed(failure)) = outcome {
            panel = panel.child(div().child(failure.reason)).child(
                row()
                    .gap(px(8.))
                    .flex_wrap()
                    .child(
                        button(
                            "agent-error-details",
                            if self.expanded {
                                t.agent_trial_hide
                            } else {
                                t.agent_trial_details
                            },
                            false,
                        )
                        .h(px(24.))
                        .on_click(cx.listener(|s, _, _, cx| {
                            if let Some(trial) = s
                                .options
                                .selectors
                                .as_mut()
                                .and_then(|p| p.agent.trial.as_mut())
                            {
                                trial.expanded = !trial.expanded;
                                cx.notify();
                            }
                        })),
                    )
                    .when(self.expanded, |r| {
                        r.child(div().text_color(rgb(p.muted)).child(failure.detail.clone()))
                    }),
            );
        }
        panel
    }
}

impl Desktop {
    pub(super) fn tick_agent_trial(&self, token: Cancel, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if token.cancelled()
                    || !this
                        .update(cx, |s, cx| {
                            let active = s
                                .options
                                .selectors
                                .as_ref()
                                .is_some_and(|p| p.agent.running && p.agent.trial.is_some());
                            if active {
                                cx.notify();
                            }
                            active
                        })
                        .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
}

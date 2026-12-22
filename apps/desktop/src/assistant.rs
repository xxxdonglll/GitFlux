//! Async requests are scoped to the current desktop session. No persistent AI consent.
use super::*;
use ai_deepseek::{DeepSeek, Profile};
use native::{AiService, credentials::Vault};
mod conflict;
mod generation;
mod report;
mod services;
pub(super) use report::ReportView;
pub(crate) use services::{Bindings, Purpose};

pub(super) fn profile(ai: &native::AiPreferences) -> anyhow::Result<Profile> {
    Profile::from_ids(ai.model.as_deref(), ai.reasoning_effort.as_deref())
}
fn provider(
    service: AiService,
    ai: &native::AiPreferences,
    stop: &Cancel,
) -> anyhow::Result<Box<dyn ai_core::ModelProvider>> {
    if service == AiService::ChatGpt {
        let chat = ai
            .chatgpt
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!(i18n::ui().configure_chatgpt_first))?;
        let choice = chat
            .choices
            .get(&chat.account)
            .ok_or_else(|| anyhow::anyhow!(i18n::ui().chatgpt_setup_required))?;
        return Ok(Box::new(ai_chatgpt::ChatGpt::connect(
            &chat.account,
            choice.clone(),
            &|| stop.cancelled(),
        )?));
    }
    Ok(Box::new(DeepSeek::connect(&Vault, profile(ai)?)?))
}
struct Candidate {
    target: Arc<Status>,
    amend: bool,
    draft: String,
    answer: ai::Summary,
    arrived: bool,
}
#[derive(Default)]
pub(super) struct State {
    pub pull: Option<String>,
    pub pending: Option<repo_session::PendingMessage>,
    draft_notes: Vec<String>,
    draft_language: i18n::Language,
    job: Option<Cancel>,
    solving: bool,
    conflict: Option<conflict::Live>,
    inserted: Option<String>,
    candidate: Option<Candidate>,
    report: ReportView,
    generation: Option<generation::Live>,
}
impl State {
    pub fn active(&self) -> bool {
        self.job.is_some()
    }
}
fn may_insert(now: &str, at_request: &str, previous: Option<&str>, composing: bool) -> bool {
    !composing && now == at_request && (now.trim().is_empty() || Some(now) == previous)
}
impl Desktop {
    pub(super) fn cancel_ai(&mut self) {
        if let Some(c) = self.ai.job.take() {
            c.cancel()
        }
        self.ai.generation = None;
        self.ai.candidate = None;
        self.ai.inserted = None;
    }
    pub(super) fn invalidate_description(&mut self) {
        if !self.ai.solving {
            self.cancel_ai();
        }
        self.ai.candidate = None;
    }
    pub(super) fn recheck_message(&mut self) {
        self.recheck_generation();
        if self.ai.candidate.as_ref().is_some_and(|v| {
            v.amend != self.amend.is_some() || !v.target.same_commit_target(&self.status)
        }) {
            self.ai.candidate = None;
        }
    }
    pub(super) fn receive_message(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.ai.draft_notes.is_empty() && !self.draft.read(cx).is_composing() {
            let original = self.draft.read(cx).value().to_string();
            let updated = i18n::with_output(self.ai.draft_language, || {
                repo_session::append_resolutions(&original, &self.ai.draft_notes)
            });
            if updated != original {
                self.draft.update(cx, |d, c| d.set_value(updated, w, c));
            }
            self.ai.draft_notes.clear();
            self.ai.inserted = None;
        }
        if self.form.is_some() || self.busy || !self.status_current || self.page != Page::Files {
            return;
        }
        let Some(v) = self.ai.candidate.as_mut().filter(|v| v.arrived) else {
            return;
        };
        v.arrived = false;
        let field = self.draft.read(cx);
        let fill = may_insert(
            &field.value(),
            &v.draft,
            self.ai.inserted.as_deref(),
            field.is_composing(),
        );
        let msg = v.answer.message.clone();
        let count = |kind| {
            v.answer
                .report
                .iter()
                .filter(|d| d.coverage == kind)
                .count()
        };
        let skipped = count(ai::Coverage::Skipped);
        let listed = count(ai::Coverage::Listed);
        let summary = count(ai::Coverage::Summary);
        let partial = count(ai::Coverage::Partial);
        if fill {
            self.draft.update(cx, |d, c| d.set_value(msg.clone(), w, c));
            self.ai.inserted = Some(msg);
            self.info(if skipped + summary + partial + listed == 0 {
                i18n::ui().ai_review_message.into()
            } else {
                i18n::fmt!(ai_coverage_notice, skipped, listed, summary, partial)
            });
        } else {
            self.info(i18n::ui().ai_draft_preserved)
        }
    }
    fn show_candidate(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.ai.candidate.as_ref() else {
            return;
        };
        if self.busy || self.draft.read(cx).is_composing() {
            return;
        }
        let prompt = v.answer.message.clone();
        self.ai.report = ReportView::default();
        self.form = Some(Form {
            id: "ai-candidate",
            title: i18n::ui().this_replaces_your_commit_message.into(),
            prompt,
            fields: vec![],
            action: None,
        });
        cx.notify()
    }
    pub(super) fn adopt_message(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.recheck_message();
        if !self.status_current || self.draft.read(cx).is_composing() || self.busy {
            return;
        }
        let Some(v) = self.ai.candidate.as_ref() else {
            return self.fail(i18n::ui().this_suggestion_is_out_of_date);
        };
        let msg = v.answer.message.clone();
        self.draft.update(cx, |d, c| d.set_value(msg.clone(), w, c));
        self.ai.inserted = Some(msg);
        cx.notify()
    }
    pub(super) fn ai_draft_buttons(&self, cx: &mut Context<Self>) -> Div {
        let waiting = self.ai.generation.is_some();
        let enabled = waiting || self.can_commit() && (self.status_current || self.updating_index);
        let group = row()
            .gap(px(5.))
            .child(self.service_selector(Purpose::Description, cx));
        if self.ai_service(Purpose::Description).is_none() && !waiting {
            return group;
        }
        group
            .when(self.ai.candidate.is_some(), |r| {
                r.child(
                    button("ai-view", i18n::ui().view_result, false)
                        .h(px(23.))
                        .px(px(7.))
                        .on_click(cx.listener(|s, _, _, cx| s.show_candidate(cx))),
                )
            })
            .child(
                button(
                    "ai-generate",
                    if waiting {
                        i18n::ui().cancel_generation
                    } else {
                        i18n::ui().generate_with_ai
                    },
                    false,
                )
                .h(px(26.))
                .text_color(rgb(palette().link))
                .child(icon("sparkles", 14., palette().link))
                .px(px(7.))
                .when(!enabled, |b| b.opacity(0.45))
                .on_click(cx.listener(|s, _, _, cx| s.generate_message(false, cx))),
            )
    }
    pub(super) fn ai_conflict_buttons(&self, cx: &mut Context<Self>) -> Div {
        let mut group = row().gap(px(7.));
        if self.status.conflicts > 0 {
            group = group.child(self.service_selector(Purpose::Conflict, cx));
            if self.ai_service(Purpose::Conflict).is_none() {
                return group;
            }
            group = group.child(
                button("ai-solve", i18n::ui().resolve_with_ai, true)
                    .child(icon("sparkles", 14., palette().on_fill))
                    .on_click(cx.listener(|s, _, _, cx| s.run_conflict_task(true, cx))),
            );
        } else if self.status.operation.is_none() {
            group = group
                .child(
                    button("pull-resume", i18n::ui().restore_local_changes, true)
                        .on_click(cx.listener(|s, _, _, cx| s.run_conflict_task(false, cx))),
                )
                .child(
                    button("pull-keep", i18n::ui().keep_as_stash, false)
                        .on_click(cx.listener(|s, _, _, cx| s.ask_keep_backup(cx))),
                );
        }
        group
    }
    fn ask_keep_backup(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.form = Some(Form {
            id: "pull-keep",
            title: i18n::ui().keep_the_original_changes_as_a_stash.into(),
            prompt: format!(
                "{} {}",
                i18n::ui().keep_stash_description,
                i18n::ui().your_working_tree_and_index_will_stay
            ),
            action: None,
            fields: vec![],
        });
        cx.notify();
    }
    pub(super) fn keep_backup(&mut self, cx: &mut Context<Self>) {
        let (Some(repo), Some(id)) = (self.repo.clone(), self.ai.pull.clone()) else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        engine::worker(
            cx,
            move || repo.keep_pull_backup(&id),
            |s, r, cx| {
                s.busy = false;
                match r {
                    Ok(m) => s.info(m),
                    Err(e) => s.fail(e),
                }
                s.refresh(true, cx)
            },
        )
    }
    fn run_conflict_task(&mut self, solve: bool, cx: &mut Context<Self>) {
        if self.busy || self.form.is_some() || !self.status_current {
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if solve {
            return self.start_conflict(repo, cx);
        }
        self.cancel_ai();
        self.busy = true;
        let epoch = self.epoch.repo;
        engine::worker(
            cx,
            move || repo.resume_pull(),
            move |s, result, cx| {
                if s.epoch.repo != epoch {
                    return;
                }
                s.finish_resolution(result, false, cx);
            },
        )
    }
    fn finish_resolution(
        &mut self,
        result: anyhow::Result<String>,
        solve: bool,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.ai.solving = false;
        self.ai.conflict = None;
        self.browser.checked.clear();
        let hint = if self.ai.draft_notes.is_empty() {
            ""
        } else {
            i18n::ui().resolution_notes_were_added_to_the_commit
        };
        let (title, prompt) = match result {
            Ok(msg) => {
                self.info(i18n::ui().review_the_changes);
                (
                    if solve {
                        i18n::ui().conflict_resolution_results
                    } else {
                        i18n::ui().restore_local_changes
                    },
                    i18n::fmt!(check_the_diff_and_history_to_verify, msg, hint),
                )
            }
            Err(e) => {
                self.fail(format!("{e:#}"));
                (
                    i18n::ui().paused,
                    i18n::fmt!(check_your_files_and_index_stopping_ai, e, hint),
                )
            }
        };
        self.form = Some(Form {
            id: "about",
            title: title.into(),
            prompt,
            fields: vec![],
            action: None,
        });
        self.refresh(true, cx)
    }
}
#[cfg(test)]
mod tests {
    use super::may_insert;
    #[test]
    fn never_replace_manual_or_composing_draft() {
        assert!(may_insert("", "", None, false));
        assert!(may_insert("AI", "AI", Some("AI"), false));
        assert!(!may_insert("AI+", "AI", Some("AI"), false));
        assert!(!may_insert("手写", "手写", None, false));
        assert!(!may_insert("", "", None, true));
    }
}

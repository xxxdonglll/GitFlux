//! Async requests are scoped to the current desktop session. No persistent AI consent.
use super::*;
use ai_deepseek::{DeepSeek, Profile};
use native::{AiService, credentials::Vault};
mod services;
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
    progress: String,
    inserted: Option<String>,
    candidate: Option<Candidate>,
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
        self.ai.candidate = None;
        self.ai.inserted = None;
    }
    pub(super) fn recheck_message(&mut self) {
        if self.ai.candidate.as_ref().is_some_and(|v| {
            v.amend != self.amend.is_some() || !v.target.same_commit_target(&self.status)
        }) {
            self.ai.candidate = None;
        }
    }
    fn generate_message(&mut self, cx: &mut Context<Self>) {
        if self.ai.solving {
            return;
        }
        if let Some(job) = self.ai.job.take() {
            job.cancel();
            self.info(i18n::ui().ai_cancel_notice);
            cx.notify();
            return;
        }
        if self.busy || !self.can_commit() || !self.status_current || self.form.is_some() {
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let Some(service) = self.ai_service(Purpose::Description) else {
            return;
        };
        let amend = self.amend.is_some();
        let draft = self.draft.read(cx).value().to_string();
        let target = self.status.clone();
        let selection = self.prefs.ai.clone();
        let language = self.prefs.ai_language;
        let token = Cancel::default();
        let c = token.clone();
        self.ai.job = Some(token.clone());
        self.ai.candidate = None;
        self.info(i18n::ui().generating_a_message_from_your_changes);
        engine::worker(
            cx,
            move || {
                i18n::with_output(language, || {
                    let model = provider(service, &selection, &c)?;
                    let mut answer = repo.generate_message(&target, amend, model.as_ref(), &c)?;
                    answer.message = repo_session::preserve_resolutions(&answer.message, &draft);
                    Ok(Candidate {
                        target,
                        amend,
                        draft,
                        answer,
                        arrived: true,
                    })
                })
            },
            move |s, r, cx| {
                if token.cancelled() {
                    return;
                }
                s.ai.job = None;
                match r {
                    Ok(v)
                        if v.amend == s.amend.is_some()
                            && v.target.same_commit_target(&s.status)
                            && (!s.busy || s.options.saving) =>
                    {
                        s.ai.candidate = Some(v)
                    }
                    Ok(_) => s.fail(i18n::ui().ai_target_changed),
                    Err(e) => {
                        s.refresh_bindings(cx);
                        s.fail(e)
                    }
                }
                cx.notify()
            },
        );
        cx.notify();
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
        let omitted = v.answer.omitted.len();
        if fill {
            self.draft.update(cx, |d, c| d.set_value(msg.clone(), w, c));
            self.ai.inserted = Some(msg);
            self.info(if omitted == 0 {
                i18n::ui().ai_review_message.into()
            } else {
                i18n::fmt!(ai_files_excluded, omitted)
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
        let mut prompt = v.answer.message.clone();
        if !v.answer.omitted.is_empty() {
            prompt.push_str(&i18n::fmt!(
                ai_excluded_details,
                v.answer.omitted.len(),
                v.answer.omitted.join("\n")
            ));
        }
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
        let waiting = self.ai.active() && !self.ai.solving;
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
                .on_click(cx.listener(|s, _, _, cx| s.generate_message(cx))),
            )
    }
    pub(super) fn ai_conflict_buttons(&self, cx: &mut Context<Self>) -> Div {
        let mut group = row().gap(px(7.));
        if self.ai.solving {
            return group
                .child(ellipsis(self.ai.progress.clone()).max_w(px(245.)))
                .child(
                    button("ai-stop", i18n::ui().stop, false).on_click(cx.listener(
                        |s, _, _, cx| {
                            if let Some(job) = &s.ai.job {
                                job.cancel()
                            }
                            s.ai.progress = i18n::ui().stopping.into();
                            cx.notify();
                        },
                    )),
                );
        }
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
        let id = self.ai.pull.clone();
        let target = self.status.clone();
        let service = self.ai_service(Purpose::Conflict);
        self.cancel_ai();
        self.busy = true;
        self.ai.solving = solve;
        self.ai.progress = i18n::ui().checking_conflicts.into();
        let c = Cancel::default();
        self.ai.job = Some(c.clone());
        let (tx, rx) = async_channel::unbounded::<String>();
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
        let selection = self.prefs.ai.clone();
        let language = self.prefs.ai_language;
        let epoch = self.epoch.repo;
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let _ = this.update(cx, |s, cx| {
                    if s.epoch.repo == epoch && s.ai.solving {
                        s.ai.progress = msg;
                        cx.notify()
                    }
                });
            }
        })
        .detach();
        engine::worker(
            cx,
            move || {
                i18n::with_output(language, || {
                    if solve {
                        let model = provider(
                            service
                                .ok_or_else(|| anyhow::anyhow!(i18n::ui().configure_ai_first))?,
                            &selection,
                            &c,
                        )?;
                        Ok(repo.solve_conflicts(
                            &target,
                            id.as_deref(),
                            model.as_ref(),
                            &c,
                            |s| {
                                let _ = tx.try_send(s);
                            },
                            &checks,
                        ))
                    } else {
                        Ok(repo_session::ConflictReport {
                            result: repo.resume_pull(),
                            draft: vec![],
                        })
                    }
                })
            },
            move |s, out, cx| {
                if s.epoch.repo != epoch {
                    return;
                }
                s.busy = false;
                s.ai.job = None;
                s.ai.solving = false;
                s.browser.checked.clear();
                let result = out.and_then(|report| {
                    s.ai.draft_language = language;
                    s.ai.draft_notes.extend(report.draft);
                    report.result
                });
                let hint = if s.ai.draft_notes.is_empty() {
                    ""
                } else {
                    i18n::ui().resolution_notes_were_added_to_the_commit
                };
                match result {
                    Ok(msg) => {
                        s.info(i18n::ui().review_the_changes);
                        s.form = Some(Form {
                            id: "about",
                            title: if solve {
                                i18n::ui().conflict_resolution_results
                            } else {
                                i18n::ui().restore_local_changes
                            }
                            .into(),
                            prompt: i18n::fmt!(check_the_diff_and_history_to_verify, msg, hint),
                            fields: vec![],
                            action: None,
                        });
                    }
                    Err(e) => {
                        if solve {
                            s.refresh_bindings(cx);
                        }
                        s.fail(format!("{e:#}"));
                        s.form = Some(Form {
                            id: "about",
                            title: i18n::ui().paused.into(),
                            prompt: i18n::fmt!(check_your_files_and_index_stopping_ai, e, hint),
                            fields: vec![],
                            action: None,
                        })
                    }
                }
                s.refresh(true, cx)
            },
        );
        cx.notify()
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

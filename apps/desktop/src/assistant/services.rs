use super::*;
use native::AiService;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    Description,
    Conflict,
}

#[derive(Default)]
pub(crate) struct Bindings {
    probe: Cancel,
    loading: bool,
    services: Vec<AiService>,
}

fn bound_services(
    ai: &native::AiPreferences,
    key: bool,
    accounts: &[ai_chatgpt::Account],
) -> Vec<AiService> {
    let mut services = vec![];
    if key {
        services.push(AiService::DeepSeek);
    }
    if let Some(chat) = &ai.chatgpt
        && accounts
            .iter()
            .any(|a| a.id == chat.account && a.signed_in && a.enabled)
        && chat
            .choices
            .get(&chat.account)
            .is_some_and(|choice| !choice.model.is_empty())
    {
        services.push(AiService::ChatGpt);
    }
    services
}

impl Purpose {
    fn selected(self, ai: &native::AiPreferences, services: &[AiService]) -> Option<AiService> {
        let last = match self {
            Self::Description => ai.description_service,
            Self::Conflict => ai.conflict_service,
        };
        last.or_else(|| ai.subscription().map(|_| AiService::ChatGpt))
            .filter(|selected| services.contains(selected))
            .or_else(|| services.first().copied())
    }
}

impl Desktop {
    pub(crate) fn refresh_bindings(&mut self, cx: &mut Context<Self>) {
        let token = engine::next(&mut self.bindings.probe);
        self.bindings.loading = true;
        self.bindings.services.clear();
        let ai = self.prefs.ai.clone();
        let stop = token.clone();
        engine::worker(
            cx,
            move || {
                let key = native::credentials::read().is_ok_and(|k| k.is_some());
                let accounts = if ai.chatgpt.is_some() {
                    ai_chatgpt::accounts(&|| stop.cancelled()).unwrap_or_default()
                } else {
                    vec![]
                };
                Ok(bound_services(&ai, key, &accounts))
            },
            move |s, result, _| {
                if !token.cancelled() {
                    s.bindings.services = result.unwrap_or_default();
                    s.bindings.loading = false;
                }
            },
        );
    }

    pub(super) fn bound(&self, service: AiService) -> bool {
        self.bindings.services.contains(&service)
    }
    fn choices_for(&self, purpose: Purpose) -> &[AiService] {
        match purpose {
            Purpose::Description => &self.bindings.services,
            Purpose::Conflict => &[AiService::DeepSeek, AiService::ChatGpt],
        }
    }
    pub(crate) fn ai_service(&self, purpose: Purpose) -> Option<AiService> {
        let ai = &self.prefs.ai;
        if purpose == Purpose::Conflict {
            if let Some(s) = ai.conflict_service {
                return Some(s);
            }
            if ai.codex_trust.is_some() && ai.dsh_trust.is_none() {
                return Some(AiService::ChatGpt);
            }
            if ai.dsh_trust.is_some() && ai.codex_trust.is_none() {
                return Some(AiService::DeepSeek);
            }
        }
        purpose
            .selected(ai, &self.bindings.services)
            .or_else(|| purpose.selected(ai, self.choices_for(purpose)))
    }

    pub(crate) fn ai_choices(&self, purpose: Purpose) -> Vec<(&'static str, SharedString)> {
        self.choices_for(purpose)
            .iter()
            .map(|s| ("ai-service", s.label().into()))
            .collect()
    }

    pub(crate) fn select_ai(&mut self, purpose: Purpose, i: usize) {
        if self.ai.active() || self.busy {
            return;
        }
        let Some(&service) = self.choices_for(purpose).get(i) else {
            return;
        };
        let choice = match purpose {
            Purpose::Description => &mut self.prefs.ai.description_service,
            Purpose::Conflict => &mut self.prefs.ai.conflict_service,
        };
        if *choice != Some(service) {
            *choice = Some(service);
            if purpose == Purpose::Description {
                self.invalidate_description()
            }
            self.save_session();
        }
    }

    pub(super) fn service_selector(&self, purpose: Purpose, cx: &mut Context<Self>) -> Div {
        let id = if purpose == Purpose::Description {
            "description-service"
        } else {
            "conflict-service"
        };
        let group = row().flex_shrink_0().text_size(px(12.));
        if self.bindings.loading {
            return group
                .text_color(rgb(palette().muted))
                .child(i18n::ui().loading_ai);
        }
        let Some(service) = self.ai_service(purpose) else {
            return group.child(
                button(id, i18n::ui().set_up_ai, false)
                    .h(px(26.))
                    .px(px(8.))
                    .on_click(cx.listener(|s, _, w, cx| {
                        if !s.busy && s.form.is_none() {
                            s.open_options(w, cx);
                            s.options.tab = ::settings::Page::Ai;
                            s.enter_ai_panel(w, cx);
                            cx.notify();
                        }
                    })),
            );
        };
        if self.choices_for(purpose).len() == 1 || self.ai.active() {
            return group
                .text_color(rgb(palette().muted))
                .child(service.label());
        }
        let anchor = std::rc::Rc::new(std::cell::Cell::new(None));
        let position = anchor.clone();
        group
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(button) = bounds.first() {
                    position.set(Some(button.bottom_left() + point(px(0.), px(4.))));
                }
            })
            .child(
                button(id, service.label(), false)
                    .h(px(26.))
                    .px(px(7.))
                    .child(icon("chevron-down", 12., palette().muted))
                    .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                        s.popup(
                            context_menu::Target::Ai(purpose),
                            anchor.get().unwrap_or_else(|| e.position()),
                            cx,
                        )
                    })),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{AiService, Purpose, bound_services, native};
    #[test]
    fn service_choices_require_credentials_and_remember_each_task() {
        let mut ai = native::AiPreferences::default();
        assert!(bound_services(&ai, false, &[]).is_empty());
        let mut accounts = [ai_chatgpt::Account {
            id: "a".into(),
            label: "a".into(),
            signed_in: true,
            enabled: true,
        }];
        ai.chatgpt = Some(native::ChatPreferences {
            account: "a".into(),
            ..Default::default()
        });
        assert_eq!(bound_services(&ai, true, &accounts), [AiService::DeepSeek]);
        ai.chatgpt.as_mut().unwrap().choices.insert(
            "a".into(),
            native::ModelChoice {
                model: "m".into(),
                ..Default::default()
            },
        );
        ai.description_service = Some(AiService::DeepSeek);
        ai.conflict_service = Some(AiService::ChatGpt);
        let services = bound_services(&ai, true, &accounts);
        assert_eq!(services.len(), 2);
        assert_eq!(
            Purpose::Conflict.selected(&ai, &services),
            Some(AiService::ChatGpt)
        );
        assert_eq!(
            Purpose::Description.selected(&ai, &services),
            Some(AiService::DeepSeek)
        );
        assert_eq!(bound_services(&ai, false, &accounts), [AiService::ChatGpt]);
        accounts[0].signed_in = false;
        assert_eq!(
            Purpose::Conflict.selected(&ai, &bound_services(&ai, true, &accounts)),
            Some(AiService::DeepSeek)
        );
        assert_eq!(
            Purpose::Conflict.selected(&ai, &bound_services(&ai, false, &accounts)),
            None
        );
    }
}

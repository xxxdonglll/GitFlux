use super::*;
mod agent;
mod subscription;
use ai_core::{Access, EntitlementProvider, ModelInfo, Secret};
use ai_deepseek::{DeepSeek, Profile};
use gpui_kit::component::{
    IndexPath,
    select::{Select, SelectEvent, SelectItem, SelectState},
};

#[derive(Clone)]
struct Choice(String, String);

impl SelectItem for Choice {
    type Value = String;
    fn title(&self) -> SharedString {
        self.1.clone().into()
    }
    fn value(&self) -> &Self::Value {
        &self.0
    }
}

type Picker = SelectState<Vec<Choice>>;
pub(super) struct Selectors {
    pub(super) agent: agent::PanelState,
    model: Entity<Picker>,
    effort: Entity<Picker>,
    triggers: [FocusHandle; 3],
    current: String,
    pub(super) draft: native::AiPreferences,
    account: Entity<Picker>,
    accounts: Vec<ai_chatgpt::Account>,
    initialized: bool,
    models: Vec<ModelInfo>,
    access: Option<Access>,
}

// Display the exact ID that the selected model exposes, in every UI language.
fn effort_choices(model: &ModelInfo) -> Vec<Choice> {
    model
        .efforts
        .iter()
        .map(|&id| Choice(id.into(), id.into()))
        .collect()
}

fn selector(label: &'static str, id: &'static str, picker: &Entity<Picker>) -> Div {
    row()
        .gap(px(7.))
        .child(div().w(px(88.)).child(label))
        .child(
            flex().child(
                Select::new(picker)
                    .id(id)
                    .accessibility_label(label)
                    .placeholder(i18n::ui().select_again)
                    .w_full(),
            ),
        )
}
impl Selectors {
    pub(super) fn new(
        ai: &native::AiPreferences,
        key: &Entity<InputState>,
        w: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        let models = if ai.subscription().is_some() {
            vec![]
        } else {
            Profile::models()
        };
        let selected = ai.model.as_deref().unwrap_or(Profile::default().model());
        let current = models.iter().find(|m| m.id == selected);
        let level = assistant::profile(ai).ok().map(Profile::effort);
        let mut picker = |items: Vec<Choice>, value: Option<&str>| {
            let index = items
                .iter()
                .position(|item| Some(item.0.as_str()) == value)
                .map(|i| IndexPath::default().row(i));
            cx.new(|cx| SelectState::new(items, index, w, cx))
        };
        let model = picker(
            models
                .iter()
                .map(|m| Choice(m.id.clone(), m.name.clone()))
                .collect(),
            Some(selected),
        );
        let effort = picker(current.map(effort_choices).unwrap_or_default(), level);
        let account = picker(vec![], None);
        cx.subscribe_in(
            &account,
            w,
            |s, _, event: &SelectEvent<Vec<Choice>>, w, cx| {
                if let SelectEvent::Confirm(Some(id)) = event {
                    s.pick_chat_account(id, w, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &model,
            w,
            |s, _, event: &SelectEvent<Vec<Choice>>, w, cx| {
                let SelectEvent::Confirm(Some(id)) = event else {
                    return;
                };
                if let Some(pickers) = &mut s.options.selectors
                    && pickers.current != *id
                {
                    pickers.refresh_efforts(id, w, cx);
                    s.connection_choice_changed(cx);
                }
            },
        )
        .detach();
        cx.subscribe(&effort, |s, _, _: &SelectEvent<Vec<Choice>>, cx| {
            s.connection_choice_changed(cx);
        })
        .detach();
        cx.subscribe_in(key, w, |s, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::Change) {
                s.forget_model_access(w, cx);
            }
        })
        .detach();
        Self {
            agent: Default::default(),
            triggers: [
                model.focus_handle(cx),
                effort.focus_handle(cx),
                account.focus_handle(cx),
            ],
            draft: ai.clone(),
            account,
            accounts: vec![],
            initialized: false,
            model,
            effort,
            current: current.map_or_else(String::new, |m| m.id.clone()),
            models,
            access: None,
        }
    }

    fn refresh_efforts(&mut self, id: &str, w: &mut Window, cx: &mut Context<Desktop>) {
        let Some(info) = self
            .access
            .as_ref()
            .and_then(|a| a.models.iter().find(|m| m.id == id))
            .or_else(|| self.models.iter().find(|m| m.id == id))
        else {
            return;
        };
        let previous = self.effort.read(cx).selected_value().map(String::as_str);
        let selected = info.selected_effort(&self.current, previous);
        let choices = effort_choices(info);
        let index = choices
            .iter()
            .position(|c| Some(c.0.as_str()) == selected)
            .map(|i| IndexPath::default().row(i));
        self.current = info.id.clone();
        self.effort.update(cx, |picker, cx| {
            picker.set_items(choices, w, cx);
            picker.set_selected_index(index, w, cx);
        });
    }

    pub(super) fn validate(&self, cx: &App) -> Result<()> {
        if self.chat() && !self.models.is_empty() {
            let model = self
                .models
                .iter()
                .find(|m| m.id == self.current)
                .ok_or_else(|| anyhow!(i18n::ui().reselect_a_chatgpt_model))?;
            anyhow::ensure!(
                self.effort
                    .read(cx)
                    .selected_value()
                    .is_some_and(|s| model.efforts.contains(&s.as_str())),
                i18n::ui().reselect_reasoning_effort
            );
        }
        if self.chat() && self.models.is_empty() {
            // Agent-only setup does not require a GitFlux subscription.
            return Ok(());
        }
        if let Some(access) = &self.access {
            let effort = self
                .effort
                .read(cx)
                .selected_value()
                .ok_or_else(|| anyhow!(i18n::ui().reselect_reasoning_effort_in_ai_settings))?;
            access.check_selection(&self.current, effort)?;
        }
        Ok(())
    }
}

impl Desktop {
    fn connection_choice_changed(&mut self, cx: &mut Context<Self>) {
        if self.options.checking {
            self.stop_key_test();
        }
        self.options.feedback.clear();
        if self
            .options
            .selectors
            .as_ref()
            .is_some_and(|p| p.agent.should_recheck())
        {
            self.detect_agent(cx);
        }
        cx.notify();
    }

    fn forget_model_access(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(pickers) = &mut self.options.selectors
            && pickers.access.take().is_some()
        {
            pickers.refresh_efforts(&pickers.current.clone(), w, cx);
        }
        self.connection_choice_changed(cx);
    }

    pub(super) fn ai_selection(&self, cx: &App) -> native::AiPreferences {
        let Some(p) = &self.options.selectors else {
            return self.prefs.ai.clone();
        };
        let mut selection = p.draft.clone();
        let model = p.model.read(cx).selected_value().cloned();
        let effort = p.effort.read(cx).selected_value().cloned();
        if p.chat() {
            if let (Some(chat), Some(model), Some(effort)) = (&mut selection.chatgpt, model, effort)
            {
                chat.choices
                    .insert(chat.account.clone(), native::ModelChoice { model, effort });
            }
        } else {
            selection.model = model.or(selection.model);
            selection.reasoning_effort = effort.or(selection.reasoning_effort);
        }
        selection
    }

    pub(crate) fn ai_picker_keys(
        &self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let pickers = self.options.selectors.as_ref()?;
        let form = self
            .form
            .as_ref()
            .filter(|f| f.id == "settings" && self.options.tab == Panel::Ai)?;
        if key.modifiers.control {
            return None;
        }
        let mut controls = vec![
            pickers.model.focus_handle(cx),
            pickers.effort.focus_handle(cx),
        ];
        if pickers.chat() {
            controls.push(pickers.account.focus_handle(cx));
        }
        if key.key == "tab" {
            let mut handles = vec![];
            if !pickers.chat() && !self.options.remove_key && !self.options.checking {
                handles.push(form.fields[ApiKey as usize].focus_handle(cx));
            }
            handles.extend(controls);
            if let Some(p) = &self.options.languages {
                handles.push(p.output.focus_handle(cx));
            }
            let current = handles.iter().position(|h| h.is_focused(w));
            let i = match (current, key.modifiers.shift) {
                (Some(i), true) => (i + handles.len() - 1) % handles.len(),
                (Some(i), false) => (i + 1) % handles.len(),
                (None, true) => handles.len() - 1,
                _ => 0,
            };
            handles[i].focus(w, cx);
            return Some(true);
        }
        // When open, GPUI Kit hands focus to the popover list. Let it consume Esc/Enter.
        let index = controls.iter().position(|h| h.is_focused(w))?;
        if key.key == "enter" || (key.key == "escape" && !pickers.triggers[index].is_focused(w)) {
            return Some(false);
        }
        None
    }
    pub(crate) fn stop_key_test(&mut self) {
        self.options.key_test.cancel();
        self.options.checking = false;
    }
    pub(super) fn probe_connection(&mut self, cx: &mut Context<Self>) {
        let token = self.options.key_test.clone();
        engine::worker(
            cx,
            || native::credentials::read().map(|key| key.is_some()),
            move |s, res, cx| {
                if token.cancelled() {
                    return;
                }
                match res {
                    Ok(bound) => s.options.bound = bound,
                    Err(e) => s.options.feedback = e.to_string(),
                }
                cx.notify();
            },
        )
    }
    // None leaves the vault untouched. Some(None) is an explicit removal on Save.
    pub(super) fn connection_change(
        &self,
        form: &Form,
        cx: &Context<Self>,
    ) -> Result<Option<Option<Secret>>> {
        if self.options.remove_key {
            return Ok(Some(None));
        }
        let input = form.fields[ApiKey as usize].read(cx);
        if input.text().len() == 0 {
            return Ok(None);
        }
        Secret::new(input.text().to_string()).map(|key| Some(Some(key)))
    }
    fn test_connection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.options.checking {
            self.stop_key_test();
            self.options.feedback = i18n::ui().connection_test_stopped.into();
            cx.notify();
            return;
        }
        let Some(f) = self.form.as_ref().filter(|f| f.id == "settings") else {
            return;
        };
        if self.options.remove_key || f.fields[ApiKey as usize].read(cx).is_composing() {
            return;
        }
        let profile = match assistant::profile(&self.ai_selection(cx)) {
            Ok(p) => p,
            Err(e) => {
                self.options.feedback = e.to_string();
                cx.notify();
                return;
            }
        };
        let pending = match self.connection_change(f, cx) {
            Ok(v) => v.flatten(),
            Err(e) => {
                self.options.feedback = e.to_string();
                cx.notify();
                return;
            }
        };
        self.options.feedback = i18n::ui().checking_models.into();
        self.options.checking = true;
        let token = engine::next(&mut self.options.key_test);
        let c = token.clone();
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = executor
                .spawn(async move {
                    let provider = match pending {
                        Some(key) => DeepSeek::new(key, profile),
                        None => DeepSeek::connect(&native::credentials::Vault, profile)?,
                    };
                    provider.access(&|| c.cancelled())
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if token.cancelled() {
                    return;
                }
                s.options.checking = false;
                let Some(pickers) = &mut s.options.selectors else {
                    return;
                };
                let checked = result.and_then(|access| {
                    pickers.access = Some(access);
                    pickers.refresh_efforts(profile.model(), w, cx);
                    pickers.validate(cx)
                });
                s.options.feedback = match checked {
                    Ok(()) => i18n::fmt!(connection_test_result, profile.model()),
                    Err(e) => e.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn connection_panel(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let o = &self.options;
        let pickers = o.selectors.as_ref().expect("settings selectors");
        let chat = pickers.chat();
        let status = row()
            .gap(px(6.))
            .child(div().w(px(89.)).child(i18n::ui().provider))
            .child(
                ui_kit::choice("provider-deepseek", "DeepSeek", !chat)
                    .on_click(cx.listener(|s, _, w, cx| s.set_subscription(false, w, cx))),
            )
            .child(
                ui_kit::choice("provider-chatgpt", i18n::ui().chatgpt_subscription, chat)
                    .on_click(cx.listener(|s, _, w, cx| s.set_subscription(true, w, cx))),
            );
        if chat {
            return self.subscription_panel(status, pickers, cx);
        }
        let input = form.fields[ApiKey as usize].clone();
        let state = if o.remove_key {
            i18n::ui().remove_on_save
        } else if o.bound {
            i18n::ui().connected
        } else {
            i18n::ui().disconnected
        };
        let status = status
            .child(div().text_color(rgb(palette().link)).child(state))
            .child(
                div()
                    .text_color(rgb(palette().muted))
                    .child(i18n::ui().choose_per_task),
            );
        let key = row()
            .gap(px(7.))
            .child(div().w(px(88.)).child("API Key"))
            .child(flex().child(Input::new(&input).disabled(o.remove_key || o.checking)));
        let test = button(
            "test-deepseek",
            if o.checking {
                i18n::ui().stop_test
            } else {
                i18n::ui().test_connection
            },
            false,
        )
        .when(o.remove_key, |d| d.opacity(0.45))
        .on_click(cx.listener(|s, _, w, cx| s.test_connection(w, cx)));
        let remove = button(
            "remove-deepseek",
            if o.remove_key {
                i18n::ui().keep_key
            } else {
                i18n::ui().remove_key
            },
            false,
        )
        .on_click(cx.listener(|s, _, w, cx| {
            s.options.remove_key = !s.options.remove_key;
            s.forget_model_access(w, cx);
        }));
        let hint = |msg: &'static str| div().text_color(rgb(palette().muted)).child(msg);
        col()
            .gap(px(9.))
            .child(status)
            .child(key)
            .child(selector(i18n::ui().model, "deepseek-model", &pickers.model))
            .child(selector(
                i18n::ui().reasoning,
                "deepseek-effort",
                &pickers.effort,
            ))
            .child(
                row()
                    .gap(px(8.))
                    .child(test)
                    .when(o.bound, |line| line.child(remove)),
            )
            .when(!o.feedback.is_empty(), |d| d.child(o.feedback.clone()))
            .child(self.agent_panel(pickers, cx))
            .child(hint(i18n::ui().deepseek_credentials_hint))
            .child(hint(i18n::ui().deepseek_privacy))
    }
}

#[cfg(test)]
mod tests {
    use super::{ModelInfo, Profile, SelectItem, effort_choices};
    #[test]
    fn reasoning_choices_keep_the_exact_provider_labels_and_order() {
        let deepseek = Profile::models();
        for model in &deepseek {
            let items = effort_choices(model);
            assert_eq!(
                items.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(),
                ["none", "low", "high", "max"]
            );
            assert_eq!(items[2].0, "high");
        }
        let other = ModelInfo {
            id: "example".into(),
            name: "Example".into(),
            efforts: vec!["low", "medium", "high", "xhigh", "max"],
            default_effort: "medium",
        };
        for levels in [
            other.efforts.clone(),
            vec![ai_chatgpt::DEFAULT, "minimal", "high"],
            vec!["xhigh", "high", "none"],
        ] {
            let model = ModelInfo {
                id: "chatgpt".into(),
                name: "ChatGPT".into(),
                default_effort: levels[0],
                efforts: levels,
            };
            let items = effort_choices(&model);
            assert_eq!(items.len(), model.efforts.len());
            for (item, &id) in items.iter().zip(&model.efforts) {
                assert_eq!(item.value(), id);
                assert_eq!(item.title().as_str(), id);
            }
        }
        assert_eq!(
            other.selected_effort("deepseek-flash", Some("high")),
            Some("medium")
        );
        assert_eq!(other.selected_effort("example", Some("high")), Some("high"));
    }
}

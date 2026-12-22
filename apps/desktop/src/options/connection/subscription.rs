use super::*;
use ai_chatgpt::{Account, ChatGpt};

enum Action {
    Local,
    Load,
    Login { add: bool },
    Logout,
}
struct ResultView {
    accounts: Vec<Account>,
    id: String,
    models: Result<Vec<ModelInfo>>,
    welcome: bool,
    message: String,
}

fn load(
    action: Action,
    mut id: String,
    open: impl FnOnce(String) -> Result<()>,
    stop: &ai_core::Stop<'_>,
) -> Result<ResultView> {
    let mut welcome = false;
    let mut message = String::new();
    let offline = matches!(action, Action::Local);
    match action {
        Action::Load | Action::Local => {}
        Action::Login { add } => {
            let (account, first) =
                ai_chatgpt::login((!add && !id.is_empty()).then_some(id.as_str()), open, stop)?;
            welcome = first;
            id = account.id;
        }
        Action::Logout => {
            message = if ai_chatgpt::logout(&id, stop)? {
                i18n::ui().signed_out_of_chatgpt_in_git
            } else {
                i18n::ui().signout_local_only
            }
            .into();
        }
    }
    let mut accounts = ai_chatgpt::accounts(stop)?;
    if id.is_empty()
        && let Some(first) = accounts.first()
    {
        id = first.id.clone()
    }
    let account = accounts.iter().find(|a| a.id == id);
    let models = if offline {
        Ok(Vec::new())
    } else if account.is_some_and(|a| a.enabled) {
        ChatGpt::connect(&id, Default::default(), stop)
            .and_then(|g| g.access(stop))
            .map(|a| a.models)
    } else {
        if account.is_some_and(|a| a.signed_in) {
            message = i18n::ui().plan_reauthorization_required.into();
        }
        Ok(Vec::new())
    };
    // A failed refresh may have invalidated the session in the vault.
    if models.is_err() {
        accounts = ai_chatgpt::accounts(stop)?;
    }
    Ok(ResultView {
        accounts,
        id,
        models,
        welcome,
        message,
    })
}

fn set_items(
    p: &Entity<Picker>,
    items: Vec<Choice>,
    value: &str,
    w: &mut Window,
    cx: &mut Context<Desktop>,
) {
    let index = items
        .iter()
        .position(|item| item.0 == value)
        .map(|i| IndexPath::default().row(i));
    p.update(cx, |state, cx| {
        state.set_items(items, w, cx);
        state.set_selected_index(index, w, cx);
    });
}

impl Selectors {
    pub(super) fn chat(&self) -> bool {
        self.draft.subscription().is_some()
    }
    fn selected_account(&self) -> Option<&Account> {
        let chat = self.draft.subscription()?;
        self.accounts.iter().find(|a| a.id == chat.account)
    }
    fn reset_models(&mut self, models: Vec<ModelInfo>, w: &mut Window, cx: &mut Context<Desktop>) {
        self.access = None;
        self.models = models;
        let (id, level) = if let Some(chat) = self.draft.subscription() {
            if let Some(choice) = chat.choices.get(&chat.account) {
                (choice.model.as_str(), Some(choice.effort.as_str()))
            } else {
                (self.models.first().map_or("", |m| m.id.as_str()), None)
            }
        } else {
            (
                self.draft.model.as_deref().unwrap_or(Profile::FLASH),
                assistant::profile(&self.draft).ok().map(Profile::effort),
            )
        };
        let info = self.models.iter().find(|m| m.id == id);
        self.current = info.map_or_else(String::new, |m| m.id.clone());
        let items = self
            .models
            .iter()
            .map(|m| Choice(m.id.clone(), m.name.clone()))
            .collect();
        set_items(&self.model, items, id, w, cx);
        let effort = info
            .and_then(|m| m.selected_effort(id, level))
            .unwrap_or("");
        set_items(
            &self.effort,
            info.map(effort_choices).unwrap_or_default(),
            effort,
            w,
            cx,
        );
    }
}

impl Desktop {
    pub(crate) fn enter_ai_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.options.tab == Panel::Ai {
            self.detect_agent(cx);
        }
        if self.options.tab == Panel::Ai
            && self
                .options
                .selectors
                .as_ref()
                .is_some_and(|s| s.chat() && !s.initialized)
        {
            self.chat_task(Action::Local, w, cx);
        }
    }
    pub(super) fn set_subscription(&mut self, on: bool, w: &mut Window, cx: &mut Context<Self>) {
        let mut draft = self.ai_selection(cx);
        if draft.subscription().is_some() == on {
            return;
        }
        self.stop_key_test();
        self.options.feedback.clear();
        self.options.error.clear();
        draft.chatgpt.get_or_insert_default().active = on;
        if let Some(s) = &mut self.options.selectors {
            s.draft = draft;
            if on {
                s.reset_models(vec![], w, cx);
                self.chat_task(Action::Local, w, cx)
            } else {
                s.reset_models(Profile::models(), w, cx)
            }
        }
        self.detect_agent(cx);
        self.focus.focus(w, cx);
        cx.notify();
    }
    pub(super) fn pick_chat_account(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let mut draft = self.ai_selection(cx);
        if let Some(chat) = draft.chatgpt.as_mut()
            && chat.active
            && chat.account != id
        {
            chat.account = id.to_owned();
            if let Some(s) = &mut self.options.selectors {
                s.draft = draft;
                s.reset_models(vec![], w, cx);
            }
            self.detect_agent(cx);
            self.chat_task(Action::Load, w, cx);
        }
    }
    fn chat_task(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if !matches!(action, Action::Local | Action::Load) {
            self.cancel_ai()
        }
        let Some(p) = &mut self.options.selectors else {
            return;
        };
        let Some(chat) = p.draft.subscription() else {
            return;
        };
        let id = chat.account.clone();
        p.initialized = true;
        self.options.error.clear();
        self.options.feedback = match action {
            Action::Login { .. } => i18n::ui().complete_browser_signin,
            Action::Logout => i18n::ui().signing_out_of_chatgpt,
            Action::Local | Action::Load => i18n::ui().loading_chatgpt_accounts_and_models,
        }
        .into();
        self.options.checking = true;
        let token = engine::next(&mut self.options.key_test);
        let c = token.clone();
        let (tx, rx) = async_channel::bounded::<String>(1);
        let browser = token.clone();
        cx.spawn(async move |_, cx| {
            if let Ok(url) = rx.recv().await
                && !browser.cancelled()
            {
                cx.update(|app| app.open_url(&url));
            }
        })
        .detach();
        let executor = cx.background_executor().clone();
        cx.spawn_in(w, async move |this, cx| {
            let result = executor
                .spawn(async move {
                    let open = move |url| {
                        tx.send_blocking(url)
                            .map_err(|_| anyhow!(i18n::ui().cannot_open_browser))
                    };
                    load(action, id, open, &|| c.cancelled())
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if token.cancelled() {
                    return;
                }
                s.refresh_bindings(cx);
                s.options.checking = false;
                match result {
                    Ok(view) => s.show_chat_result(view, w, cx),
                    Err(e) => s.options.feedback = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn show_chat_result(&mut self, view: ResultView, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.options.selectors else {
            return;
        };
        let Some(chat) = &mut p.draft.chatgpt else {
            return;
        };
        chat.account = view.id;
        p.accounts = view.accounts;
        let items = p
            .accounts
            .iter()
            .map(|a| Choice(a.id.clone(), a.label.clone()))
            .collect();
        set_items(&p.account, items, &chat.account, w, cx);
        self.options.feedback = match view.models {
            Ok(models) => {
                p.reset_models(models, w, cx);
                if p.models.is_empty() {
                    view.message
                } else if p.current.is_empty() || p.effort.read(cx).selected_value().is_none() {
                    i18n::ui().saved_model_unavailable.into()
                } else {
                    i18n::fmt!(available_models, p.models.len())
                }
            }
            Err(e) => {
                p.reset_models(vec![], w, cx);
                e.to_string()
            }
        };
        if view.welcome {
            drop(w.prompt(
                PromptLevel::Info,
                i18n::ui().chatgpt_plan_enabled,
                Some(i18n::ui().chatgpt_usage_hint),
                &[i18n::ui().got_it],
                cx,
            ));
        }
    }
    pub(super) fn subscription_panel(
        &self,
        status: Div,
        p: &Selectors,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = p.selected_account();
        let connected = current.is_some_and(|a| a.enabled);
        let signed = current.is_some_and(|a| a.signed_in);
        let busy = self.options.checking;
        let mut actions = row().gap(px(7.));
        if busy {
            actions = actions.child(button("chat-stop", i18n::ui().cancel, false).on_click(
                cx.listener(|s, _, _, cx| {
                    s.stop_key_test();
                    s.options.feedback = i18n::ui().stopped_waiting.into();
                    cx.notify();
                }),
            ));
        } else {
            if !connected {
                let add = current.is_none();
                actions = actions.child(
                    button(
                        "chat-login",
                        if signed {
                            i18n::ui().authorize_again
                        } else {
                            i18n::ui().continue_with_chatgpt
                        },
                        true,
                    )
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.chat_task(Action::Login { add }, w, cx)),
                    ),
                );
            }
            if connected {
                actions = actions.child(
                    button("chat-models", i18n::ui().refresh_models, false).on_click(cx.listener(
                        |s, _, w, cx| {
                            let draft = s.ai_selection(cx);
                            if let Some(p) = s.options.selectors.as_mut() {
                                p.draft = draft;
                            }
                            s.chat_task(Action::Load, w, cx)
                        },
                    )),
                );
            }
            if current.is_some() {
                actions =
                    actions.child(button("chat-add", i18n::ui().add_account, false).on_click(
                        cx.listener(|s, _, w, cx| s.chat_task(Action::Login { add: true }, w, cx)),
                    ));
            }
            if signed {
                actions = actions.child(
                    button("chat-logout", i18n::ui().sign_out, false)
                        .on_click(cx.listener(|s, _, w, cx| s.chat_task(Action::Logout, w, cx))),
                );
            }
        }
        let hint = |text: &'static str| div().text_color(rgb(palette().muted)).child(text);
        let mut panel = col().gap(px(9.)).child(status);
        if !p.accounts.is_empty() {
            panel = panel.child(selector(i18n::ui().account, "chat-account", &p.account));
        }
        if connected {
            panel = panel.child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(rgb(palette().link))
                            .child(i18n::ui().use_chatgpt_plan),
                    )
                    .child(
                        button("chat-usage", i18n::ui().manage_usage, false).on_click(cx.listener(
                            |_, _, _, cx| cx.open_url("https://chatgpt.com/settings/usage"),
                        )),
                    ),
            );
        } else {
            panel = panel.child(hint(i18n::ui().chatgpt_credentials_hint));
        }
        if !p.models.is_empty() {
            panel = panel
                .child(selector(i18n::ui().model, "chat-model", &p.model))
                .child(selector(i18n::ui().reasoning, "chat-effort", &p.effort));
        }
        panel
            .child(actions)
            .when(!self.options.feedback.is_empty(), |d| {
                d.child(self.options.feedback.clone())
            })
            .child(self.agent_panel(p, cx))
            .child(hint(i18n::ui().chatgpt_privacy))
    }
}

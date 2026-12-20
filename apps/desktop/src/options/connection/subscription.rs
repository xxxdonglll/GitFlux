use super::*;
use ai_chatgpt::{Account, ChatGpt};

enum Action {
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
    match action {
        Action::Load => {}
        Action::Login { add } => {
            let (account, first) =
                ai_chatgpt::login((!add && !id.is_empty()).then_some(id.as_str()), open, stop)?;
            welcome = first;
            id = account.id;
        }
        Action::Logout => {
            message = if ai_chatgpt::logout(&id, stop)? {
                "已退出 GitFlux 中的 ChatGPT 账号。"
            } else {
                "本机已退出，未确认远端撤销。可在 ChatGPT 设置中断开连接。"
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
    let models = if account.is_some_and(|a| a.enabled) {
        ChatGpt::connect(&id, Default::default(), stop)
            .and_then(|g| g.access(stop))
            .map(|a| a.models)
    } else {
        if account.is_some_and(|a| a.signed_in) {
            message = "已登录，尚未授权套餐用量。请重新授权。".into();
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
        if self.options.tab == Panel::Ai
            && self
                .options
                .selectors
                .as_ref()
                .is_some_and(|s| s.chat() && !s.initialized)
        {
            self.chat_task(Action::Load, w, cx);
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
                self.chat_task(Action::Load, w, cx)
            } else {
                s.reset_models(Profile::models(), w, cx)
            }
        }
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
            self.chat_task(Action::Load, w, cx);
        }
    }
    fn chat_task(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if !matches!(action, Action::Load) {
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
            Action::Login { .. } => "请在浏览器中完成 ChatGPT 登录授权…",
            Action::Logout => "正在退出 ChatGPT…",
            Action::Load => "正在读取 ChatGPT 账号和模型…",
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
                    let open =
                        move |url| tx.send_blocking(url).map_err(|_| anyhow!("无法打开浏览器"));
                    load(action, id, open, &|| c.cancelled())
                })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if token.cancelled() {
                    return;
                }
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
                    "已保存的模型或强度不可用，请重新选择。".into()
                } else {
                    format!(
                        "可用模型 {} 个。保存后用于提交说明和冲突解决。",
                        p.models.len()
                    )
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
                "已启用 ChatGPT 套餐",
                Some("使用 ChatGPT 生成提交说明和解决冲突将消耗套餐用量或点数。可在 ChatGPT 设置中管理用量。"),
                &["知道了"], cx,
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
            actions = actions.child(button("chat-stop", "取消", false).on_click(cx.listener(
                |s, _, _, cx| {
                    s.stop_key_test();
                    s.options.feedback = "已停止等待。".into();
                    cx.notify();
                },
            )));
        } else {
            if !connected || p.models.is_empty() {
                let add = current.is_none();
                actions = actions.child(
                    button(
                        "chat-login",
                        if signed {
                            "重新授权"
                        } else {
                            "使用 ChatGPT 继续"
                        },
                        true,
                    )
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.chat_task(Action::Login { add }, w, cx)),
                    ),
                );
            }
            if connected {
                actions = actions.child(button("chat-models", "刷新模型", false).on_click(
                    cx.listener(|s, _, w, cx| {
                        let draft = s.ai_selection(cx);
                        if let Some(p) = s.options.selectors.as_mut() {
                            p.draft = draft;
                        }
                        s.chat_task(Action::Load, w, cx)
                    }),
                ));
            }
            if current.is_some() {
                actions = actions.child(button("chat-add", "添加账号", false).on_click(
                    cx.listener(|s, _, w, cx| s.chat_task(Action::Login { add: true }, w, cx)),
                ));
            }
            if signed {
                actions = actions.child(
                    button("chat-logout", "退出登录", false)
                        .on_click(cx.listener(|s, _, w, cx| s.chat_task(Action::Logout, w, cx))),
                );
            }
        }
        let hint = |text: &'static str| div().text_color(rgb(palette().muted)).child(text);
        let mut panel = col().gap(px(9.)).child(status);
        if !p.accounts.is_empty() {
            panel = panel.child(selector("账号", "chat-account", &p.account));
        }
        if connected {
            panel = panel.child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_color(rgb(palette().link))
                            .child("使用 ChatGPT 套餐"),
                    )
                    .child(
                        button("chat-usage", "管理用量", false).on_click(cx.listener(
                            |_, _, _, cx| cx.open_url("https://chatgpt.com/settings/usage"),
                        )),
                    ),
            );
        } else {
            panel = panel.child(hint(
                "浏览器将打开 OpenAI 授权页。登录凭据由 Windows 加密保存并自动续期，可随时退出。",
            ));
        }
        if !p.models.is_empty() {
            panel = panel
                .child(selector("模型", "chat-model", &p.model))
                .child(selector("思考强度", "chat-effort", &p.effort));
        }
        panel.child(actions)
            .when(!self.options.feedback.is_empty(),|d|d.child(self.options.feedback.clone()))
            .child(hint("生成说明会把筛选后的暂存差异发送给 OpenAI。自动解决会发送本次拉取的冲突片段，可能含未提交代码。请求消耗 ChatGPT 套餐用量或点数。"))
    }
}

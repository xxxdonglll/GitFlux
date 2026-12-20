use super::*;
use ai_core::{Access, EntitlementProvider, ModelInfo, Secret};
use ai_deepseek::{DeepSeek, Profile};
use gpui_kit::component::{
    IndexPath,
    select::{Select, SelectEvent, SelectItem, SelectState},
};

#[derive(Clone)]
struct Choice(&'static str, &'static str);

impl SelectItem for Choice {
    type Value = &'static str;
    fn title(&self) -> SharedString {
        self.1.into()
    }
    fn value(&self) -> &Self::Value {
        &self.0
    }
}

type Picker = SelectState<Vec<Choice>>;
pub(super) struct Selectors {
    model: Entity<Picker>,
    effort: Entity<Picker>,
    triggers: [FocusHandle; 2],
    current: &'static str,
    models: Vec<ModelInfo>,
    access: Option<Access>,
}

// Localize the native ID without turning one provider level into another.
fn effort_choices(model: &ModelInfo) -> Vec<Choice> {
    model
        .efforts
        .iter()
        .map(|&id| {
            let title = match id {
                "none" => "关闭",
                "low" => "低",
                "medium" => "中",
                "high" => "高",
                "max" => "最高",
                other => other,
            };
            Choice(id, title)
        })
        .collect()
}

impl Selectors {
    pub(super) fn new(
        ai: &native::AiPreferences,
        key: &Entity<InputState>,
        w: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        let models = Profile::models();
        let selected = ai.model.as_deref().unwrap_or(Profile::default().model());
        let current = models.iter().find(|m| m.id == selected);
        let level = assistant::profile(ai).ok().map(Profile::effort);
        let mut picker = |items: Vec<Choice>, value: Option<&str>| {
            let index = items
                .iter()
                .position(|item| Some(item.0) == value)
                .map(|i| IndexPath::default().row(i));
            cx.new(|cx| SelectState::new(items, index, w, cx))
        };
        let model = picker(
            models.iter().map(|m| Choice(m.id, m.name)).collect(),
            Some(selected),
        );
        let effort = picker(current.map(effort_choices).unwrap_or_default(), level);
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
            triggers: [model.focus_handle(cx), effort.focus_handle(cx)],
            model,
            effort,
            current: current.map_or("", |m| m.id),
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
        let previous = self.effort.read(cx).selected_value().copied();
        let selected = info.selected_effort(self.current, previous);
        let choices = effort_choices(info);
        let index = choices
            .iter()
            .position(|c| Some(c.0) == selected)
            .map(|i| IndexPath::default().row(i));
        self.current = info.id;
        self.effort.update(cx, |picker, cx| {
            picker.set_items(choices, w, cx);
            picker.set_selected_index(index, w, cx);
        });
    }

    pub(super) fn validate(&self, cx: &App) -> Result<()> {
        if let Some(access) = &self.access {
            let effort = self
                .effort
                .read(cx)
                .selected_value()
                .ok_or_else(|| anyhow!("请在 AI 设置中重新选择思考强度"))?;
            access.check_selection(self.current, effort)?;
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
        cx.notify();
    }

    fn forget_model_access(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(pickers) = &mut self.options.selectors
            && pickers.access.take().is_some()
        {
            pickers.refresh_efforts(pickers.current, w, cx);
        }
        self.connection_choice_changed(cx);
    }

    pub(super) fn ai_selection(&self, cx: &App) -> native::AiPreferences {
        let mut selection = self.prefs.ai.clone();
        if let Some(pickers) = &self.options.selectors {
            if let Some(model) = pickers.model.read(cx).selected_value() {
                selection.model = Some((*model).into());
            }
            if let Some(level) = pickers.effort.read(cx).selected_value() {
                selection.reasoning_effort = Some((*level).into());
            }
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
        let controls = [
            pickers.model.focus_handle(cx),
            pickers.effort.focus_handle(cx),
        ];
        if key.key == "tab" {
            let mut handles = vec![];
            if !self.options.remove_key && !self.options.checking {
                handles.push(form.fields[ApiKey as usize].focus_handle(cx));
            }
            handles.extend(controls);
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
            self.options.feedback = "已停止连接测试".into();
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
        self.options.feedback = "正在检查模型列表…".into();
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
                    Ok(()) => format!(
                        "连接成功，已找到 {}。测试不检查余额，点击保存后生效。",
                        profile.model()
                    ),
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
        let input = form.fields[ApiKey as usize].clone();
        let state = if o.remove_key {
            "保存后移除"
        } else if o.bound {
            "已绑定"
        } else {
            "未绑定"
        };
        let status = row()
            .gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("DeepSeek"))
            .child(div().text_color(rgb(palette().link)).child(state))
            .child(
                div()
                    .text_color(rgb(palette().muted))
                    .child("提交说明与冲突解决共用此配置"),
            );
        let key = row()
            .gap(px(7.))
            .child(div().w(px(88.)).child("API Key"))
            .child(flex().child(Input::new(&input).disabled(o.remove_key || o.checking)));
        let test = button(
            "test-deepseek",
            if o.checking {
                "停止测试"
            } else {
                "测试连接"
            },
            false,
        )
        .when(o.remove_key, |d| d.opacity(0.45))
        .on_click(cx.listener(|s, _, w, cx| s.test_connection(w, cx)));
        let remove = button(
            "remove-deepseek",
            if o.remove_key {
                "撤回移除"
            } else {
                "移除密钥"
            },
            false,
        )
        .on_click(cx.listener(|s, _, w, cx| {
            s.options.remove_key = !s.options.remove_key;
            s.forget_model_access(w, cx);
        }));
        let hint = |msg: &'static str| div().text_color(rgb(palette().muted)).child(msg);
        let pickers = o
            .selectors
            .as_ref()
            .expect("AI selectors initialized by open_options");
        let selector = |label: &'static str, id: &'static str, picker: &Entity<Picker>| {
            row()
                .gap(px(7.))
                .child(div().w(px(88.)).child(label))
                .child(
                    flex().child(
                        Select::new(picker)
                            .id(id)
                            .accessibility_label(label)
                            .placeholder("请重新选择")
                            .w_full(),
                    ),
                )
        };
        col().gap(px(9.)).child(status).child(key)
            .child(selector("模型", "deepseek-model", &pickers.model))
            .child(selector("思考强度", "deepseek-effort", &pickers.effort))
            .child(row().gap(px(8.)).child(test).when(o.bound,|line|line.child(remove)))
            .when(!o.feedback.is_empty(),|d|d.child(o.feedback.clone()))
            .child(hint("密钥保存在 Windows 凭据管理器中。测试只查询模型列表。提高思考强度可能增加耗时和费用。"))
            .child(hint("「AI 生成说明」会发送筛选后的拟提交差异。「AI 自动解决」会发送本次拉取的冲突片段，可能包含未提交代码。请求按服务商规则计费。"))
    }
}

#[cfg(test)]
mod tests {
    use super::{ModelInfo, Profile, effort_choices};
    #[test]
    fn labels_keep_native_ids_including_a_real_medium_level() {
        let deepseek = Profile::models();
        for model in &deepseek {
            let items = effort_choices(model);
            assert_eq!(
                items.iter().map(|c| c.1).collect::<Vec<_>>(),
                ["关闭", "低", "高", "最高"]
            );
            assert_eq!(items[2].0, "high");
        }
        let other = ModelInfo {
            id: "example",
            name: "Example",
            efforts: vec!["low", "medium", "high"],
            default_effort: "medium",
        };
        let items = effort_choices(&other);
        assert_eq!((items[1].0, items[1].1), ("medium", "中"));
        assert_eq!(
            other.selected_effort("deepseek-flash", Some("high")),
            Some("medium")
        );
        assert_eq!(other.selected_effort("example", Some("high")), Some("high"));
    }
}

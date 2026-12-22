//! Draft values live alongside the other settings inputs until Save.
use super::*;
use ai_core::rules::{Action, CommitRules, Rule};
const CAPACITY: usize = ApiKey as usize + 1;
const FIRST: usize = CAPACITY + 1;

#[derive(Default)]
pub(super) struct Editor {
    pub(super) full_analysis: bool,
    saved_capacity: usize,
    pub rows: Vec<Rule>,
    menu: Option<usize>,
    pub cancel: Cancel,
    pub loading: bool,
    pub preview: Option<Vec<ai::Detail>>,
}
fn field(value: String, w: &mut Window, cx: &mut Context<Desktop>) -> Entity<InputState> {
    cx.new(|cx| InputState::new(w, cx).default_value(value))
}
impl Editor {
    pub fn new(
        settings: &CommitRules,
        fields: &mut Vec<Entity<InputState>>,
        w: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        fields.truncate(CAPACITY);
        fields.push(field(settings.capacity_kb.to_string(), w, cx));
        fields.extend(
            settings
                .rules
                .iter()
                .map(|r| field(r.pattern.clone(), w, cx)),
        );
        Self {
            rows: settings.rules.clone(),
            full_analysis: settings.full_analysis,
            saved_capacity: settings.capacity_kb,
            ..Default::default()
        }
    }
    pub fn read(&self, form: &Form, cx: &Context<Desktop>) -> Result<CommitRules> {
        let value = |i: usize| form.fields[i].read(cx).value().trim().to_string();
        let capacity_kb = match value(CAPACITY).parse::<usize>() {
            Ok(n @ 1..=768) => n,
            _ if self.full_analysis => self.saved_capacity,
            _ => return Err(anyhow!(i18n::ui().ai_rule_capacity)),
        };
        let mut rules = self.rows.clone();
        for (i, r) in rules.iter_mut().enumerate() {
            let pattern = value(FIRST + i);
            if r.action == Action::AutoCompact && r.pattern != pattern {
                r.action = Action::Compact;
            }
            r.pattern = pattern;
        }
        let settings = CommitRules {
            capacity_kb,
            rules,
            full_analysis: self.full_analysis,
        };
        ai::validate_rules(&settings)?;
        Ok(settings)
    }
    pub fn focus_order(&self) -> Vec<usize> {
        if self.preview.is_some() || self.loading {
            vec![]
        } else {
            ((if self.full_analysis { FIRST } else { CAPACITY })..FIRST + self.rows.len()).collect()
        }
    }
    pub fn close_preview(&mut self) {
        self.cancel.cancel();
        self.loading = false;
        self.preview = None;
        self.menu = None;
    }
}

impl Desktop {
    fn preview_rules(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let rules = match self.options.rules.read(form, cx) {
            Ok(r) => r,
            Err(e) => {
                self.options.error = e.to_string();
                cx.notify();
                return;
            }
        };
        self.options.error.clear();
        self.options.rules.loading = true;
        self.options.rules.menu = None;
        self.options.report = Default::default();
        self.focus.focus(w, cx);
        let amend = self.amend.is_some();
        let target = self.status.clone();
        let token = engine::next(&mut self.options.rules.cancel);
        let stop = token.clone();
        engine::worker(
            cx,
            move || {
                repo.prepare_message(&target, amend, &rules, &stop)
                    .map(|p| p.report)
            },
            move |s, r, _| {
                if token.cancelled() {
                    return;
                }
                s.options.rules.loading = false;
                match r {
                    Ok(report) => s.options.rules.preview = Some(report),
                    Err(e) => s.options.error = e.to_string(),
                }
            },
        );
        cx.notify()
    }
    fn add_rule(&mut self, content: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.options.rules.rows.len() >= 64 {
            self.options.error = i18n::ui().ai_rule_limit.into();
            cx.notify();
            return;
        }
        if let Some(form) = &mut self.form {
            let input = field(String::new(), w, cx);
            input.update(cx, |f, cx| f.focus(w, cx));
            form.fields.insert(FIRST, input);
            self.options.rules.rows.insert(
                0,
                Rule {
                    enabled: true,
                    content,
                    pattern: String::new(),
                    action: Action::Exclude,
                },
            );
            self.options.rules.menu = None;
            self.options.error.clear();
            cx.notify();
        }
    }
    pub(super) fn rules_panel(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let t = i18n::ui();
        let p = palette();
        let state = &self.options.rules;
        let hint = |text: &'static str| {
            div()
                .text_size(px(12.))
                .text_color(rgb(p.muted))
                .child(text)
        };
        let mut body = col().gap(px(8.)).flex_shrink_0();
        if state.loading || state.preview.is_some() {
            body =
                body.child(
                    row()
                        .gap(px(10.))
                        .child(button("preview-back", t.ai_back_rules, false).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.options.rules.close_preview();
                                cx.notify()
                            }),
                        ))
                        .child(if state.loading {
                            t.loading
                        } else {
                            t.ai_rules_preview
                        }),
                );
            if let Some(report) = &state.preview {
                body = body.child(self.coverage_report(report, true, cx));
            }
            return body;
        }
        body = body
            .child(hint(t.ai_rules_scope))
            .child(
                row()
                    .gap(px(7.))
                    .child(t.ai_mode)
                    .children([false, true].map(|full| {
                        choice(
                            ("analysis-mode", full as usize),
                            if full {
                                t.ai_complete
                            } else {
                                t.ai_rule_balance
                            },
                            state.full_analysis == full,
                        )
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.options.rules.full_analysis = full;
                            s.options.rules.menu = None;
                            s.options.error.clear();
                            s.focus.focus(w, cx);
                            cx.notify();
                        }))
                    }))
                    .child(flex())
                    .when(self.repo.is_some(), |r| {
                        r.child(
                            button("rule-preview", t.ai_rules_preview, false)
                                .on_click(cx.listener(|s, _, w, cx| s.preview_rules(w, cx))),
                        )
                    }),
            )
            .child(if state.full_analysis {
                hint(t.ai_cost_warning).text_color(rgb(p.warning))
            } else {
                row()
                    .gap(px(7.))
                    .child(t.ai_rules_kb)
                    .child(div().w(px(70.)).child(Input::new(&form.fields[CAPACITY])))
                    .child(hint(t.ai_rule_budget_hint))
            })
            .child(divider())
            .child(
                row()
                    .gap(px(6.))
                    .child(
                        button("rule-path", t.ai_rule_add, false)
                            .on_click(cx.listener(|s, _, w, cx| s.add_rule(false, w, cx))),
                    )
                    .child(
                        button("rule-content", t.ai_rule_content, false)
                            .on_click(cx.listener(|s, _, w, cx| s.add_rule(true, w, cx))),
                    )
                    .child(flex())
                    .child(
                        button("rule-reset", t.ai_rule_reset, false).on_click(cx.listener(
                            |s, _, w, cx| {
                                if let Some(form) = &mut s.form {
                                    s.options.rules = Editor::new(
                                        &CommitRules::default(),
                                        &mut form.fields,
                                        w,
                                        cx,
                                    );
                                    s.options.error.clear();
                                    s.focus.focus(w, cx);
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            )
            .child(hint(t.ai_rules_hint))
            .child(hint(t.ai_rules_warning).text_color(rgb(p.warning)))
            .when(state.rows.is_empty(), |d| {
                d.child(divider()).child(hint(t.ai_rules_empty).py(px(10.)))
            });
        let label = |a| match a {
            Action::Exclude => t.ai_rule_exclude,
            Action::Balance => t.ai_rule_balance,
            Action::Compact => t.ai_rule_compact,
            Action::AutoCompact => {
                if state.full_analysis {
                    t.ai_auto_full
                } else {
                    t.ai_auto_compact
                }
            }
            Action::Stats => t.ai_rule_stats,
        };
        for (i, r) in state.rows.iter().enumerate() {
            let effective = if r.action == Action::AutoCompact
                && form.fields[FIRST + i].read(cx).value().trim() != r.pattern
            {
                Action::Compact
            } else {
                r.action
            };
            let mut line = row()
                .gap(px(6.))
                .child(
                    div()
                        .w(px(25.))
                        .text_size(px(12.))
                        .text_color(rgb(p.muted))
                        .child(format!("#{}", i + 1)),
                )
                .child(
                    choice(
                        ("rule-enabled", i),
                        if r.enabled {
                            t.ai_rule_on
                        } else {
                            t.ai_rule_off
                        },
                        r.enabled,
                    )
                    .w(px(52.))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let rule = &mut s.options.rules.rows[i];
                        rule.enabled = !rule.enabled;
                        cx.notify()
                    })),
                )
                .child(hint(if r.content {
                    t.ai_rule_regex
                } else {
                    t.ai_rule_path
                }))
                .child(flex().child(Input::new(&form.fields[FIRST + i])));
            if r.content {
                line = line.child(row().w(px(105.)).justify_center().child(t.ai_rule_exclude));
            } else {
                line = line.child(
                    button(("rule-action", i), label(effective), false)
                        .w(px(105.))
                        .px(px(4.))
                        .child(icon("chevron-down", 12., p.muted))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let menu = &mut s.options.rules.menu;
                            *menu = (*menu != Some(i)).then_some(i);
                            cx.notify();
                        })),
                );
            }
            body = body.child(line.child(
                button(("rule-drop", i), t.ai_rule_drop, false).on_click(cx.listener(
                    move |s, _, w, cx| {
                        if let Some(form) = &mut s.form {
                            s.options.rules.menu = None;
                            s.options.rules.rows.remove(i);
                            form.fields.remove(FIRST + i);
                            s.focus.focus(w, cx);
                            cx.notify()
                        }
                    },
                )),
            ));
            if state.menu == Some(i) {
                let mut actions = row().gap(px(4.)).justify_end();
                for (n, action) in [
                    Action::Balance,
                    Action::Compact,
                    Action::Stats,
                    Action::Exclude,
                ]
                .into_iter()
                .enumerate()
                {
                    actions = actions.child(
                        choice(("choose-action", n), label(action), effective == action).on_click(
                            cx.listener(move |s, _, _, cx| {
                                s.options.rules.rows[i].action = action;
                                s.options.rules.menu = None;
                                cx.notify();
                            }),
                        ),
                    );
                }
                body = body.child(actions);
            }
        }
        body
    }
}

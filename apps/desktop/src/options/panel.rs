use super::*;

impl Desktop {
    pub(crate) fn recovery_toggle(enabled: bool) -> Stateful<Div> {
        let t = i18n::ui();
        let p = palette();
        row()
            .id("ai-recovery")
            .gap(px(10.))
            .cursor_pointer()
            .child(
                col()
                    .flex_1()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(t.ai_recovery_scope),
                    )
                    .child(div().child(t.ai_recovery_toggle)),
            )
            .child(
                div()
                    .text_color(rgb(if enabled { p.link } else { p.muted }))
                    .child(if enabled {
                        t.ai_recovery_on
                    } else {
                        t.ai_recovery_off
                    }),
            )
            .child(
                row()
                    .w(px(34.))
                    .h(px(20.))
                    .px(px(3.))
                    .rounded(px(10.))
                    .bg(rgb(if enabled { p.primary } else { p.muted }))
                    .when(enabled, |r| r.justify_end())
                    .child(div().size(px(14.)).rounded(px(7.)).bg(rgb(p.on_fill))),
            )
    }

    fn pick_exe(&self, field: Entity<InputState>, w: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(i18n::ui().choose_a_trusted_executable.into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.first()
            {
                let _ = this.update_in(cx, |_, w, cx| {
                    field.update(cx, |t, cx| t.set_value(path.display().to_string(), w, cx))
                });
            }
        })
        .detach()
    }

    fn setting_row(
        form: &Form,
        field: Field,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = form.fields[field as usize].clone();
        let mut line = row()
            .gap(px(7.))
            .child(div().w(px(90.)).flex_shrink_0().child(label.into()))
            .child(flex().child(Input::new(&input)));
        if matches!(
            field,
            GitPath | Editor | Merge | Compare | AiCheck | UnityMerge
        ) {
            line = line.child(
                button(("browse", field as usize), i18n::ui().browse, false)
                    .on_click(cx.listener(move |s, _, w, cx| s.pick_exe(input.clone(), w, cx))),
            );
        }
        line
    }
    fn close_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.options.key_test.cancel();
        self.cancel_settings_preview(w, cx);
        self.form = None;
        self.focus.focus(w, cx);
        cx.notify()
    }

    pub(crate) fn options_modal(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let o = &self.options;
        let p = palette();
        let mut tabs = col()
            .w(px(layout::SETTINGS_NAV))
            .h_full()
            .flex_shrink_0()
            .px(px(10.))
            .py(px(12.))
            .bg(rgb(p.panel))
            .border_r_1()
            .border_color(rgb(p.border))
            .gap(px(3.));
        let mut heading = "";
        for (tab, title) in TABS {
            let title = i18n::localize(title);
            let glyph = match tab {
                Panel::Git => "git-branch",
                Panel::Display => "panel-left",
                Panel::Tools => "square-check",
                Panel::Repository => "refresh-cw",
                Panel::Ai => "sparkles",
                Panel::CommitRules => "list-filter",
                Panel::Updates => "download",
            };
            let active = o.tab == tab;
            if active {
                heading = title;
            }
            let item = row()
                .id(("settings-tab", tab as usize))
                .gap(px(10.))
                .px(px(10.))
                .rounded(px(6.))
                .h(px(36.))
                .cursor_pointer()
                .when(active, |r| {
                    r.bg(rgb(p.nav_active))
                        .text_color(rgb(p.link))
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |r| r.hover(|r| r.bg(rgb(p.hover))))
                .child(icon(glyph, 15., if active { p.link } else { p.muted }))
                .child(title);
            tabs = tabs.child(item.on_click(cx.listener(move |s, _, w, cx| {
                s.select_options_tab(tab, w, cx);
            })))
        }
        let hint = |t: &'static str| div().text_color(rgb(palette().muted)).child(t);
        let mut body = col()
            .gap(px(10.))
            .flex_shrink_0()
            .px(px(20.))
            .py(px(16.))
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child(heading),
                    )
                    .child(flex())
                    .when_some(
                        self.repo
                            .as_ref()
                            .filter(|_| !matches!(o.tab, Panel::Ai | Panel::CommitRules)),
                        |r, g| {
                            r.child(
                                ellipsis(repo_title(g.path()))
                                    .max_w(px(225.))
                                    .text_size(px(12.))
                                    .text_color(rgb(p.muted)),
                            )
                        },
                    ),
            );
        match o.tab {
            Panel::CommitRules => body = body.child(self.rules_panel(form, cx)),
            Panel::Ai => {
                use ai_core::RepoAccess::{All, Git, Workspace};
                let t = i18n::ui();
                let mut levels = row().gap(px(5.)).flex_wrap();
                for (id, label, access) in [
                    ("scope-git", t.ai_scope_git, Git),
                    ("scope-work", t.ai_scope_work, Workspace),
                    ("scope-all", t.ai_scope_all, All),
                ] {
                    levels = levels.child(choice(id, label, access == o.access).on_click(
                        cx.listener(move |s, _, _, cx| {
                            s.options.access = access;
                            cx.notify();
                        }),
                    ));
                }
                let enabled = o.selectors.as_ref().is_some_and(|p| p.draft.auto_resolve);
                body = body
                    .child(self.language_picker(true))
                    .child(divider())
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t.ai_auto_title),
                            )
                            .child(
                                button(
                                    "ai-auto-resolve",
                                    if enabled {
                                        t.ai_recovery_on
                                    } else {
                                        t.ai_recovery_off
                                    },
                                    enabled,
                                )
                                .on_click(cx.listener(
                                    |s, _, _, cx| {
                                        if let Some(p) = &mut s.options.selectors {
                                            p.draft.auto_resolve = !p.draft.auto_resolve;
                                        }
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(hint(t.ai_auto_hint))
                    .child(divider())
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t.ai_scope_title),
                    )
                    .child(hint(t.ai_scope_hint))
                    .child(levels)
                    .child(hint(match o.access {
                        Git => t.ai_scope_index,
                        Workspace => t.ai_scope_disk,
                        All => t.ai_scope_ignored,
                    }))
                    .child(hint(t.ai_rules_warning).text_color(rgb(p.warning)))
                    .child(divider())
                    .child(self.connection_panel(form, cx))
            }
            Panel::Updates => body = body.child(self.updates_panel(cx)),
            Panel::Git => {
                body = body
                    .child(Self::setting_row(
                        form,
                        GitPath,
                        i18n::ui().git_executable,
                        cx,
                    ))
                    .child(
                        div()
                            .text_color(rgb(palette().muted))
                            .child(form.prompt.clone()),
                    )
                    .child(hint(i18n::ui().to_change_author_name_or_email_save));
            }
            Panel::Display => {
                let i = usize::from(o.local);
                let d = &o.display[i];
                let mut scope = row()
                    .gap(px(6.))
                    .child(div().w(px(90.)).child(i18n::ui().scope))
                    .child(
                        choice("global", i18n::ui().global_defaults, !o.local).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.options.local = false;
                                cx.notify()
                            }),
                        ),
                    );
                if self.repo.is_some() {
                    scope = scope.child(
                        choice("local", i18n::ui().this_repository, o.local).on_click(cx.listener(
                            |s, _, _, cx| {
                                s.options.local = true;
                                cx.notify()
                            },
                        )),
                    )
                }
                body = body
                    .child(self.theme_picker(cx))
                    .child(self.language_picker(false))
                    .child(divider())
                    .child(scope)
                    .child(hint(i18n::ui().the_settings_below_can_be_saved_per))
                    .child(Self::setting_row(
                        form,
                        if o.local { RepoFont } else { Font },
                        i18n::ui().ui_font,
                        cx,
                    ))
                    .child(Self::setting_row(
                        form,
                        if o.local { RepoSize } else { Size },
                        i18n::fmt!(
                            font_size_label,
                            native::limits::MIN_FONT_SIZE,
                            native::limits::MAX_FONT_SIZE
                        ),
                        cx,
                    ));
                for (label, a, b, chosen, mode) in [
                    (
                        i18n::ui().diff_view,
                        i18n::ui().unified,
                        i18n::ui().split,
                        d.split,
                        true,
                    ),
                    (
                        i18n::ui().start_page,
                        i18n::ui().history,
                        i18n::ui().file_status,
                        d.files,
                        false,
                    ),
                ] {
                    let mut line = row()
                        .gap(px(7.))
                        .child(div().w(px(90.)).flex_shrink_0().child(label));
                    for (text, value) in [(a, false), (b, true)] {
                        line = line.child(choice(text, text, value == chosen).on_click(
                            cx.listener(move |s, _, _, cx| {
                                let d = &mut s.options.display[i];
                                if mode {
                                    d.split = value
                                } else {
                                    d.files = value
                                }
                                cx.notify()
                            }),
                        ));
                    }
                    body = body.child(line)
                }
            }
            Panel::Tools => {
                for (field, label) in [
                    (Editor, i18n::ui().editor),
                    (Compare, i18n::ui().diff_tool),
                    (CompareArgs, i18n::ui().diff_arguments),
                    (Merge, i18n::ui().merge_tool),
                    (MergeArgs, i18n::ui().merge_args),
                ] {
                    body = body.child(Self::setting_row(form, field, label, cx))
                }
                body = body.child(hint(i18n::ui().tool_arguments_hint))
            }
            Panel::Repository => {
                body = body
                    .child(Self::recovery_toggle(o.ai_recovery).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.options.ai_recovery = !s.options.ai_recovery;
                            cx.notify();
                        },
                    )))
                    .child(hint(i18n::ui().ai_recovery_hint))
                    .child(divider())
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::ui().ai_recovery_current),
                    );
                if let Some(repo) = &self.repo {
                    body = body
                        .child(ellipsis(repo.path().display().to_string()))
                        .child(
                            row().child(
                                button(
                                    "trust",
                                    if o.trusted {
                                        i18n::ui().trusted_repository
                                    } else {
                                        i18n::ui().trust_repository
                                    },
                                    o.trusted,
                                )
                                .on_click(cx.listener(
                                    |s, _, w, cx| {
                                        s.options.trusted = !s.options.trusted;
                                        if !s.options.trusted
                                            && let Some(f) = &s.form
                                        {
                                            f.fields[Minutes as usize]
                                                .update(cx, |t, cx| t.set_value("0", w, cx))
                                        }
                                        cx.notify()
                                    },
                                )),
                            ),
                        )
                        .child(hint(i18n::ui().trust_hint))
                        .child(Self::setting_row(
                            form,
                            RecoveryCount,
                            i18n::ui().recovery_keep,
                            cx,
                        ))
                        .child(hint(i18n::ui().recovery_help))
                        .child(Self::setting_row(form, Remote, i18n::ui().remote, cx))
                        .child(Self::setting_row(
                            form,
                            Minutes,
                            i18n::ui().interval_min,
                            cx,
                        ))
                        .child(div().text_color(rgb(p.muted)).child(i18n::fmt!(
                            auto_fetch_hint,
                            native::limits::MAX_FETCH_MINUTES
                        )));
                    if o.trusted {
                        body = body
                            .child(Self::setting_row(
                                form,
                                AiCheck,
                                i18n::ui().ai_validator,
                                cx,
                            ))
                            .child(Self::setting_row(
                                form,
                                UnityMerge,
                                i18n::ui().unity_merge,
                                cx,
                            ))
                            .child(hint(i18n::ui().validator_trust_warning));
                    }
                    if let Some(f) = self.prefs.scheduled(repo.path()) {
                        body = body.child(ellipsis(i18n::fmt!(verified_url, f.endpoint)))
                    }
                } else {
                    body = body.child(hint(i18n::ui().repository_settings_hint))
                }
            }
        }
        let footer = row()
            .flex_shrink_0()
            .gap(px(8.))
            .justify_end()
            .child(
                button("cancel", i18n::ui().cancel, false)
                    .on_click(cx.listener(|s, _, w, cx| s.close_settings(w, cx))),
            )
            .child(
                button("save", i18n::ui().save, true)
                    .on_click(cx.listener(|s, _, w, cx| s.accept(w, cx))),
            );
        let footer =
            if o.tab == Panel::Updates && self.clean_settings(cx) {
                row().justify_end().child(
                    button("close-updates", i18n::ui().close, false).on_click(cx.listener(
                        |s, _, w, cx| {
                            s.form = None;
                            s.focus.focus(w, cx);
                            cx.notify()
                        },
                    )),
                )
            } else {
                footer
            };
        let panel = col()
            .h(px(layout::SETTINGS_HEIGHT))
            .max_h(relative(0.96))
            .w(px(760.))
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .overflow_hidden()
            .shadow_lg()
            .child(
                row()
                    .h(px(49.))
                    .flex_shrink_0()
                    .px(px(18.))
                    .gap(px(9.))
                    .bg(rgb(p.panel))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(icon("settings", 18., p.link))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i18n::ui().settings),
                    )
                    .child(flex())
                    .child(
                        row()
                            .id("settings-close")
                            .size(px(26.))
                            .justify_center()
                            .cursor_pointer()
                            .rounded(px(6.))
                            .hover(|r| r.bg(rgb(p.hover)))
                            .child(icon("x", 16., p.muted))
                            .on_click(cx.listener(|s, _, w, cx| s.close_settings(w, cx))),
                    ),
            )
            .child(
                row().flex_1().min_h_0().child(tabs).child(
                    div()
                        .id((
                            "option-body",
                            if o.tab == Panel::CommitRules && o.rules.preview.is_some() {
                                TABS.len()
                            } else {
                                o.tab as usize
                            },
                        ))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .child(body),
                ),
            )
            .when(!o.error.is_empty(), |p| {
                p.child(
                    div()
                        .id("settings-error")
                        .px(px(18.))
                        .bg(rgb(palette().error_bg))
                        .max_h(px(48.))
                        .overflow_y_scroll()
                        .text_color(rgb(palette().danger))
                        .child(o.error.clone()),
                )
            })
            .child(
                div()
                    .flex_shrink_0()
                    .py(px(12.))
                    .px(px(18.))
                    .bg(rgb(p.panel))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .child(footer),
            );
        row()
            .absolute()
            .inset_0()
            .top(px(layout::TITLE))
            .occlude()
            .justify_center()
            .bg(rgba(palette().scrim))
            .child(panel)
    }
}

use super::*;

impl Desktop {
    fn pick_exe(&self, field: Entity<InputState>, w: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择可信的可执行文件".into()),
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

    fn setting_row(form: &Form, field: Field, label: &'static str, cx: &mut Context<Self>) -> Div {
        let input = form.fields[field as usize].clone();
        let mut line = row()
            .gap(px(7.))
            .child(div().w(px(90.)).flex_shrink_0().child(label))
            .child(flex().child(Input::new(&input)));
        if matches!(
            field,
            GitPath | Editor | Merge | Compare | AiCheck | UnityMerge
        ) {
            line = line.child(
                button(("browse", field as usize), "浏览…", false)
                    .on_click(cx.listener(move |s, _, w, cx| s.pick_exe(input.clone(), w, cx))),
            );
        }
        line
    }
    fn close_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.options.key_test.cancel();
        self.cancel_theme_preview(cx);
        self.form = None;
        self.focus.focus(w, cx);
        cx.notify()
    }

    pub(crate) fn options_modal(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let o = &self.options;
        let p = palette();
        let mut tabs = col()
            .w(px(154.))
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
            let glyph = match tab {
                Panel::Git => "git-branch",
                Panel::Display => "panel-left",
                Panel::Tools => "square-check",
                Panel::Repository => "refresh-cw",
                Panel::Ai => "sparkles",
                Panel::Updates => "download",
            };
            let active = o.tab == tab;
            if active {
                heading = title;
            }
            let item = row()
                .id(title)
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
                s.options.tab = tab;
                s.enter_ai_panel(w, cx);
                s.focus.focus(w, cx);
                cx.notify()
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
                    .when_some(self.repo.as_ref(), |r, g| {
                        r.child(
                            ellipsis(repo_title(g.path()))
                                .max_w(px(225.))
                                .text_size(px(12.))
                                .text_color(rgb(p.muted)),
                        )
                    }),
            );
        match o.tab {
            Panel::Ai => body = body.child(self.connection_panel(form, cx)),
            Panel::Updates => body = body.child(self.updates_panel(cx)),
            Panel::Git => {
                body=body.child(Self::setting_row(form,GitPath,"Git 程序",cx))
                    .child(div().text_color(rgb(palette().muted)).child(form.prompt.clone()))
                    .child(hint("修改提交姓名和邮箱请先保存选项，再从「工具」选择「当前仓库提交身份」或「全局 Git 提交身份」。仅在打开仓库后可用。"));
            }
            Panel::Display => {
                let i = usize::from(o.local);
                let d = &o.display[i];
                let mut scope = row()
                    .gap(px(6.))
                    .child(div().w(px(90.)).child("生效范围"))
                    .child(choice("global", "全局默认", !o.local).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.options.local = false;
                            cx.notify()
                        },
                    )));
                if self.repo.is_some() {
                    scope = scope.child(choice("local", "当前仓库单独设置", o.local).on_click(
                        cx.listener(|s, _, _, cx| {
                            s.options.local = true;
                            cx.notify()
                        }),
                    ))
                }
                body = body
                    .child(self.theme_picker(cx))
                    .child(divider())
                    .child(scope)
                    .child(hint(
                        "下方设置可按仓库保存。切回全局默认会清除当前仓库的独立设置。",
                    ))
                    .child(Self::setting_row(
                        form,
                        if o.local { RepoFont } else { Font },
                        "界面字体",
                        cx,
                    ))
                    .child(Self::setting_row(
                        form,
                        if o.local { RepoSize } else { Size },
                        "字号  11–16",
                        cx,
                    ));
                for (label, a, b, chosen, mode) in [
                    ("差异显示", "统一", "并排", d.split, true),
                    ("默认页面", "历史记录", "文件状态", d.files, false),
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
                    (Editor, "编辑器"),
                    (Compare, "差异工具"),
                    (CompareArgs, "差异参数"),
                    (Merge, "合并工具"),
                    (MergeArgs, "合并参数"),
                ] {
                    body = body.child(Self::setting_row(form, field, label, cx))
                }
                body=body.child(hint("参数以空格分隔。差异使用 {left} {right}，合并使用 {base} {local} {remote} {merged}。文件路径无需引号。请设置等待窗口关闭的参数（如 --wait），工具退出后会移除临时文件。"))
            }
            Panel::Repository => {
                if let Some(repo) = &self.repo {
                    body=body.child(ellipsis(repo.path().display().to_string()))
                        .child(row().child(button("trust",if o.trusted{"✓ 已信任该仓库"}else{"信任该仓库"},o.trusted).on_click(cx.listener(|s,_,w,cx|{
                            s.options.trusted = !s.options.trusted;
                            if !s.options.trusted && let Some(f)=&s.form{f.fields[Minutes as usize].update(cx,|t,cx|t.set_value("0",w,cx))}
                            cx.notify()
                        }))))
                        .child(hint("信任后可启用定时获取，并在手动打开编辑器或差异工具时跳过询问。取消信任将关闭自动获取。"))
                        .child(Self::setting_row(form,Remote,"获取远端",cx))
                        .child(Self::setting_row(form,Minutes,"间隔（分钟）",cx))
                        .child(hint("0 关闭，1–1440 分钟自动获取。地址变更或失败后暂停，请核对后关闭并重新启用。"));
                    if o.trusted {
                        body=body.child(Self::setting_row(form,AiCheck,"AI 合并验证",cx))
                            .child(Self::setting_row(form,UnityMerge,"Unity 合并",cx))
                            .child(hint("保存即授权本仓库以当前用户权限运行所选程序。仅选可信程序，留空关闭。"));
                    }
                    if let Some(f) = self.prefs.scheduled(repo.path()) {
                        body = body.child(ellipsis(format!("已确认的地址  {}", f.endpoint)))
                    }
                } else {
                    body = body.child(hint("请先打开仓库，再设置仓库信任和自动获取。"))
                }
            }
        }
        let footer = row()
            .flex_shrink_0()
            .gap(px(8.))
            .justify_end()
            .child(
                button("cancel", "取消", false)
                    .on_click(cx.listener(|s, _, w, cx| s.close_settings(w, cx))),
            )
            .child(
                button("save", "保存", true).on_click(cx.listener(|s, _, w, cx| s.accept(w, cx))),
            );
        let footer = if o.tab == Panel::Updates && self.clean_settings(cx) {
            row()
                .justify_end()
                .child(button("close-updates", "关闭", false).on_click(cx.listener(
                    |s, _, w, cx| {
                        s.form = None;
                        s.focus.focus(w, cx);
                        cx.notify()
                    },
                )))
        } else {
            footer
        };
        let panel = col()
            .h(px(486.))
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
                            .child("设置"),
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
                        .id(("option-body", o.tab as usize))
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

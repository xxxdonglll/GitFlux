use super::*;
use git_model::Resolution;

pub(super) struct Preview {
    pub state: Entity<DiffState>,
    pub visible: bool,
}

impl Preview {
    pub fn new(files: Vec<DiffFile>, cx: &mut Context<Desktop>) -> Self {
        let state = cx.new(|cx| {
            let mut state = DiffState::new(files, cx);
            state.set_mode(component::diff::DiffMode::Split, cx);
            state
        });
        Self {
            state,
            visible: true,
        }
    }
}

pub(super) fn compare(
    repo: &Repository,
    conflict: &git_model::Unmerged,
    token: &Cancel,
) -> Option<Vec<DiffFile>> {
    let patch = repo.conflict_preview(conflict, token).ok()?;
    let info = workspace::PatchInfo::inspect(&patch);
    if info.too_long || info.binary || info.starts.is_empty() {
        return None;
    }
    DiffFile::parse(&patch)
        .ok()
        .filter(|files| !files.is_empty())
}

fn side_text(file: &git_model::Unmerged, i: usize, label: &str) -> String {
    match file.modes[i].as_str() {
        "000000" => i18n::fmt!(deleted, label),
        "120000" => i18n::fmt!(symlink, label),
        "160000" => i18n::fmt!(
            submodule,
            label,
            file.stages[i].chars().take(8).collect::<String>()
        ),
        _ => label.into(),
    }
}

impl Desktop {
    pub fn conflict_action(&mut self, path: &str, action: &str, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(conflict) = self
            .status
            .unmerged
            .iter()
            .find(|x| x.path == path)
            .cloned()
        else {
            self.fail(i18n::ui().conflict_already_resolved_refresh_the_list);
            return;
        };
        if matches!(action, "edit" | "merge-tool") {
            if let Some(file) = self
                .status
                .unstaged
                .iter()
                .find(|f| f.path == path)
                .cloned()
            {
                self.request_external(
                    if action == "edit" {
                        "edit-current"
                    } else {
                        "merge-external"
                    },
                    file,
                    cx,
                );
            }
            return;
        }
        let labels = refs::conflict_labels(self.status.operation.as_deref());
        let (choice, description) = match action {
            "ours" => (Resolution::Ours, labels[0]),
            "theirs" => (Resolution::Theirs, labels[1]),
            "mark" => (Resolution::Mark, i18n::ui().working_tree_content),
            _ => return,
        };
        let idx = if choice == Resolution::Ours { 1 } else { 2 };
        let description = if choice == Resolution::Mark {
            description.to_owned()
        } else {
            side_text(&conflict, idx, description)
        };
        let warning = if conflict.gitlink() {
            if choice == Resolution::Mark {
                i18n::ui().submodule_head_warning
            } else if conflict.modes[idx] == "000000" {
                i18n::ui().submodule_delete_warning
            } else {
                i18n::ui().submodule_commit_warning
            }
        } else if choice == Resolution::Mark && conflict.symlink() {
            i18n::ui().symlink_stage_warning
        } else if choice == Resolution::Mark {
            i18n::ui().conflict_mark_warning
        } else if conflict.modes[idx] == "000000" {
            i18n::ui().conflict_delete_warning
        } else if conflict.modes[idx] == "120000" {
            i18n::ui().symlink_target_warning
        } else {
            i18n::ui().overwrite_warning
        };
        self.ask(
            i18n::ui().resolve_file_conflict,
            i18n::fmt!(use, path, description, warning),
            Op::Resolve {
                conflict,
                choice,
                head: self.status.head.clone(),
                operation: self.status.operation.clone(),
            },
        );
    }
    pub fn conflict_controls(&self, f: &Change, cx: &mut Context<Self>) -> Div {
        let labels = refs::conflict_labels(self.status.operation.as_deref());
        let Some(file) = self.status.unmerged.iter().find(|c| c.path == f.path) else {
            return col();
        };
        let paired = self.conflict_preview.as_ref().is_some_and(|v| v.visible);
        let hint = if paired {
            i18n::ui().choosing_a_side_overwrites_the_file_use.into()
        } else if file.gitlink() {
            i18n::ui().submodule_conflict_hint.into()
        } else if file.symlink() {
            i18n::ui().symlink_conflict_hint.into()
        } else if !file.mergeable() {
            i18n::ui().modify_delete_hint.into()
        } else {
            i18n::fmt!(conflict_comparison_hint, labels[0])
        };
        let p = palette();
        let strip = col()
            .flex_shrink_0()
            .bg(rgb(p.panel))
            .border_b_1()
            .border_color(rgb(p.border));
        let mut buttons = row()
            .id("resolution-actions")
            .gap(px(5.))
            .py(px(4.))
            .px(px(7.))
            .flex_wrap();
        for (key, title) in [
            (
                "ours",
                i18n::fmt!(use_detail, side_text(file, 1, labels[0])),
            ),
            (
                "theirs",
                i18n::fmt!(use_detail, side_text(file, 2, labels[1])),
            ),
            ("edit", i18n::ui().edit_externally.to_owned()),
            ("merge-tool", i18n::ui().merge_externally.to_owned()),
            ("mark", i18n::ui().mark_resolved.to_owned()),
        ] {
            if (key == "merge-tool" && !file.mergeable()) || (key == "edit" && !file.editable()) {
                continue;
            }
            if paired && matches!(key, "ours" | "theirs") {
                continue;
            }
            let path = f.path.clone();
            buttons = buttons.child(
                button(key, title, key == "mark")
                    .h(px(26.))
                    .text_size(px(12.))
                    .px(px(7.))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.conflict_action(&path, key, cx);
                        cx.notify()
                    })),
            );
        }
        strip
            .child(buttons)
            .child(
                div()
                    .px(px(10.))
                    .py(px(3.))
                    .text_size(px(11.))
                    .text_color(rgb(p.warning))
                    .child(hint),
            )
            .when(paired, |d| {
                let mut headers = row().h(px(34.)).border_t_1().border_color(rgb(p.border));
                for (i, key) in ["ours", "theirs"].into_iter().enumerate() {
                    let path = f.path.clone();
                    let color = if i == 0 { p.link } else { p.remote };
                    let label = labels[i];
                    headers = headers.child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px(px(7.))
                            .gap(px(6.))
                            .when(i == 1, |r| r.border_l_1().border_color(rgb(p.border)))
                            .child(icon("git-branch", 14., color))
                            .child(
                                ellipsis(label)
                                    .flex_1()
                                    .text_size(px(12.))
                                    .text_color(rgb(color)),
                            )
                            .child(
                                button(key, i18n::ui().use_label, false)
                                    .h(px(25.))
                                    .px(px(6.))
                                    .text_size(px(12.))
                                    .tooltip(move |w, cx| {
                                        component::tooltip::Tooltip::new(i18n::fmt!(
                                            use_side_tooltip,
                                            label
                                        ))
                                        .build(w, cx)
                                    })
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.conflict_action(&path, key, cx);
                                        cx.notify()
                                    })),
                            ),
                    );
                }
                d.child(headers)
            })
    }
    pub fn operation_banner(&self, cx: &mut Context<Self>) -> Div {
        let operation = self.status.operation.as_deref();
        let unresolved = self.status.conflicts;
        let progress = self
            .status
            .progress
            .map(|(i, n)| format!(" {i}/{n}"))
            .unwrap_or_default();
        let label = operation
            .map(refs::operation_name)
            .unwrap_or(if self.ai.pull.is_some() {
                i18n::ui().restore_local_changes
            } else {
                i18n::ui().file_conflict
            });
        let mut strip = row()
            .flex_shrink_0()
            .h(px(44.))
            .px(px(10.))
            .gap(px(7.))
            .bg(rgb(palette().warning_panel))
            .child(icon("git-merge", 16., palette().warning))
            .child(
                ellipsis(if unresolved > 0 {
                    i18n::fmt!(unresolved, label, progress, unresolved)
                } else {
                    format!("{label}{progress}")
                })
                .text_color(rgb(palette().warning))
                .font_weight(FontWeight::SEMIBOLD)
                .flex_1(),
            );
        if unresolved > 0 {
            strip = strip.child(
                button("view-conflicts", i18n::ui().view_conflicts, false).on_click(cx.listener(
                    |s, _, w, cx| {
                        s.browser.view.filter = workspace::Filter::Conflicted;
                        s.browser.view.collapsed.clear();
                        s.browser.view.needle.clear();
                        s.browser.input.update(cx, |i, c| i.set_value("", w, c));
                        s.change_view(cx)
                    },
                )),
            );
        }
        if self.ai.pull.is_some() || unresolved > 0 {
            strip = strip.child(self.ai_conflict_buttons(cx));
        }
        if let Some(op) = operation {
            for (id, label) in [
                ("abort", i18n::ui().abort),
                ("skip", i18n::ui().skip),
                ("continue", i18n::ui().continue_action),
            ] {
                if id == "skip" && op == "merge" {
                    continue;
                }
                let enabled = id != "continue" || unresolved == 0;
                let label = if id == "continue" && op == "merge" && self.ai.pending.is_some() {
                    let name = refs::operation_name(op);
                    i18n::fmt!(continue_title, name)
                } else {
                    label.to_owned()
                };
                strip = strip.child(
                    button(id, label, id == "continue")
                        .when(!enabled, |b| b.opacity(0.4))
                        .on_click(cx.listener(move |s, _, w, cx| s.trigger(id, w, cx))),
                );
            }
        }
        let mut banner = col()
            .flex_shrink_0()
            .bg(rgb(palette().warning_panel))
            .child(strip);
        if unresolved > 0
            && let Some(service) = self.ai_service(assistant::Purpose::Conflict)
        {
            let provider = conflict_agent::Kind::from(service).label();
            banner = banner.child(
                div()
                    .px(px(12.))
                    .pb(px(6.))
                    .text_size(px(12.))
                    .text_color(rgb(palette().muted))
                    .child(i18n::fmt!(conflict_privacy, provider)),
            );
        }
        banner
    }
}

use super::*;

#[derive(Clone, Copy)]
enum Action {
    Unstage,
    UnstageAll,
    SelectAll,
    Clear,
    Stage,
}

impl Desktop {
    pub(super) fn split_panes(&self, cx: &mut Context<Self>) -> Div {
        col()
            .w(px(self.list_width))
            .bg(rgb(palette().panel))
            .flex_shrink_0()
            .h_full()
            .child(self.pane_header(Side::Index, cx))
            .child(self.pane_rows(Side::Index, i18n::ui().no_staged_files, cx))
            .child(divider())
            .child(self.pane_header(Side::Worktree, cx))
            .child(self.pane_rows(Side::Worktree, i18n::ui().no_unstaged_files, cx))
    }

    fn pane_header(&self, side: Side, cx: &mut Context<Self>) -> Div {
        let list = &self.browser.list;
        let index = side == Side::Index;
        let (label, total) = if index {
            (i18n::ui().staged, self.status.staged.len())
        } else {
            (i18n::ui().unstaged, self.status.unstaged.len())
        };
        let shown = list.pane(side).len();
        let count = if self.browser.pending {
            "…".into()
        } else if shown != total {
            format!("{shown}/{total}")
        } else {
            shown.to_string()
        };
        let title = row()
            .gap(px(6.))
            .min_w_0()
            .text_size(px(12.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(
                ellipsis(count)
                    .text_size(px(11.))
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(5.))
                    .bg(rgb(palette().raised)),
            );
        let narrow = self.list_width < 304.;
        let mut bar = if narrow { col() } else { row() };
        bar = bar
            .flex_shrink_0()
            .w_full()
            .px(px(6.))
            .gap(px(4.))
            .bg(rgb(palette().panel))
            .border_b_1()
            .border_color(rgb(palette().border));
        bar = if narrow {
            bar.py(px(4.)).child(title)
        } else {
            bar.h(px(39.)).child(title.flex_1())
        };
        let checked = self.browser.checked.count();
        let mut actions = row().gap(px(4.));
        let add = |id: &'static str, text: String, action: Action, enabled: bool| {
            let disabled = !enabled || self.global_busy() || self.browser.pending;
            let generation = self.browser.generation;
            choice(id, text, !disabled && matches!(action, Action::Stage))
                .h(px(26.))
                .px(px(5.))
                .text_size(px(12.))
                .when(disabled, |b| b.opacity(0.45))
                .on_click(cx.listener(move |s, _, w, cx| {
                    if disabled || !s.list_mode() || s.browser.generation != generation {
                        return;
                    }
                    s.focus.focus(w, cx);
                    match action {
                        Action::Unstage => s.apply_selected(Side::Index, cx),
                        Action::UnstageAll => s.batch_files(Side::Index, cx),
                        Action::SelectAll => s.all_checks(true, cx),
                        Action::Clear => s.all_checks(false, cx),
                        Action::Stage => s.stage_checked(cx),
                    }
                }))
        };
        if index {
            let active = self
                .selected
                .as_ref()
                .is_some_and(|f| f.side == Side::Index);
            let all = if shown < total {
                i18n::ui().unstage_matches
            } else {
                i18n::ui().unstage_all
            };
            actions = actions
                .child(add(
                    "unstage-selected",
                    i18n::ui().unstage.into(),
                    Action::Unstage,
                    active,
                ))
                .child(add(
                    "unstage-all",
                    all.into(),
                    Action::UnstageAll,
                    shown > 0,
                ));
        } else {
            let text = if checked == 0 {
                i18n::ui().stage.into()
            } else {
                i18n::fmt!(stage_checked, checked)
            };
            actions = actions
                .child(add(
                    "check-all",
                    i18n::ui().all.into(),
                    Action::SelectAll,
                    shown.saturating_sub(list.visible.conflicts) > checked,
                ))
                .child(add(
                    "clear-checks",
                    i18n::ui().clear.into(),
                    Action::Clear,
                    checked > 0,
                ))
                .child(add("stage-checked", text, Action::Stage, checked > 0));
        }
        bar.child(actions)
    }

    pub(super) fn pane_rows(
        &self,
        side: Side,
        empty_text: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let list = &self.browser.list;
        let pane = list.pane(side);
        if pane.is_empty() {
            let message = if self.browser.pending {
                i18n::ui().preparing_files
            } else if self.browser.view.filtered() {
                i18n::ui().no_matching_files
            } else {
                empty_text
            };
            return flex().w_full().overflow_hidden().child(empty(message));
        }
        let scroll = &self.file_scroll[side as usize];
        let id = if !list.split {
            "pending-files"
        } else if side == Side::Index {
            "staged-files"
        } else {
            "unstaged-files"
        };
        let generation = self.browser.generation;
        let rows = uniform_list(
            id,
            pane.len(),
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                if s.browser.generation != generation {
                    return Vec::new();
                }
                range
                    .filter_map(|i| s.pending_row(pane.start + i, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(scroll)
        .size_full();
        flex()
            .relative()
            .w_full()
            .overflow_hidden()
            .px(px(6.))
            .child(rows)
            .child(Scrollbar::vertical(scroll))
    }
}

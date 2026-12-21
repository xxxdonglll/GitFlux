use super::*;
use refs::Move;

pub(super) fn rebase_prompt(plan: &git_model::RebasePlan) -> String {
    let mut prompt = i18n::fmt!(
        rebase_warning,
        plan.branch,
        &plan.head[..8],
        plan.target,
        &plan.target_tip[..8]
    );
    if plan.commits.is_empty() {
        prompt.push_str(i18n::ui().no_unique_commits_the_current_branch_may);
    } else {
        prompt.push_str(i18n::ui().unique_commits_newest_first_git_may_skip);
        if plan.more {
            prompt.push_str(i18n::ui().showing_the_latest_200_the_rebase_covers);
        }
        for (id, title) in &plan.commits {
            prompt.push_str(&format!("\n{}   {title}", &id[..8]));
        }
    }
    prompt
}

impl Desktop {
    pub fn preview_rebase(&mut self, target: String, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy || self.form.is_some() || self.organizer.is_some() {
            return;
        }
        let generation = self.epoch.repo;
        self.busy = true;
        self.info(i18n::ui().checking_rebase_target_and_current_branch);
        engine::worker(
            cx,
            move || repo.plan_rebase(&target, &Cancel::default()),
            move |s, result, _| {
                if generation != s.epoch.repo {
                    return;
                }
                s.busy = false;
                match result {
                    Ok(plan) => {
                        let prompt = rebase_prompt(&plan);
                        s.info(i18n::ui().review_rebase_range);
                        s.ask(i18n::ui().confirm_rebase, prompt, Op::Rebase(plan.into()));
                    }
                    Err(e) => s.fail(format!("{e:#}")),
                }
            },
        );
        cx.notify();
    }
    pub fn begin_history_edit(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy || self.form.is_some() || self.organizer.is_some() {
            return;
        }
        self.busy = true;
        self.info(i18n::ui().checking_branches_and_remote_tracking_refs);
        engine::worker(
            cx,
            move || repo.local_history(&Cancel::default()),
            move |s, result, _| {
                s.busy = false;
                match result {
                    Ok(history) => {
                        s.info(i18n::ui().checked_local_tracking_refs_make_sure_you);
                        if history.commits.len() < 2 {
                            s.fail(i18n::ui().squash_or_reorder_requires_at_least_two);
                        } else {
                            s.organizer_scroll = Default::default();
                            s.organizer = Some(refs::Draft::new(history));
                        }
                    }
                    Err(error) => s.fail(format!("{error:#}")),
                }
            },
        );
        cx.notify();
    }
    fn review_history_edit(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.organizer else {
            return;
        };
        let Some(edit) = d.edit() else {
            return;
        };
        let original = &d.history.commits;
        let first = d
            .groups
            .iter()
            .enumerate()
            .take_while(|(i, g)| g.as_slice() == [*i])
            .count();
        let mut prompt = i18n::fmt!(
            rewrite_warning,
            d.history.branch,
            &original[first].id[..8],
            &original[original.len() - 1].id[..8],
            original.len() - first,
            d.groups.len() - first
        );
        prompt.push_str(i18n::ui().resulting_order_oldest_first);
        for (index, group) in d.groups.iter().enumerate().skip(first) {
            for &source in group {
                let commit = &original[source];
                prompt.push_str(&format!(
                    "\n{}   {}  {}",
                    index + 1,
                    &commit.id[..8],
                    commit.subject().chars().take(48).collect::<String>()
                ));
            }
        }
        self.ask(
            i18n::ui().confirm_local_rewrite,
            prompt,
            Op::Rewrite {
                plan: d.history.clone(),
                edit,
            },
        );
        cx.notify()
    }
    pub fn history_editor(&self, cx: &mut Context<Self>) -> Div {
        let Some(d) = self.organizer.as_ref() else {
            return div();
        };
        let n = d.groups.len();
        let rows = uniform_list(
            "local-order",
            n,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let d = s.organizer.as_ref()?;
                        let group = d.groups.get(i)?;
                        let first = &d.history.commits[group[0]];
                        let mut line = row()
                            .h(px(44.))
                            .w_full()
                            .gap(px(7.))
                            .px(px(10.))
                            .border_b_1()
                            .border_color(rgb(palette().border))
                            .hover(|v| v.bg(rgb(palette().panel)))
                            .child(
                                div()
                                    .w(px(27.))
                                    .text_color(rgb(palette().muted))
                                    .child((i + 1).to_string()),
                            )
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_color(rgb(palette().link))
                                    .child(first.id[..8].to_string()),
                            )
                            .child(ellipsis(first.subject().to_owned()).flex_1());
                        if group.len() > 1 {
                            line = line.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(palette().link))
                                    .child(i18n::fmt!(total, group.len())),
                            );
                        }
                        for (id, label, action, enabled) in [
                            ("up", i18n::ui().up, Move::Up, i > 0),
                            ("down", i18n::ui().down, Move::Down, i + 1 < n),
                            ("fold", i18n::ui().squash_into_previous, Move::Fold, i > 0),
                        ] {
                            line = line.child(
                                button((id, i), label, false)
                                    .px(px(8.))
                                    .when(!enabled, |b| b.opacity(0.35))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if enabled && let Some(d) = &mut s.organizer {
                                            d.change(i, action);
                                            let next =
                                                if action == Move::Down { i + 1 } else { i - 1 };
                                            s.organizer_scroll
                                                .scroll_to_item(next, ScrollStrategy::Nearest);
                                            cx.notify()
                                        }
                                    })),
                            );
                        }
                        Some(line)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.organizer_scroll)
        .size_full();
        let title = i18n::fmt!(commits, d.history.branch, d.history.commits.len(), n);
        let info = i18n::fmt!(
            rewrite_order_hint,
            d.history.upstream.trim_start_matches("refs/remotes/")
        );
        let body =
            col()
                .w(px(760.))
                .h(px(490.))
                .max_h(relative(0.96))
                .rounded(px(11.))
                .border_1()
                .border_color(rgb(palette().border))
                .bg(rgb(palette().surface))
                .shadow_lg()
                .p(px(20.))
                .gap(px(11.))
                .child(
                    row()
                        .gap(px(9.))
                        .child(icon("git-commit-horizontal", 20., palette().link))
                        .child(
                            div()
                                .text_size(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(i18n::ui().organize_title),
                        )
                        .child(flex())
                        .child(ellipsis(title).text_color(rgb(palette().muted))),
                )
                .child(ellipsis(info).text_color(rgb(palette().muted)))
                .child(
                    flex()
                        .relative()
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(palette().border))
                        .child(rows)
                        .child(Scrollbar::vertical(&self.organizer_scroll)),
                )
                .child(
                    row()
                        .gap(px(8.))
                        .child(
                            button("reset-order", i18n::ui().reset_order, false).on_click(
                                cx.listener(|s, _, _, cx| {
                                    if let Some(d) = &mut s.organizer {
                                        d.reset();
                                        cx.notify()
                                    }
                                }),
                            ),
                        )
                        .child(flex())
                        .child(button("discard-order", i18n::ui().cancel, false).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.organizer = None;
                                cx.notify()
                            }),
                        ))
                        .child(
                            button("apply-order", i18n::ui().review_changes, true)
                                .when(!d.changed(), |b| b.opacity(0.45))
                                .on_click(cx.listener(|s, _, _, cx| s.review_history_edit(cx))),
                        ),
                );
        row()
            .absolute()
            .inset_0()
            .top(px(layout::TITLE))
            .occlude()
            .justify_center()
            .bg(rgba(palette().scrim))
            .child(body)
    }
}

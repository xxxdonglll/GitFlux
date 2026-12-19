use super::*;
use git_model::HistoryEdit;
use refs::Move;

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
        self.info("正在核对变基目标与当前分支…");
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
                        let mut prompt = format!(
                            "{} ({})  →  {} ({})\n\n变基可能改写已推送的历史。确认后先备份原提交，可从侧栏「历史备份」新建恢复分支。遇到冲突可解决后继续或中止。\n\n",
                            plan.branch,
                            &plan.head[..8],
                            plan.target,
                            &plan.target_tip[..8]
                        );
                        if plan.commits.is_empty() {
                            prompt.push_str("当前分支没有独有提交，可能快进或保持不变。");
                        } else {
                            prompt.push_str("当前分支独有的提交（从新到旧）。Git 可能跳过等价改动或展开合并提交。\n");
                            if plan.more {
                                prompt.push_str("仅显示最近 200 条，变基仍作用于完整范围。\n");
                            }
                            for (id, title) in &plan.commits {
                                prompt.push_str(&format!("\n{}   {title}", &id[..8]));
                            }
                        }
                        s.info("请核对变基范围");
                        s.ask("确认变基", prompt, Op::Rebase(plan.into()));
                    }
                    Err(e) => s.fail(format!("{e:#}")),
                }
            },
        );
        cx.notify();
    }
    pub fn begin_history_edit(&mut self, undo: bool, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy || self.form.is_some() || self.organizer.is_some() {
            return;
        }
        self.busy = true;
        self.info("正在核对分支和远端跟踪引用…");
        engine::worker(
            cx,
            move || repo.local_history(&Cancel::default()),
            move |s, result, _| {
                s.busy = false;
                match result {
                    Ok(history) => {
                        s.info("已按本地远端跟踪引用核对，请先确认已抓取最新远端");
                        if undo {
                            let Some(tip) = history.commits.last() else {
                                return;
                            };
                            let prompt = format!(
                                "分支 {}   ·   {}  {}\n\n将分支退回 {}。文件和暂存区内容保持原样，撤销的改动会出现在暂存区。依据本地 {} 判断，请确认已抓取最新远端。\n\n可从侧栏「历史备份」恢复原提交。",
                                history.branch,
                                &tip.id[..8],
                                tip.subject().chars().take(75).collect::<String>(),
                                &tip.parent[..8],
                                history.upstream.trim_start_matches("refs/remotes/")
                            );
                            s.ask(
                                "撤销最后一次未推送提交",
                                prompt,
                                Op::Rewrite {
                                    plan: history.into(),
                                    edit: HistoryEdit::Undo,
                                },
                            );
                        } else if history.commits.len() < 2 {
                            s.fail("压缩或重排至少需要两个连续的未推送提交");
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
        let mut prompt = format!(
            "将改写 {} 上从 {} 到 {} 的 {} 条提交，生成 {} 条。\n\n压缩时保留每组首条提交的作者，合并组内说明。若重放冲突或最终文件内容不一致，将停止更新。\n\n原提交可在「历史备份」中恢复为新分支。",
            d.history.branch,
            &original[first].id[..8],
            &original[original.len() - 1].id[..8],
            original.len() - first,
            d.groups.len() - first
        );
        prompt.push_str("\n\n生成顺序（从旧到新）");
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
            "确认整理本地提交",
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
                            .border_color(rgb(EDGE))
                            .hover(|v| v.bg(rgb(SOFT)))
                            .child(
                                div()
                                    .w(px(27.))
                                    .text_color(rgb(MUTED))
                                    .child((i + 1).to_string()),
                            )
                            .child(
                                div()
                                    .font_family("Consolas")
                                    .text_color(rgb(BLUE))
                                    .child(first.id[..8].to_string()),
                            )
                            .child(ellipsis(first.subject().to_owned()).flex_1());
                        if group.len() > 1 {
                            line = line.child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(BLUE))
                                    .child(format!("合计 {} 条", group.len())),
                            );
                        }
                        for (id, label, action, enabled) in [
                            ("up", "上移", Move::Up, i > 0),
                            ("down", "下移", Move::Down, i + 1 < n),
                            ("fold", "压入上一条", Move::Fold, i > 0),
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
        let title = format!(
            "{}    ·    {} 条提交 → {} 条",
            d.history.branch,
            d.history.commits.len(),
            n
        );
        let info = format!(
            "按从旧到新排列。仅依据本地 {} 等跟踪引用判断，请先确认已抓取最新远端。",
            d.history.upstream.trim_start_matches("refs/remotes/")
        );
        let body = col()
            .w(px(760.))
            .h(px(490.))
            .rounded(px(6.))
            .bg(rgb(PAPER))
            .shadow_lg()
            .p(px(20.))
            .gap(px(11.))
            .child(
                row()
                    .gap(px(9.))
                    .child(icon("git-commit-horizontal", 20., BLUE))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("整理本地提交"),
                    )
                    .child(flex())
                    .child(ellipsis(title).text_color(rgb(MUTED))),
            )
            .child(ellipsis(info).text_color(rgb(MUTED)))
            .child(
                flex()
                    .relative()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(EDGE))
                    .child(rows)
                    .child(Scrollbar::vertical(&self.organizer_scroll)),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(
                        button("reset-order", "还原顺序", false).on_click(cx.listener(
                            |s, _, _, cx| {
                                if let Some(d) = &mut s.organizer {
                                    d.reset();
                                    cx.notify()
                                }
                            },
                        )),
                    )
                    .child(flex())
                    .child(button("discard-order", "取消", false).on_click(cx.listener(
                        |s, _, _, cx| {
                            s.organizer = None;
                            cx.notify()
                        },
                    )))
                    .child(
                        button("apply-order", "确认变更…", true)
                            .when(!d.changed(), |b| b.opacity(0.45))
                            .on_click(cx.listener(|s, _, _, cx| s.review_history_edit(cx))),
                    ),
            );
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(rgba(0x15274452))
            .child(body)
    }
}

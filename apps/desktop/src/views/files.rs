use super::*;
use gpui_kit::component::diff::{DiffAnnotation, DiffHunkSeparator, DiffLinePosition, DiffSide};

fn badge(code: char) -> Div {
    let b = row()
        .flex_shrink_0()
        .size(px(14.))
        .rounded(px(3.))
        .justify_center()
        .bg(rgb(workspace::status_color(code)))
        .text_color(rgb(palette().on_fill))
        .text_size(px(11.))
        .font_weight(FontWeight::BOLD);
    if code == 'M' {
        b.child(icon("pencil", 11., palette().on_fill))
    } else {
        b.child(code.to_string())
    }
}
impl Desktop {
    fn entries(&self, side: Side) -> &[Change] {
        match side {
            Side::Index => &self.status.staged,
            Side::Worktree => &self.status.unstaged,
            Side::Commit => &self.details.files,
        }
    }
    pub(super) fn file_list(&self, side: Side, cx: &mut Context<Self>) -> Div {
        let n = if side == Side::Commit {
            if self.page == Page::Stash {
                self.entries(side).len()
            } else {
                self.detail_files.list.count
            }
        } else {
            self.browser.lists[side as usize].rows.len()
        };
        let key = match side {
            Side::Index => "staged",
            Side::Worktree => "unstaged",
            Side::Commit => "changed",
        };
        if n == 0 {
            return flex().child(empty(
                if (self.browser.pending && side != Side::Commit)
                    || (side == Side::Commit && self.detail_files.pending)
                {
                    "正在整理文件…"
                } else if self.entries(side).is_empty() {
                    "没有文件"
                } else {
                    "没有匹配的文件"
                },
            ));
        }
        let list = uniform_list(
            key,
            n,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let layout = if side == Side::Commit {
                            workspace::FileLayout::Single
                        } else {
                            s.browser.view.layout
                        };
                        let (file_index, depth) = if side == Side::Commit {
                            if s.page == Page::Stash {
                                (i, 0)
                            } else {
                                match s.detail_files.list.rows.get(i)? {
                                    workspace::FileRow::File { index, .. } => (*index, 0),
                                    _ => return None,
                                }
                            }
                        } else {
                            match s.browser.lists[side as usize].rows.get(i)? {
                                workspace::FileRow::Folder {
                                    path,
                                    depth,
                                    closed,
                                } => {
                                    let folder = path.clone();
                                    let menu_folder = path.clone();
                                    return Some(
                                        row()
                                            .id((key, i))
                                            .h(px(24.))
                                            .w_full()
                                            .gap(px(5.))
                                            .pl(px(8. + (*depth).min(10) as f32 * 14.))
                                            .cursor_pointer()
                                            .hover(|r| r.bg(rgb(palette().hover)))
                                            .child(icon(
                                                if *closed {
                                                    "chevron-right"
                                                } else {
                                                    "chevron-down"
                                                },
                                                13.,
                                                palette().muted,
                                            ))
                                            .child(icon(
                                                if *closed { "folder" } else { "folder-open" },
                                                15.,
                                                palette().folder,
                                            ))
                                            .child(
                                                ellipsis(workspace::leaf(path).to_string())
                                                    .flex_1(),
                                            )
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                                    s.popup(
                                                        context_menu::Target::Folder(
                                                            side,
                                                            menu_folder.clone(),
                                                        ),
                                                        e.position,
                                                        cx,
                                                    )
                                                }),
                                            )
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                s.focus.focus(w, cx);
                                                s.toggle_folder(side, &folder, cx)
                                            })),
                                    );
                                }
                                workspace::FileRow::File { index, depth } => (*index, *depth),
                            }
                        };
                        let f = s.entries(side).get(file_index)?;
                        let selected = if s.files_selected.count(side) > 0 {
                            s.files_selected.includes(f)
                        } else {
                            s.selected.as_ref() == Some(f)
                        };
                        let file = f.clone();
                        let mut line = row()
                            .id((key, i))
                            .w_full()
                            .h(px(layout::FILE_ROW))
                            .gap(px(8.))
                            .px(px(10.))
                            .pl(px(10. + depth.min(10) as f32 * 14.))
                            .cursor_pointer()
                            .when(selected, |d| {
                                d.bg(rgb(palette().file_active))
                                    .border_1()
                                    .border_color(rgb(palette().focus))
                            })
                            .when(!selected, |d| d.hover(|d| d.bg(rgb(palette().hover))))
                            .child(badge(f.code))
                            .child(
                                ellipsis(if layout != workspace::FileLayout::Single {
                                    workspace::leaf(&f.path).into()
                                } else {
                                    f.path.clone()
                                })
                                .flex_1()
                                .text_size(px(12.)),
                            );
                        if layout == workspace::FileLayout::Columns {
                            let parent = f.path.rsplit_once('/').map_or("·", |(dir, _)| dir);
                            line = line.child(
                                ellipsis(parent.to_owned())
                                    .flex_1()
                                    .border_l_1()
                                    .border_color(rgb(palette().border))
                                    .pl(px(6.))
                                    .text_size(px(12.))
                                    .text_color(rgb(palette().muted)),
                            );
                        }
                        if side != Side::Commit {
                            let path = f.clone();
                            line = line.child(
                                row()
                                    .id((if side == Side::Index { "-" } else { "+" }, i))
                                    .size(px(17.))
                                    .bg(rgb(palette().raised))
                                    .rounded_sm()
                                    .justify_center()
                                    .hover(|d| d.bg(rgb(palette().surface)))
                                    .child(icon(
                                        if side == Side::Index { "minus" } else { "plus" },
                                        15.,
                                        palette().link,
                                    ))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        cx.stop_propagation();
                                        s.stage_file(path.clone(), cx)
                                    })),
                            );
                        }
                        let context = file.clone();
                        line = line.on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                s.popup(context_menu::Target::File(context.clone()), e.position, cx)
                            }),
                        );
                        Some(line.on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                            s.focus.focus(w, cx);
                            if e.click_count() >= 2 && side != Side::Commit {
                                s.stage_file(file.clone(), cx)
                            } else {
                                if side == Side::Commit {
                                    s.preview(Some(file.clone()), cx)
                                } else {
                                    let modifiers = e.modifiers();
                                    s.select_file(side, i, modifiers.control, modifiers.shift, cx)
                                }
                            }
                        })))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.file_scroll[side as usize])
        .size_full();
        flex()
            .relative()
            .w_full()
            .overflow_hidden()
            .child(list)
            .child(Scrollbar::vertical(&self.file_scroll[side as usize]))
    }
    pub(crate) fn stage_file(&mut self, f: Change, cx: &mut Context<Self>) {
        if f.code == 'U' {
            self.conflict_action(&f.path, "mark", cx);
            cx.notify()
        } else if f.side == Side::Index {
            self.run(Op::Unstage(vec![f]), cx)
        } else if f.side == Side::Worktree {
            self.run(Op::Stage(vec![f]), cx)
        }
    }
    pub(super) fn diff_panel(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        if self.page == Page::Files && self.browser.pending {
            return flex().h_full().child(empty("正在整理文件…"));
        }
        let Some(f) = &self.selected else {
            return flex().h_full().child(empty("选择一个文件查看差异"));
        };
        let mut top = row()
            .flex_shrink_0()
            .px(px(6.))
            .h(px(30.))
            .gap(px(7.))
            .bg(rgb(palette().panel))
            .border_b_1()
            .border_color(rgb(palette().border))
            .child(badge(f.code))
            .child(
                ellipsis(if let Some(old) = &f.old_path {
                    format!("{old} → {}", f.path)
                } else {
                    f.path.clone()
                })
                .flex_1()
                .font_weight(FontWeight::MEDIUM),
            );
        if !self.patch_info.starts.is_empty() && self.summary.is_empty() && self.blame.is_none() {
            top = top.child(
                row()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_color(rgb(palette().success))
                            .child(format!("+{}", self.patch_info.added)),
                    )
                    .child(
                        div()
                            .text_color(rgb(palette().danger))
                            .child(format!("−{}", self.patch_info.deleted)),
                    ),
            );
        }
        let index = f.side == Side::Index;
        if let Some(lines) = &self.blame {
            let file = f.clone();
            top = top.child(
                button("back-diff", "返回差异", false)
                    .on_click(cx.listener(move |s, _, _, cx| s.preview(Some(file.clone()), cx))),
            );
            let mut view = col().flex_1().h_full().overflow_hidden().child(top);
            if lines.is_empty() {
                return view.child(empty(&self.summary));
            }
            let wide = f32::from(w.viewport_size().width) - self.sidebar - self.list_width > 680.;
            let list = uniform_list(
                "blame",
                lines.len(),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let l = s.blame.as_ref()?.get(i)?;
                            let oid = l.oid.clone();
                            let source = l.original_path.clone();
                            Some(
                                row()
                                    .id(("blame-row", i))
                                    .h(px(24.))
                                    .w_full()
                                    .text_size(px(12.))
                                    .cursor_pointer()
                                    .hover(|r| r.bg(rgb(palette().tint)))
                                    .child(
                                        cell(&oid[..8], 82.)
                                            .font_family("Consolas")
                                            .text_color(rgb(palette().link)),
                                    )
                                    .child(cell(&l.author, 102.).text_color(rgb(palette().muted)))
                                    .when(wide, |r| {
                                        r.child(
                                            cell(&l.summary, 152.).text_color(rgb(palette().muted)),
                                        )
                                    })
                                    .child(
                                        cell(
                                            &if i + 1 == l.original_line {
                                                (i + 1).to_string()
                                            } else {
                                                format!("{}←{}", i + 1, l.original_line)
                                            },
                                            82.,
                                        )
                                        .text_color(rgb(palette().muted)),
                                    )
                                    .child(
                                        ellipsis(l.text.clone()).font_family("Consolas").flex_1(),
                                    )
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.nav.source = Some((oid.to_string(), source.to_string()));
                                        s.jump(&oid, w, cx)
                                    })),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.blame_scroll)
            .size_full();
            view = view.child(
                row()
                    .px(px(10.))
                    .h(px(28.))
                    .bg(rgb(palette().panel))
                    .child("行号 ← 原行号 · 单击定位原提交及文件"),
            );
            return view.child(
                flex()
                    .relative()
                    .overflow_hidden()
                    .child(list)
                    .child(Scrollbar::vertical(&self.blame_scroll)),
            );
        }
        let narrow = f32::from(w.viewport_size().width) - self.sidebar - self.list_width < 445.;
        let mut controls = row().gap(px(if narrow { 3. } else { 6. })).flex_shrink_0();
        let pad = px(if narrow { 4. } else { 6. });
        use gpui_kit::component::diff::DiffMode;
        let split = self.diff.read(cx).mode() == DiffMode::Split;
        controls = controls.child(
            button("diff-mode", if split { "统一" } else { "并排" }, false)
                .px(pad)
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.diff.update(cx, |d, cx| {
                        d.set_selected_lines(None, cx);
                        d.set_mode(
                            if split {
                                DiffMode::Unified
                            } else {
                                DiffMode::Split
                            },
                            cx,
                        )
                    });
                    cx.notify()
                })),
        );
        if f.side == Side::Commit && !matches!(f.code, 'D' | '?') {
            controls = controls.child(
                button("blame", "按行审阅", false)
                    .px(pad)
                    .on_click(cx.listener(|s, _, _, cx| s.show_blame(cx))),
            );
        }
        if f.code != '?' {
            let path = f.path.clone();
            controls = controls.child(
                button("file-history", "文件历史", false)
                    .px(pad)
                    .on_click(cx.listener(move |s, _, w, cx| s.file_history(&path, w, cx))),
            );
        }
        if f.side != Side::Commit && f.code != 'U' {
            let file = f.clone();
            if self.summary.is_empty() && self.patch_info.can_stage_content(f) {
                let selected = file.clone();
                let original = self.raw.clone();
                controls = controls.child(
                    button(
                        "stage-lines",
                        if index {
                            "取消暂存行"
                        } else {
                            "暂存行"
                        },
                        false,
                    )
                    .px(pad)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let Some(lines) = s.diff.read(cx).selected_lines() else {
                            s.fail(
                                "请在差异左侧单击或拖选行号。替换内容需同时选中删除行和新增行。",
                            );
                            cx.notify();
                            return;
                        };
                        use gpui_kit::component::diff::DiffSide;
                        let point = |side: DiffSide, n| match side {
                            DiffSide::Original => git_model::Line::Old(n),
                            DiffSide::Modified => git_model::Line::New(n),
                        };
                        s.run(
                            Op::Lines {
                                file: selected.clone(),
                                original: original.clone(),
                                start: point(lines.side(), lines.start()),
                                end: point(lines.end_side(), lines.end()),
                            },
                            cx,
                        );
                    })),
                );
            }
            controls = controls.child(
                button(
                    "stage-one",
                    if index {
                        "取消暂存文件"
                    } else {
                        "暂存文件"
                    },
                    false,
                )
                .px(pad)
                .on_click(cx.listener(move |s, _, _, cx| s.stage_file(file.clone(), cx))),
            );
        }
        let header = if narrow {
            col()
                .flex_shrink_0()
                .child(top)
                .child(controls.h(px(36.)).px(px(6.)).bg(rgb(palette().panel)))
        } else {
            top.child(controls)
        };
        let mut view = col().flex_1().h_full().overflow_hidden().child(header);
        if f.code == 'U' {
            view = view.child(self.conflict_controls(f, cx));
        }
        if !self.summary.is_empty() {
            return view.child(
                flex().child(
                    div()
                        .p(px(18.))
                        .text_color(rgb(palette().muted))
                        .child(self.summary.clone()),
                ),
            );
        }
        let mut diff = Diff::new(&self.diff).header_visible(false).size_full();
        let inline = self.patch_info.can_stage_content(f)
            && self.patch_info.starts.len() <= 64
            && !self.patch_info.missing_newline
            && f.old_path.is_none()
            && !self.patch_info.mode_change
            && self.diff.read(cx).files().len() == 1;
        if inline {
            diff = self.hunk_actions(f, diff, cx);
        } else if self.patch_info.can_stage_content(f) {
            let mut actions = row()
                .id("hunks")
                .flex_shrink_0()
                .overflow_x_scroll()
                .px(px(10.))
                .gap(px(6.))
                .h(px(37.))
                .bg(rgb(palette().hunk))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(palette().muted))
                        .text_size(px(12.))
                        .child(if index {
                            "取消暂存区块"
                        } else {
                            "暂存区块"
                        }),
                );
            const PAGE_SIZE: usize = 6;
            let starts = &self.patch_info.starts;
            let pages = starts.len().div_ceil(PAGE_SIZE);
            if pages > 1 {
                let prev = self.hunk_page.saturating_sub(1);
                let next = (self.hunk_page + 1).min(pages - 1);
                actions = actions
                    .child(
                        button("prev-hunks", "‹", false)
                            .px(px(7.))
                            .when(prev == self.hunk_page, |b| b.opacity(0.4))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.hunk_page = prev;
                                cx.notify()
                            })),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .child(format!("{}/{}", self.hunk_page + 1, pages)),
                    )
                    .child(
                        button("next-hunks", "›", false)
                            .px(px(7.))
                            .when(next == self.hunk_page, |b| b.opacity(0.4))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.hunk_page = next;
                                cx.notify()
                            })),
                    );
            }
            for (i, start) in starts
                .iter()
                .enumerate()
                .skip(self.hunk_page * PAGE_SIZE)
                .take(PAGE_SIZE)
            {
                let label = format!("第 {start} 行");
                let file = f.clone();
                let original = self.raw.clone();
                let context_file = file.clone();
                let context_raw = original.clone();
                actions = actions.child(
                    button(("hunk", i), label, false)
                        .when(!index && self.patch_info.can_patch(), |b| {
                            b.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                    s.popup(
                                        context_menu::Target::Hunk(
                                            context_file.clone(),
                                            context_raw.clone(),
                                            i,
                                        ),
                                        e.position,
                                        cx,
                                    )
                                }),
                            )
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.run(
                                Op::Patch {
                                    file: file.clone(),
                                    original: original.clone(),
                                    hunks: vec![i],
                                },
                                cx,
                            )
                        })),
                );
            }
            if f.old_path.is_some() || self.patch_info.mode_change {
                actions = actions.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(12.))
                        .text_color(rgb(palette().muted))
                        .child("按行或区块仅处理内容，保留文件名和权限"),
                );
            }
            if self.patch_info.missing_newline {
                actions = actions.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(12.))
                        .text_color(rgb(palette().muted))
                        .child("末行无换行符，替换时请同时选中两侧"),
                );
            }
            view = view.child(actions)
        }
        view.child(flex().w_full().overflow_hidden().child(diff))
    }
    fn hunk_actions(&self, file: &Change, diff: Diff, cx: &mut Context<Self>) -> Diff {
        let original = self.raw.clone();
        let f = file.clone();
        let index = f.side == Side::Index;
        let path = self.diff.read(cx).files()[0].path().clone();
        let markers = self.patch_info.ends.iter().enumerate().map(|(i, end)| {
            let (side, n) = match *end {
                git_model::Line::Old(n) => (DiffSide::Original, n),
                git_model::Line::New(n) => (DiffSide::Modified, n),
            };
            DiffAnnotation::line(
                ("hunk-action", i),
                DiffLinePosition::new(path.clone(), side, n),
            )
        });
        let weak = cx.weak_entity();
        let generation = self.epoch.diff;
        let starts = self.patch_info.starts.clone();
        diff.hunk_separator(DiffHunkSeparator::Simple)
            .annotations(markers)
            .render_annotation(move |annotation, _, _| {
                let ElementId::NamedInteger(_, num) = annotation.id() else {
                    return row();
                };
                let i = *num as usize;
                let Some(&start) = starts.get(i) else {
                    return row();
                };
                let end = annotation.position().map_or(start, |p| p.line());
                let target = f.clone();
                let patch = original.clone();
                let view = weak.clone();
                let label = if start > 0 && end >= start {
                    format!("块 {} · 第 {start}–{end} 行", i + 1)
                } else {
                    format!("块 {}", i + 1)
                };
                let strip = row()
                    .w_full()
                    .h(px(27.))
                    .px(px(5.))
                    .gap(px(5.))
                    .bg(rgb(palette().panel))
                    .child(
                        ellipsis(label)
                            .text_size(px(11.))
                            .text_color(rgb(palette().muted))
                            .flex_1(),
                    )
                    .child(
                        button(
                            ("stage-block", i),
                            if index {
                                "取消暂存区块"
                            } else {
                                "暂存区块"
                            },
                            false,
                        )
                        .px(px(5.))
                        .h(px(22.))
                        .text_size(px(12.))
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |s, cx| {
                                if generation == s.epoch.diff && !s.busy && s.form.is_none() {
                                    s.run(
                                        Op::Patch {
                                            file: target.clone(),
                                            original: patch.clone(),
                                            hunks: vec![i],
                                        },
                                        cx,
                                    );
                                }
                            });
                        }),
                    );
                if index {
                    return strip;
                }
                let target = f.clone();
                let patch = original.clone();
                let view = weak.clone();
                strip.child(
                    button(("discard-block", i), "丢弃区块", false)
                        .px(px(5.))
                        .h(px(22.))
                        .text_size(px(12.))
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |s, cx| {
                                if generation == s.epoch.diff && !s.busy && s.form.is_none() {
                                    s.discard(target.clone(), patch.clone(), Some(i));
                                    cx.notify();
                                }
                            });
                        }),
                )
            })
    }
    fn file_filters(&self, cx: &mut Context<Self>) -> Div {
        let view = &self.browser.view;
        let mut bar = row()
            .w_full()
            .h(px(29.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(7.))
            .bg(rgb(palette().panel))
            .border_b_1()
            .border_color(rgb(palette().border));
        for (id, label, action) in [
            (
                "status-filter",
                view.filter.label(),
                context_menu::Target::Filter,
            ),
            (
                "status-layout",
                view.layout.label(),
                context_menu::Target::Layout,
            ),
            (
                "status-order",
                view.order.label(),
                context_menu::Target::Sort,
            ),
        ] {
            bar = bar.child(
                button(id, label, false)
                    .h(px(24.))
                    .px(px(8.))
                    .child(icon("chevron-down", 13., palette().muted))
                    .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                        s.popup(action.clone(), e.position(), cx)
                    })),
            );
        }
        bar.child(flex()).child(
            div()
                .min_w(px(120.))
                .w(px(248.))
                .child(Input::new(&self.browser.input).small().cleanable(true)),
        )
    }
    pub(crate) fn apply_selected(&mut self, side: Side, cx: &mut Context<Self>) {
        if self.busy || self.browser.pending || self.page != Page::Files || side == Side::Commit {
            return;
        }
        let marked: Vec<_> = self.browser.lists[side as usize]
            .visible(self.entries(side))
            .filter(|f| self.files_selected.includes(f))
            .cloned()
            .collect();
        if !marked.is_empty() {
            self.run(
                if side == Side::Index {
                    Op::Unstage(marked)
                } else {
                    Op::Stage(marked)
                },
                cx,
            )
        }
    }
    pub(super) fn files_view(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let mut files = col().w(px(self.list_width)).flex_shrink_0().h_full();
        let compact = self.list_width < 386.;
        for (side, label, title, id) in [
            (Side::Index, "已暂存文件", "取消所有暂存", "unstageall"),
            (Side::Worktree, "未暂存文件", "暂存所有", "stageall"),
        ] {
            let total = self.entries(side).len();
            let n = self.browser.lists[side as usize].count;
            let narrow = self.browser.view.narrow(side);
            let count = if narrow {
                format!("{n}/{total}")
            } else {
                n.to_string()
            };
            let title = if narrow {
                if side == Side::Index {
                    "取消可见暂存"
                } else {
                    "暂存可见"
                }
            } else {
                title
            };
            let selected = self.files_selected.count(side);
            files = files
                .child(
                    row()
                        .px(px(10.))
                        .flex_shrink_0()
                        .h(px(30.))
                        .bg(rgb(palette().panel))
                        .border_b_1()
                        .border_color(rgb(palette().border))
                        .child(
                            ellipsis(format!(
                                "{}  ({count} 文件)",
                                if compact {
                                    if side == Side::Index {
                                        "暂存区"
                                    } else {
                                        "工作区"
                                    }
                                } else {
                                    label
                                }
                            ))
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            button(id, title, false)
                                .px(px(5.))
                                .h(px(24.))
                                .when(n == 0, |b| b.opacity(0.45))
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    if n > 0 {
                                        s.trigger(id, w, cx)
                                    }
                                })),
                        )
                        .when(!self.browser.pending && (selected > 0 || !compact), |r| {
                            r.child(
                                button(
                                    ("stage-selected", side as usize),
                                    if compact {
                                        if side == Side::Index {
                                            "取消选定".into()
                                        } else {
                                            "暂存所选".into()
                                        }
                                    } else if selected == 0 {
                                        if side == Side::Index {
                                            "取消选定暂存".into()
                                        } else {
                                            "暂存所选".into()
                                        }
                                    } else if side == Side::Index {
                                        format!("取消选定暂存 ({selected})")
                                    } else {
                                        format!("暂存所选 ({selected})")
                                    },
                                    selected > 0,
                                )
                                .px(px(5.))
                                .h(px(24.))
                                .when(selected == 0, |r| r.opacity(0.45))
                                .on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        if s.busy || selected == 0 {
                                            return;
                                        }
                                        s.apply_selected(side, cx);
                                    },
                                )),
                            )
                        }),
                )
                .child(self.file_list(side, cx))
                .child(divider());
        }
        let mut view = col().flex_1().h_full().child(self.file_filters(cx));
        if self.status.operation.is_some() || self.status.conflicts > 0 {
            view = view.child(self.operation_banner(cx));
        }
        let enabled = self.can_commit();
        let total = self.status.staged.len();
        let hidden = total.saturating_sub(self.browser.lists[0].count);
        let alert = self.status.conflicts > 0 || hidden > 0;
        let scope = if self.status.conflicts > 0 {
            format!("{} 个冲突待解决", self.status.conflicts)
        } else if self.status.operation.is_some() {
            format!("已暂存 {total} 个文件，请使用顶部「继续」完成当前操作")
        } else if hidden > 0 {
            format!("已暂存 {total} 个文件（含 {hidden} 个隐藏项）")
        } else {
            format!("已暂存 {total} 个文件")
        };
        view.child(
            row()
                .flex_1()
                .min_h_0()
                .items_start()
                .child(files)
                .child(self.splitter(3, cx))
                .child(self.diff_panel(w, cx)),
        )
        .child(divider())
        .child(
            col()
                .flex_shrink_0()
                .px(px(10.))
                .pt(px(11.))
                .pb(px(8.))
                .gap(px(4.))
                .bg(rgb(palette().panel))
                .child(
                    row()
                        .gap(px(7.))
                        .h(px(23.))
                        .child(
                            row()
                                .size(px(23.))
                                .justify_center()
                                .bg(rgb(palette().avatar))
                                .child(icon("user", 19., palette().on_fill)),
                        )
                        .child(
                            ellipsis(self.author_line.clone().unwrap_or_default())
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_1(),
                        )
                        .child(
                            button("author-edit", "提交身份…", false)
                                .h(px(23.))
                                .px(px(7.))
                                .on_click(cx.listener(|s, _, w, cx| s.trigger("repo-user", w, cx))),
                        ),
                )
                .child(
                    div().pl(px(30.)).child(
                        Textarea::new(&self.draft)
                            .h(px(if f32::from(w.viewport_size().height) < 720. {
                                43.
                            } else {
                                54.
                            }))
                            .disabled(self.busy),
                    ),
                )
                .child(
                    row()
                        .gap(px(7.))
                        .child(
                            row()
                                .id("amend")
                                .gap(px(6.))
                                .cursor_pointer()
                                .child(icon(
                                    if self.amend.is_some() {
                                        "square-check"
                                    } else {
                                        "square"
                                    },
                                    15.,
                                    palette().link,
                                ))
                                .child("修改最后一次提交")
                                .when(self.status.head.is_none() || self.busy, |r| r.opacity(0.5))
                                .on_click(cx.listener(|s, _, w, cx| s.toggle_amend(w, cx))),
                        )
                        .child(
                            ellipsis(format!("{scope} · 提交至 {}", self.status.branch))
                                .flex_1()
                                .text_color(rgb(if alert {
                                    palette().warning
                                } else {
                                    palette().muted
                                })),
                        )
                        .child(
                            button("commit-button", "提交", true)
                                .w(px(70.))
                                .h(px(25.))
                                .when(!enabled, |d| d.opacity(0.5))
                                .on_click(cx.listener(|s, _, _, cx| s.submit_commit(cx))),
                        ),
                ),
        )
    }
}

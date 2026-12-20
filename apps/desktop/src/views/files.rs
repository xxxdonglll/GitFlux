use super::*;
mod pending;
use gpui_kit::component::diff::{DiffAnnotation, DiffHunkSeparator, DiffLinePosition, DiffSide};

fn badge(code: char) -> Div {
    let p = palette();
    let color = match code {
        'A' => p.success,
        'M' => p.warning,
        'U' | 'D' => p.danger,
        '?' | 'R' => p.remote,
        _ => p.link,
    };
    row()
        .flex_shrink_0()
        .size(px(16.))
        .rounded(px(4.))
        .justify_center()
        .bg(rgba((color << 8) | 0x18))
        .text_color(rgb(color))
        .font_family("Consolas")
        .text_size(px(12.))
        .font_weight(FontWeight::BOLD)
        .child(code.to_string())
}

/// Keep the filename visible when deep parent directories have to be truncated.
fn file_label(path: &str, tree: bool) -> Div {
    let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
    row()
        .flex_1()
        .min_w_0()
        .gap(px(7.))
        .text_size(px(12.))
        .overflow_hidden()
        .child(
            ellipsis(name.to_owned())
                .flex_shrink_0()
                .max_w(relative(1.0)),
        )
        .when(!tree && !dir.is_empty(), |r| {
            r.child(
                ellipsis(dir.to_owned())
                    .text_size(px(11.))
                    .text_color(rgb(palette().muted)),
            )
        })
}
impl Desktop {
    pub(super) fn file_list(&self, cx: &mut Context<Self>) -> Div {
        let stash = self.page == Page::Stash;
        let n = if stash {
            self.details.files.len()
        } else {
            self.detail_files.list.count
        };
        if n == 0 {
            return flex().child(empty(if self.detail_files.pending && !stash {
                "正在整理文件…"
            } else if self.details.files.is_empty() {
                "没有文件"
            } else {
                "没有匹配的文件"
            }));
        }
        let scroll = &self.file_scroll[Side::Commit as usize];
        let list = uniform_list(
            "changed",
            n,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let f = if stash {
                            s.details.files.get(i)?
                        } else {
                            s.detail_files.list.file(&s.details.files, i)?
                        };
                        let selected = s.selected.as_ref() == Some(f);
                        let file = f.clone();
                        let context = f.clone();
                        Some(
                            row()
                                .id(("changed", i))
                                .rounded(px(6.))
                                .w_full()
                                .h(px(layout::FILE_ROW))
                                .gap(px(8.))
                                .px(px(10.))
                                .cursor_pointer()
                                .when(selected, |d| {
                                    d.bg(rgb(palette().file_active))
                                        .font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(!selected, |d| d.hover(|d| d.bg(rgb(palette().hover))))
                                .child(badge(f.code))
                                .child(file_label(&f.path, false))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                        s.popup(
                                            context_menu::Target::File(context.clone()),
                                            e.position,
                                            cx,
                                        )
                                    }),
                                )
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.focus.focus(w, cx);
                                    s.preview(Some(file.clone()), cx)
                                })),
                        )
                    })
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
            .child(list)
            .child(Scrollbar::vertical(scroll))
    }
    pub(crate) fn stage_file(&mut self, f: Change, cx: &mut Context<Self>) {
        if f.code == 'U' {
            self.conflict_action(&f.path, "mark", cx);
            cx.notify()
        } else if f.side == Side::Index {
            self.run(Op::Unstage(vec![f]), cx)
        } else if self.list_mode() && f.side == Side::Worktree {
            self.toggle_list_file(&f, cx)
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
        let sides = self.conflict_preview.as_ref().filter(|_| f.code == 'U');
        let paired = sides.filter(|v| v.visible);
        let mut top = row()
            .flex_shrink_0()
            .px(px(11.))
            .h(px(40.))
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
        if paired.is_none()
            && !self.patch_info.starts.is_empty()
            && self.summary.is_empty()
            && self.blame.is_none()
        {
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
        let narrow = f32::from(w.viewport_size().width) - self.sidebar - self.list_width < 445.
            && paired.is_none();
        let mut controls = row().gap(px(if narrow { 3. } else { 6. })).flex_shrink_0();
        let pad = px(if narrow { 4. } else { 6. });
        use gpui_kit::component::diff::DiffMode;
        let split = self.diff.read(cx).mode() == DiffMode::Split;
        if let Some(preview) = sides {
            controls = controls.child(
                button(
                    "conflict-view",
                    if preview.visible {
                        "查看工作区"
                    } else {
                        "对照双方"
                    },
                    false,
                )
                .px(pad)
                .on_click(cx.listener(|s, _, _, cx| {
                    if let Some(v) = &mut s.conflict_preview {
                        v.visible = !v.visible;
                    }
                    cx.notify()
                })),
            );
        }
        if paired.is_none() {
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
        }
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
                button("stage-one", self.file_action_label(f), false)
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
        let mut view = col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .child(header)
            .children(self.partial_tabs(f, cx));
        if f.code == 'U' {
            view = view.child(self.conflict_controls(f, cx));
            if let Some(preview) = paired {
                return view.child(
                    flex().overflow_hidden().child(
                        Diff::new(&preview.state)
                            .header_visible(false)
                            .soft_wrap(true)
                            .size_full(),
                    ),
                );
            }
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
        use workspace::FileLayout;
        let view = &self.browser.view;
        let mut bar = row()
            .w_full()
            .h(px(43.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(7.))
            .bg(rgb(palette().panel))
            .border_b_1()
            .border_color(rgb(palette().border))
            .child(
                button("status-filter", view.filter.label(), false)
                    .h(px(28.))
                    .px(px(8.))
                    .child(icon("chevron-down", 13., palette().muted))
                    .on_click(cx.listener(|s, e: &ClickEvent, _, cx| {
                        s.popup(context_menu::Target::Filter, e.position(), cx)
                    })),
            );
        for (id, label, layout) in [
            ("file-list", "列表", FileLayout::List),
            ("file-tree", "文件树", FileLayout::Tree),
        ] {
            bar = bar.child(
                choice(id, label, view.layout == layout)
                    .h(px(28.))
                    .w(px(62.))
                    .px(px(6.))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if s.browser.view.layout != layout {
                            s.focus.focus(w, cx);
                            s.browser.view.layout = layout;
                            s.change_view(cx);
                        }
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
    pub(super) fn files_view(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let files = self.pending_files(cx);
        let mut view = col().flex_1().h_full().child(self.file_filters(cx));
        if self.status.operation.is_some() || self.status.conflicts > 0 || self.ai.pull.is_some() {
            view = view.child(self.operation_banner(cx));
        }
        let enabled = self.can_commit();
        let total = self.status.staged.len();
        let hidden = total.saturating_sub(self.browser.list.visible.staged);
        let partial = self.browser.list.total.partial;
        let alert = self.status.conflicts > 0 || hidden > 0;
        let scope = if self.status.conflicts > 0 {
            format!("{} 个冲突待解决", self.status.conflicts)
        } else if self.status.operation.is_some() {
            format!("已暂存 {total} 个文件，请使用顶部「继续」完成当前操作")
        } else if self.browser.pending {
            "正在整理文件…".into()
        } else {
            let mut result = if partial > 0 {
                format!(
                    "已完整暂存 {} 个，部分暂存 {partial} 个",
                    total.saturating_sub(partial)
                )
            } else {
                format!("已暂存 {total} 个文件")
            };
            if hidden > 0 {
                result.push_str(&format!("（含 {hidden} 个隐藏项）"));
            }
            result
        };
        view = view
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(files)
                    .child(self.splitter(3, cx))
                    .child(self.diff_panel(w, cx)),
            )
            .child(divider());
        if self.status.conflicts > 0
            && f32::from(w.viewport_size().height) - self.header_height() < 510.
        {
            let expanded = self.expand_conflict_draft;
            view = view.child(
                row()
                    .id("conflict-draft")
                    .h(px(29.))
                    .px(px(12.))
                    .gap(px(7.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .bg(rgb(palette().panel))
                    .hover(|r| r.bg(rgb(palette().hover)))
                    .text_size(px(12.))
                    .child(icon(
                        if expanded {
                            "chevron-down"
                        } else {
                            "chevron-up"
                        },
                        14.,
                        palette().link,
                    ))
                    .child(if expanded {
                        "收起提交区"
                    } else {
                        "展开提交区"
                    })
                    .child(ellipsis(scope.clone()).text_color(rgb(palette().muted)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.expand_conflict_draft = !s.expand_conflict_draft;
                        cx.notify()
                    })),
            );
            if !expanded {
                return view;
            }
        }
        view.child(
            col()
                .flex_shrink_0()
                .px(px(10.))
                .pt(px(8.))
                .pb(px(8.))
                .gap(px(7.))
                .bg(rgb(palette().panel))
                .child(
                    row()
                        .gap(px(7.))
                        .h(px(26.))
                        .child(avatar(self.author_line.as_deref().unwrap_or_default()))
                        .child(
                            ellipsis(self.author_line.clone().unwrap_or_default())
                                .font_weight(FontWeight::SEMIBOLD)
                                .flex_1(),
                        )
                        .child(self.ai_draft_buttons(cx))
                        .child(
                            button("author-edit", "提交身份…", false)
                                .h(px(23.))
                                .px(px(7.))
                                .on_click(cx.listener(|s, _, w, cx| s.trigger("repo-user", w, cx))),
                        ),
                )
                .child(
                    div().child(
                        Textarea::new(&self.draft)
                            .h(px(if f32::from(w.viewport_size().height) < 720. {
                                43.
                            } else {
                                64.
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
                            button("undo-local", "撤销上次提交", false)
                                .child(icon("undo-2", 14., palette().muted))
                                .h(px(31.))
                                .when(!self.command_enabled("undo-local"), |d| d.opacity(0.5))
                                .on_click(
                                    cx.listener(|s, _, w, cx| s.trigger("undo-local", w, cx)),
                                ),
                        )
                        .child(
                            button("commit-button", "提交", true)
                                .child(icon("check", 15., palette().on_fill))
                                .w(px(80.))
                                .h(px(31.))
                                .when(!enabled, |d| d.opacity(0.5))
                                .on_click(cx.listener(|s, _, _, cx| s.submit_commit(cx))),
                        ),
                ),
        )
    }
}

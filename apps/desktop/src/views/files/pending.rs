//! Working tree and index share the same virtual list, but not patch buffers.
use super::*;
use workspace::{Check, FileLayout, FileRow};

impl Desktop {
    fn check_box(
        &self,
        index: Option<usize>,
        state: Check,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let generation = self.browser.generation;
        let p = palette();
        let filled = matches!(state, Check::All | Check::Mixed);
        let blocked = state == Check::Blocked || self.busy || self.browser.pending;
        let mark = row()
            .size(px(15.))
            .justify_center()
            .rounded(px(3.))
            .border_1()
            .border_color(rgb(if filled { p.primary } else { p.muted }))
            .bg(rgb(if filled { p.primary } else { p.surface }))
            .when(state == Check::All, |r| {
                r.child(icon("check", 13., p.on_fill))
            })
            .when(state == Check::Mixed, |r| {
                r.child(div().w(px(9.)).h(px(2.)).bg(rgb(p.on_fill)))
            })
            .when(state == Check::Blocked, |r| {
                r.child(icon("minus", 12., p.muted))
            });
        row()
            .id(("stage-check", index.map_or(0, |i| i + 1)))
            .flex_shrink_0()
            .justify_center()
            .size(px(22.))
            .rounded_sm()
            .child(mark)
            .when(blocked, |r| r.opacity(0.45))
            .when(!blocked, |r| {
                r.cursor_pointer().hover(|b| b.bg(rgb(p.hover)))
            })
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                if !blocked {
                    s.focus.focus(w, cx);
                    s.toggle_check(index, generation, cx)
                }
            }))
    }

    fn pending_row(&self, i: usize, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let list = &self.browser.list;
        let item = list.rows.get(i)?;
        let depth = match item {
            FileRow::Folder { depth, .. } | FileRow::File { depth, .. } => *depth,
        };
        let line = row()
            .id(("pending-row", i))
            .h(px(layout::FILE_ROW))
            .w_full()
            .pl(px(6. + depth.min(10) as f32 * 14.))
            .pr(px(7.))
            .gap(px(5.))
            .cursor_pointer();
        if let FileRow::Folder {
            path,
            closed,
            counts,
            ..
        } = item
        {
            let folder = path.clone();
            let menu = path.clone();
            return Some(
                line.hover(|d| d.bg(rgb(palette().hover)))
                    .child(self.check_box(Some(i), counts.check(), cx))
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
                        ellipsis(workspace::leaf(path).to_owned())
                            .flex_1()
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(palette().muted))
                            .child(if counts.partial > 0 {
                                format!(
                                    "部分暂存 {} · 全部暂存 {}/{}",
                                    counts.partial,
                                    counts.staged - counts.partial,
                                    counts.files
                                )
                            } else {
                                format!("{}/{}", counts.staged, counts.files)
                            }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            s.popup(context_menu::Target::Folder(menu.clone()), e.position, cx)
                        }),
                    )
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.focus.focus(w, cx);
                        s.toggle_folder(&folder, cx)
                    })),
            );
        }
        let entry = list.entry(i)?;
        let f = entry.primary(&self.status);
        let active = self.selected.as_ref().is_some_and(|sel| sel.path == f.path);
        let marked = if self.files_selected.count() > 0 {
            self.files_selected.includes(f)
        } else {
            active
        };
        let layout = self.browser.view.layout;
        let mut line = line
            .when(marked, |d| d.bg(rgb(palette().file_active)))
            .when(!marked, |d| d.hover(|d| d.bg(rgb(palette().hover))))
            .child(self.check_box(Some(i), entry.check(&self.status), cx))
            .child(badge(f.code))
            .child(
                ellipsis(if layout == FileLayout::Single {
                    f.path.clone()
                } else {
                    workspace::leaf(&f.path).to_owned()
                })
                .flex_1()
                .text_size(px(12.)),
            );
        if layout == FileLayout::Columns {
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
        if entry.partial() && self.list_width >= 320. {
            line = line.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(palette().link))
                    .child("部分暂存"),
            );
        }
        let menu = self
            .selected
            .as_ref()
            .filter(|_| active)
            .unwrap_or(f)
            .clone();
        let generation = self.browser.generation;
        Some(
            line.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    s.popup(context_menu::Target::File(menu.clone()), e.position, cx)
                }),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                if s.browser.generation != generation {
                    return;
                }
                s.focus.focus(w, cx);
                let m = e.modifiers();
                s.select_file(i, m.control, m.shift, cx)
            })),
        )
    }
    pub(super) fn pending_files(&self, cx: &mut Context<Self>) -> Div {
        let list = &self.browser.list;
        let n = list.matched.files;
        let count = if self.browser.view.filtered() {
            format!("{n}/{}", list.total.files)
        } else {
            n.to_string()
        };
        let selected = self.files_selected.count();
        let label = if self.browser.pending {
            "正在整理文件…".to_string()
        } else if selected > 1 {
            format!("已选 {selected} / {n}")
        } else {
            format!("未提交文件 ({count})")
        };
        let mut bar = row()
            .pl(px(6.))
            .pr(px(6.))
            .gap(px(5.))
            .h(px(30.))
            .flex_shrink_0()
            .bg(rgb(palette().panel))
            .border_b_1()
            .border_color(rgb(palette().border))
            .child(self.check_box(None, list.matched.check(), cx))
            .child(ellipsis(label).flex_1().font_weight(FontWeight::SEMIBOLD));
        let compact = self.list_width < 340.;
        let filter = self.browser.view.filtered();
        for (side, label) in [
            (
                Side::Worktree,
                if selected > 1 {
                    "暂存所选"
                } else if filter {
                    "暂存匹配"
                } else {
                    "暂存全部"
                },
            ),
            (
                Side::Index,
                if selected > 1 {
                    "取消所选暂存"
                } else if filter {
                    "取消匹配暂存"
                } else {
                    "取消全部暂存"
                },
            ),
        ] {
            let available = if side == Side::Index {
                list.matched.staged > 0
            } else {
                list.matched.check() != Check::All && list.matched.check() != Check::Blocked
            };
            if compact && side == Side::Worktree && selected <= 1 {
                continue;
            }
            let label = if compact && selected > 1 {
                if side == Side::Index {
                    "取消所选"
                } else {
                    "暂存所选"
                }
            } else {
                label
            };
            let disabled = self.busy || self.browser.pending || !available;
            bar = bar.child(
                button(("batch", side as usize), label, false)
                    .h(px(23.))
                    .px(px(5.))
                    .text_size(px(12.))
                    .when(disabled, |b| b.opacity(0.45))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if disabled {
                            return;
                        }
                        s.focus.focus(w, cx);
                        if selected > 1 {
                            s.apply_selected(side, cx)
                        } else {
                            s.batch_files(side, cx)
                        }
                    })),
            );
        }
        let contents = if list.rows.is_empty() {
            flex().child(empty(if self.browser.pending {
                "正在整理文件…"
            } else if list.total.files == 0 {
                "没有未提交的文件"
            } else {
                "没有匹配的文件"
            }))
        } else {
            let scroll = &self.file_scroll[Side::Worktree as usize];
            let rows = uniform_list(
                "pending-files",
                list.rows.len(),
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| s.pending_row(i, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(scroll)
            .size_full();
            flex()
                .relative()
                .w_full()
                .overflow_hidden()
                .child(rows)
                .child(Scrollbar::vertical(scroll))
        };
        col()
            .w(px(self.list_width))
            .flex_shrink_0()
            .h_full()
            .child(bar)
            .child(contents)
    }

    pub(super) fn partial_tabs(&self, f: &Change, cx: &mut Context<Self>) -> Option<Div> {
        if self.page != Page::Files {
            return None;
        }
        let entry = self.browser.list.entry(self.keys_state.file_row?)?;
        if !entry.partial() || entry.primary(&self.status).path != f.path {
            return None;
        }
        let mut tabs = row()
            .flex_shrink_0()
            .h(px(30.))
            .gap(px(4.))
            .px(px(6.))
            .bg(rgb(palette().panel))
            .border_b_1()
            .border_color(rgb(palette().border));
        let generation = self.browser.generation;
        for (side, title) in [(Side::Worktree, "未暂存"), (Side::Index, "已暂存")] {
            let file = entry.change(&self.status, side)?.clone();
            let active = f.side == side;
            tabs = tabs.child(
                button(("diff-side", side as usize), title, active)
                    .h(px(23.))
                    .px(px(10.))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if !active
                            && s.browser.generation == generation
                            && !s.busy
                            && s.selected.as_ref().is_some_and(|f| f.path == file.path)
                        {
                            s.focus.focus(w, cx);
                            s.preview(Some(file.clone()), cx)
                        }
                    })),
            );
        }
        Some(
            tabs.child(
                ellipsis("部分暂存")
                    .text_size(px(12.))
                    .text_color(rgb(palette().muted)),
            ),
        )
    }
}

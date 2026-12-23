use super::*;
use crate::navigation::HISTORY_ROW as ROW;
fn lane_color(index: usize) -> u32 {
    let colors = &palette().lanes;
    colors[index % colors.len()]
}

fn reference_icon(label: &str, local: bool) -> &'static str {
    if label.starts_with("tag: ") {
        "tag"
    } else if label == "HEAD" || label.starts_with("HEAD -> ") {
        "check"
    } else if label == "refs/stash" {
        "archive"
    } else if !local && label.contains('/') {
        "cloud"
    } else {
        "git-branch"
    }
}

fn graph(
    data: Arc<git_history::Row>,
    width: f32,
    lanes: usize,
    merge: bool,
    tint: u32,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            let step = ((width - 32.) / (lanes.saturating_sub(1).max(1) as f32)).min(13.);
            let xpos = |n: usize| bounds.origin.x + px(19. + step * n as f32);
            let mid = bounds.origin.y + px(ROW / 2.);
            for (segments, start, end) in [
                (&data.top, bounds.origin.y, mid),
                (&data.bottom, mid, bounds.bottom()),
            ] {
                for edge in segments {
                    let color = rgb(lane_color(edge.color));
                    if edge.a == edge.b {
                        // Most visible edges are straight. Avoid tessellating a path
                        // and resolve both ends to the same physical row boundary.
                        let scale = w.scale_factor();
                        let snap = |pos: Pixels| px((f32::from(pos) * scale).round() / scale);
                        let top = snap(start);
                        w.paint_quad(fill(
                            Bounds::new(
                                point(snap(xpos(edge.a) - px(1.)), top),
                                size(px((1.8 * scale).round() / scale), snap(end) - top),
                            ),
                            color,
                        ));
                        continue;
                    }
                    let mut path = PathBuilder::stroke(px(1.8));
                    path.move_to(point(xpos(edge.a), start));
                    path.line_to(point(xpos(edge.b), end));
                    if let Ok(p) = path.build() {
                        w.paint_path(p, color);
                    }
                }
            }
            let center = point(xpos(data.lane), mid);
            w.paint_quad(quad(
                Bounds::new(center - point(px(4.5), px(4.5)), size(px(9.), px(9.))),
                px(5.),
                if merge {
                    rgb(palette().surface)
                } else {
                    rgb(tint)
                },
                px(if merge { 2.5 } else { 1. }),
                if merge {
                    rgb(tint)
                } else {
                    rgb(palette().surface)
                },
                Default::default(),
            ));
        },
    )
    .w(px(width))
    .h(px(ROW))
    .flex_shrink_0()
}
#[derive(Clone, Copy)]
struct Columns {
    graph: f32,
    date: f32,
    author: f32,
    refs: f32,
}
impl Columns {
    fn new(space: f32, lanes: usize) -> Self {
        let narrow = space < 815.;
        Self {
            graph: (lanes as f32 * 13. + 16.).clamp(
                if narrow { 66. } else { 78. },
                if narrow { 100. } else { 190. },
            ),
            date: if narrow { 102. } else { 145. },
            author: if space >= 1200. {
                218.
            } else if narrow {
                92.
            } else {
                140.
            },
            refs: if space >= 1200. { 156. } else { 0. },
        }
    }
}
impl Desktop {
    fn commit_row(&mut self, i: usize, cols: Columns, cx: &mut Context<Self>) -> Stateful<Div> {
        let width = cols.graph;
        if i >= self.timeline.rows.len() {
            return row()
                .id("more")
                .h(px(ROW))
                .w_full()
                .justify_center()
                .text_color(rgb(palette().link))
                .cursor_pointer()
                .child(if self.reading {
                    i18n::ui().loading
                } else {
                    i18n::ui().load_more_commits
                })
                .on_click(cx.listener(|s, _, _, cx| s.load_history(true, cx)));
        }
        let (c, layout) = &self.timeline.rows[i];
        let selected =
            self.timeline.selected == Some(i) || self.compare_base.as_ref() == Some(&c.id);
        let tint = lane_color(layout.color);
        let mut line = row()
            .id(("commit", i))
            .w_full()
            .h(px(ROW))
            .line_height(px(18.))
            .relative()
            .min_w_0()
            .overflow_hidden()
            .cursor_pointer()
            .text_size(px(13.))
            .when(selected, |d| {
                d.bg(rgb(palette().row_active))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .w(px(3.))
                            .bg(rgb(palette().link)),
                    )
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!selected, |d| d.hover(|d| d.bg(rgb(palette().hover))))
            .child(
                div()
                    .w(px(width))
                    .h_full()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(graph(
                        layout.clone(),
                        width,
                        self.timeline.lanes,
                        c.parents.len() > 1,
                        tint,
                    )),
            );
        let mut msg = row()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(9.))
            .gap(px(5.))
            .overflow_hidden();
        let mut labels = row().min_w_0().gap(px(4.)).overflow_hidden();
        let mut refs = c.refs.split(", ").filter(|t| !t.is_empty()).peekable();
        let badged = refs.peek().is_some();
        for tag in refs.by_ref().take(if cols.refs > 0. { 2 } else { 1 }) {
            let glyph = reference_icon(tag, self.refs.branch_info.contains_key(tag));
            labels = labels.child(
                row()
                    .gap(px(4.))
                    .px(px(5.))
                    .rounded(px(5.))
                    .max_w(px(144.))
                    .h(px(20.))
                    .bg(rgba((tint << 8) | 0x10))
                    .child(icon(glyph, 11., tint))
                    .text_size(px(11.))
                    .text_color(rgb(tint))
                    .child(ellipsis(
                        tag.trim_start_matches("HEAD -> ")
                            .trim_start_matches("tag: ")
                            .to_owned(),
                    )),
            );
        }
        if refs.peek().is_some() {
            labels = labels.child(div().text_color(rgb(palette().muted)).child("…"))
        }
        if cols.refs > 0. {
            line = line.child(labels.w(px(cols.refs)).h_full().px(px(5.)).flex_shrink_0());
        } else if badged {
            msg = msg.child(labels.max_w(px(126.)))
        }
        let text = self
            .history_labels
            .labels(i, layout, c, cols.date < 120., cols.author >= 200.);
        line.child(msg.child(ellipsis(text.title).flex_1()))
            .child(
                row()
                    .w(px(cols.author))
                    .flex_shrink_0()
                    .gap(px(7.))
                    .px(px(9.))
                    .text_size(px(12.))
                    .when(cols.author >= 120., |r| r.child(avatar(&text.author)))
                    .child(ellipsis(text.author).flex_1()),
            )
            .child(
                owned_cell(text.date, cols.date)
                    .text_size(px(12.))
                    .text_color(rgb(palette().muted)),
            )
            .child(
                owned_cell(text.short_id, 92.)
                    .text_size(px(12.))
                    .font_family("Consolas")
                    .text_color(rgb(if selected {
                        palette().link
                    } else {
                        palette().muted
                    })),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    let Some((commit, _)) = s.timeline.rows.get(i) else {
                        return;
                    };
                    let oid = commit.id.clone();
                    if s.timeline.selected != Some(i) {
                        s.select_commit(i, cx);
                    }
                    s.popup(context_menu::Target::Commit(oid), e.position, cx)
                }),
            )
            .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                s.focus.focus(w, cx);
                if event.modifiers().control {
                    let base = s
                        .compare_base
                        .clone()
                        .or_else(|| s.timeline.selected().map(|c| c.id.clone()));
                    s.load_commit(i, base, cx)
                } else {
                    s.select_commit(i, cx)
                }
            }))
    }
    pub(super) fn log_view(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let px_height = self
            .history_height
            .min((f32::from(w.viewport_size().height) - layout::RESERVED).max(135.));
        let selected = self.timeline.selected();
        let space = f32::from(w.viewport_size().width) - self.sidebar;
        let cols = Columns::new(space, self.timeline.lanes);
        let width = cols.graph;
        let mut filters = row()
            .id("log-filters")
            .overflow_x_scroll()
            .gap(px(5.))
            .w_full()
            .h(px(layout::LOG_FILTERS))
            .px(px(10.))
            .when(self.page == Page::Search && space >= 860., |d| {
                d.child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex_shrink_0()
                        .mr(px(7.))
                        .child(i18n::ui().search),
                )
            })
            .border_b_1()
            .border_color(rgb(palette().border))
            .flex_shrink_0()
            .bg(rgb(palette().surface));
        if let Some(anchor) = &self.nav.anchor {
            filters = filters
                .child(
                    button("return-anchor", i18n::ui().back_to_list, false)
                        .on_click(cx.listener(|s, _, _, cx| s.leave_jump(cx))),
                )
                .child(
                    ellipsis(i18n::fmt!(trace_back_from, &anchor[..8]))
                        .text_color(rgb(palette().link)),
                );
        } else if self.page == Page::Search {
            for (i, scope) in history::SearchScope::ALL.into_iter().enumerate() {
                filters = filters.child(
                    choice(("search-scope", i), scope.label(), self.scope == scope)
                        .px(px(7.))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.scope = scope;
                            s.query.update(cx, |q, c| q.focus(w, c));
                            cx.notify();
                        })),
                );
            }
            filters = filters
                .child(
                    div()
                        .flex_1()
                        .min_w(px(110.))
                        .child(Input::new(&self.query).small().cleanable(true)),
                )
                .child(
                    choice(
                        "criteria",
                        i18n::ui().advanced_filters,
                        self.nav.criteria.active(),
                    )
                    .px(px(7.))
                    .on_click(cx.listener(|s, _, w, cx| s.trigger("criteria", w, cx))),
                )
                .child(
                    button("find", i18n::ui().search, true)
                        .on_click(cx.listener(|s, _, _, cx| s.find(cx))),
                )
                .child(button("reset", i18n::ui().back_to_history, false).on_click(
                    cx.listener(|s, _, _, cx| s.history_for(s.branch_filter.clone(), cx)),
                ));
        } else {
            filters = filters
                .child(
                    choice(
                        "filter-all",
                        i18n::ui().all_branches,
                        self.branch_filter.is_empty(),
                    )
                    .h(px(28.))
                    .px(px(6.))
                    .on_click(cx.listener(|s, _, _, cx| s.history_for(String::new(), cx))),
                )
                .child(
                    choice(
                        "filter-head",
                        i18n::ui().current_branch,
                        self.branch_filter == "HEAD",
                    )
                    .h(px(28.))
                    .px(px(6.))
                    .on_click(cx.listener(|s, _, _, cx| s.history_for("HEAD".into(), cx))),
                );
            if !self.branch_filter.is_empty() && self.branch_filter != "HEAD" {
                filters = filters
                    .child(ellipsis(self.branch_filter.clone()).text_color(rgb(palette().link)))
            }
        }
        if self.page == Page::History || space > 1130. {
            filters = filters.child(flex());
        }
        if space > 1130. {
            filters = filters.child(
                ellipsis(i18n::fmt!(loaded, self.timeline.rows.len()))
                    .text_color(rgb(palette().muted))
                    .text_size(px(12.)),
            );
        }
        if self.page == Page::History {
            filters = filters
                .child(
                    div()
                        .w(px(if space >= 850. { 210. } else { 160. }))
                        .flex_shrink_0()
                        .child(Input::new(&self.jump_input).small().cleanable(true)),
                )
                .child(
                    button("jump", i18n::ui().go_to, false)
                        .h(px(28.))
                        .px(px(9.))
                        .on_click(cx.listener(|s, _, _, cx| s.jump_to_input(cx))),
                );
        }
        let headers = row()
            .h(px(layout::LOG_COLUMNS))
            .bg(rgb(palette().panel))
            .flex_shrink_0()
            .text_size(px(12.))
            .text_color(rgb(palette().muted))
            .border_b_1()
            .border_color(rgb(palette().border))
            .child(cell(i18n::ui().graph, width).pl(px(16.)))
            .when(cols.refs > 0., |r| {
                r.child(cell(i18n::ui().branches_tags, cols.refs))
            })
            .child(div().flex_1().pl(px(9.)).child(i18n::ui().commit_message))
            .child(cell(i18n::ui().author, cols.author))
            .child(cell(i18n::ui().date, cols.date))
            .child(cell(i18n::ui().commit_id, 92.));
        let mut upper = col().h(px(px_height)).flex_shrink_0().child(filters);
        if self.page == Page::Search
            && (self.nav.criteria.active()
                || self.nav.follow_from.is_some()
                || !self.branch_filter.is_empty())
        {
            let mut rules = vec![];
            if let Some(start) = &self.nav.follow_from {
                rules.push(i18n::fmt!(
                    follow_renames_from,
                    start.get(..8).unwrap_or(start)
                ));
            } else if !self.branch_filter.is_empty() {
                rules.push(self.branch_filter.clone())
            }
            let f = &self.nav.criteria;
            for (label, v) in [
                (i18n::ui().author, &f.author),
                (i18n::ui().path, &f.path),
                (i18n::ui().from, &f.since),
                (i18n::ui().to, &f.until),
            ] {
                if !v.is_empty() {
                    rules.push(format!("{label} {v}"))
                }
            }
            upper = upper.child(
                row()
                    .h(px(33.))
                    .px(px(9.))
                    .flex_shrink_0()
                    .bg(rgb(palette().tint))
                    .child(ellipsis(rules.join("   ·   ")).flex_1())
                    .child(
                        button(
                            "clear-filter",
                            if self.nav.follow_from.is_some() {
                                i18n::ui().search_current_path
                            } else {
                                i18n::ui().clear_filters
                            },
                            false,
                        )
                        .h(px(24.))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.nav.criteria = Default::default();
                            s.branch_filter.clear();
                            s.find(cx)
                        })),
                    ),
            );
        }
        upper = upper.child(headers);
        if self.timeline.rows.is_empty() {
            let tip = if self.nav.paused {
                i18n::ui().search_canceled_press_f5_to_retry
            } else if self.reading {
                i18n::ui().loading_commits
            } else if self.page == Page::Search {
                i18n::ui().no_matching_commits
            } else {
                i18n::ui().no_commits
            };
            upper = upper.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .text_color(rgb(palette().muted))
                    .child(icon("git-graph", 32., palette().muted))
                    .child(tip)
                    .when(!self.reading && self.page != Page::Search, |d| {
                        d.child(
                            button("first", i18n::ui().view_file_status, false)
                                .on_click(cx.listener(|s, _, w, cx| s.trigger("commit", w, cx))),
                        )
                    }),
            );
        } else {
            let extra = self.uncommitted_row();
            let count = self.timeline.rows.len() + usize::from(self.timeline.more) + extra;
            let list = uniform_list(
                "commits",
                count,
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    if range.end + 10 >= count && s.timeline.more && !s.reading && !s.nav.paused {
                        let entity = cx.weak_entity();
                        cx.defer(move |cx| {
                            let _ = entity.update(cx, |s, cx| s.load_history(true, cx));
                        });
                    }
                    range
                        .map(|i| {
                            if i < extra {
                                row()
                                    .id("uncommitted")
                                    .w_full()
                                    .h(px(ROW))
                                    .cursor_pointer()
                                    .bg(rgb(palette().uncommitted))
                                    .hover(|v| v.bg(rgb(palette().tint)))
                                    .child(row().w(px(width)).pl(px(12.)).child(icon(
                                        "circle-dashed",
                                        14.,
                                        palette().muted,
                                    )))
                                    .child(
                                        div()
                                            .pl(px(9.))
                                            .text_color(rgb(palette().link))
                                            .child(i18n::ui().uncommitted_changes),
                                    )
                                    .child(flex())
                                    .child(
                                        div()
                                            .pr(px(12.))
                                            .text_color(rgb(palette().muted))
                                            .child(i18n::ui().working_copy),
                                    )
                                    .on_click(cx.listener(|s, _, w, cx| s.trigger("commit", w, cx)))
                            } else {
                                s.commit_row(i - extra, cols, cx)
                            }
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.timeline_scroll)
            .size_full();
            upper = upper.child(
                flex()
                    .relative()
                    .overflow_hidden()
                    .child(list)
                    .child(Scrollbar::vertical(&self.timeline_scroll)),
            )
        }
        let mut meta = col()
            .bg(rgb(palette().panel))
            .w(px(self.list_width))
            .flex_shrink_0()
            .h_full();
        if let Some(c) = selected {
            if let Some(base) = &self.compare_base {
                let swap = base.clone();
                let target = c.id.clone();
                meta = meta.child(
                    row()
                        .h(px(34.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .bg(rgb(palette().tint))
                        .child(ellipsis(format!("{} → {}", &base[..8], &c.id[..8])).flex_1())
                        .child(
                            button("swap", i18n::ui().reverse, false)
                                .px(px(6.))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.navigate(&swap, Some(target.clone()), cx)
                                })),
                        )
                        .child(
                            button("end-compare", i18n::ui().exit_comparison, false)
                                .px(px(6.))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    if let Some(i) = s.timeline.selected {
                                        s.select_commit(i, cx)
                                    }
                                })),
                        ),
                );
            }
            if self.compare_base.is_none()
                && let Some(base) = &self.nav.pinned
            {
                let diff = *base != c.id;
                meta = meta.child(
                    row()
                        .h(px(34.))
                        .flex_shrink_0()
                        .gap(px(5.))
                        .px(px(6.))
                        .bg(rgb(palette().tint))
                        .child(ellipsis(i18n::fmt!(base, &base[..8])).flex_1())
                        .when(diff, |b| {
                            b.child(
                                button("vs-pin", i18n::ui().compare_pinned, false)
                                    .px(px(5.))
                                    .on_click(cx.listener(|s, _, _, cx| s.compare_with_pin(cx))),
                            )
                        })
                        .child(
                            button("unpin", i18n::ui().clear_base, false)
                                .px(px(5.))
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.nav.pinned = None;
                                    cx.notify()
                                })),
                        ),
                );
            }
            let expanded = self.expanded_metadata;
            let oid = c.id.clone();
            meta = meta
                .child(
                    col()
                        .id(("commit-metadata", expanded as usize))
                        .max_h(px(((f32::from(w.viewport_size().height)
                            - layout::HEADER
                            - px_height
                            - 30.)
                            * 0.53)
                            .clamp(78., 165.)))
                        .overflow_y_scroll()
                        .px(px(14.))
                        .py(px(10.))
                        .gap(px(8.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .child(
                            row()
                                .gap(px(5.))
                                .flex_shrink_0()
                                .child(icon("git-commit-horizontal", 15., palette().link))
                                .child(
                                    ellipsis(if expanded {
                                        c.id.clone()
                                    } else {
                                        c.id[..8].to_owned()
                                    })
                                    .font_family("Consolas")
                                    .text_color(rgb(palette().link)),
                                )
                                .child(
                                    row()
                                        .id("copy-id")
                                        .size(px(20.))
                                        .flex_shrink_0()
                                        .justify_center()
                                        .tooltip(move |w, cx| {
                                            component::tooltip::Tooltip::new(oid.clone())
                                                .build(w, cx)
                                        })
                                        .cursor_pointer()
                                        .child(icon("copy", 13., palette().muted))
                                        .on_click(
                                            cx.listener(|s, _, w, cx| s.trigger("copy", w, cx)),
                                        ),
                                )
                                .child(flex())
                                .child(
                                    row()
                                        .id("expand-meta")
                                        .flex_shrink_0()
                                        .justify_center()
                                        .size(px(22.))
                                        .rounded(px(5.))
                                        .cursor_pointer()
                                        .hover(|r| r.bg(rgb(palette().hover)))
                                        .child(icon(
                                            if expanded {
                                                "chevron-up"
                                            } else {
                                                "chevron-down"
                                            },
                                            15.,
                                            palette().muted,
                                        ))
                                        .tooltip(move |w, cx| {
                                            component::tooltip::Tooltip::new(if expanded {
                                                i18n::ui().collapse_details
                                            } else {
                                                i18n::ui().expand_details
                                            })
                                            .build(w, cx)
                                        })
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.expanded_metadata = !s.expanded_metadata;
                                            cx.notify()
                                        })),
                                ),
                        )
                        .when(!expanded, |d| {
                            d.child(
                                ellipsis(c.subject.clone())
                                    .flex_shrink_0()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                        })
                        .when(expanded, |d| {
                            d.child(div().flex_shrink_0().text_size(px(13.)).child(
                                if self.details.message.is_empty() {
                                    c.subject.clone()
                                } else {
                                    self.details.message.clone()
                                },
                            ))
                        })
                        .child(
                            row()
                                .gap(px(7.))
                                .flex_shrink_0()
                                .child(avatar(&c.author))
                                .child(ellipsis(c.author.clone()).flex_1())
                                .child(ellipsis(c.date.clone()).text_color(rgb(palette().muted))),
                        )
                        .when(expanded, |d| {
                            d.when(!c.parents.is_empty(), |d| {
                                let mut links = row()
                                    .id("parents")
                                    .h(px(19.))
                                    .flex_shrink_0()
                                    .gap(px(5.))
                                    .overflow_x_scroll()
                                    .child(i18n::ui().parents);
                                for (n, id) in c.parents.iter().enumerate() {
                                    let parent = id.clone();
                                    links = links.child(
                                        button(("parent", n), id[..8].to_owned(), false)
                                            .h(px(18.))
                                            .text_size(px(12.))
                                            .px(px(5.))
                                            .font_family("Consolas")
                                            .on_click(cx.listener(
                                                move |s, e: &ClickEvent, w, cx| {
                                                    if e.modifiers().control
                                                        && let Some(i) = s.timeline.selected
                                                    {
                                                        s.load_commit(i, Some(parent.clone()), cx)
                                                    } else {
                                                        s.jump(&parent, w, cx)
                                                    }
                                                },
                                            )),
                                    );
                                }
                                d.child(links)
                            })
                            .child(div().flex_shrink_0().child(i18n::fmt!(
                                author_identity,
                                c.author,
                                c.email
                            )))
                            .when(!self.details.committer.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .child(i18n::fmt!(committer, self.details.committer)),
                                )
                            })
                            .when(!c.refs.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .child(i18n::fmt!(refs, c.refs))
                                        .text_color(rgb(palette().link)),
                                )
                            })
                        }),
                )
                .child(divider())
                .child(self.detail_bar(cx))
                .child(self.file_list(cx));
        } else {
            meta = meta.child(empty(i18n::ui().select_a_commit_to_view_details))
        }
        col()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .child(upper)
            .child(self.splitter(2, cx))
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(meta)
                    .child(self.splitter(3, cx))
                    .child(self.diff_panel(w, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Columns, lane_color, palette, reference_icon};

    #[test]
    fn lane_identity_survives_merge_and_paging_in_both_layouts() {
        let commit = |id: &str, parents: &[&str]| git_model::Commit {
            id: id.to_owned(),
            parents: parents.iter().map(|p| p.to_string()).collect(),
            ..Default::default()
        };
        let mut graph = git_history::Graph::default();
        let merge = graph.advance(&commit("merge", &["local", "remote"]));
        let first = graph.advance(&commit("local", &["base"]));
        let next = graph.clone().advance(&commit("remote", &["base"]));
        assert_eq!(lane_color(merge.color), lane_color(first.color));
        assert_ne!(lane_color(first.color), lane_color(next.color));
        assert_eq!(lane_color(next.color), lane_color(merge.bottom[1].color));
        assert_eq!(lane_color(0), lane_color(palette().lanes.len()));
        assert_eq!(Columns::new(620., 2).refs, 0.);
        assert!(Columns::new(1400., 2).refs > 0.);
        for (label, local, icon) in [
            ("HEAD -> topic/dev", false, "check"),
            ("topic/dev", true, "git-branch"),
            ("origin/topic/dev", false, "cloud"),
            ("tag: v1", false, "tag"),
            ("refs/stash", false, "archive"),
        ] {
            assert_eq!(reference_icon(label, local), icon);
        }
    }
}

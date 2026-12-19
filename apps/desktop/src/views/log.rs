use super::*;
use crate::navigation::HISTORY_ROW as ROW;
fn graph(data: Arc<git_history::Row>, width: f32, lanes: usize, merge: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            let step = ((width - 26.) / (lanes.saturating_sub(1).max(1) as f32)).min(13.);
            let xpos = |n: usize| bounds.origin.x + px(13. + step * n as f32);
            let mid = bounds.origin.y + px(ROW / 2.);
            for (segments, start, end) in [
                (&data.top, bounds.origin.y, mid),
                (&data.bottom, mid, bounds.bottom()),
            ] {
                for edge in segments {
                    let color = rgb(LANES[edge.color % LANES.len()]);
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
                    rgb(PAPER)
                } else {
                    rgb(LANES[data.color % LANES.len()])
                },
                px(if merge { 2.5 } else { 1. }),
                if merge {
                    rgb(LANES[data.color % LANES.len()])
                } else {
                    rgb(PAPER)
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
                if narrow { 66. } else { 80. },
                if narrow { 100. } else { 190. },
            ),
            date: if narrow { 94. } else { 126. },
            author: if narrow { 87. } else { 94. },
            refs: if space >= 1200. { 156. } else { 0. },
        }
    }
}
impl Desktop {
    fn commit_row(&self, i: usize, cols: Columns, cx: &mut Context<Self>) -> Stateful<Div> {
        let width = cols.graph;
        if i >= self.timeline.rows.len() {
            return row()
                .id("more")
                .h(px(ROW))
                .w_full()
                .justify_center()
                .text_color(rgb(BLUE))
                .cursor_pointer()
                .child(if self.reading {
                    "加载中…"
                } else {
                    "加载更多提交"
                })
                .on_click(cx.listener(|s, _, _, cx| s.load_history(true, cx)));
        }
        let (c, layout) = &self.timeline.rows[i];
        let selected =
            self.timeline.selected == Some(i) || self.compare_base.as_ref() == Some(&c.id);
        let mut line = row()
            .id(("commit", i))
            .w_full()
            .h(px(ROW))
            .line_height(px(ROW))
            .min_w_0()
            .overflow_hidden()
            .cursor_pointer()
            .text_size(px(12.5))
            .when(selected, |d| d.bg(rgb(0x51a3fa)))
            .when(!selected, |d| d.hover(|d| d.bg(rgb(OVER))))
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
            let tagtype = if tag.starts_with("tag: ") {
                0x925d00
            } else if tag.contains('/') {
                0x397a4e
            } else {
                0x1b61ad
            };
            labels = labels.child(
                row()
                    .gap(px(4.))
                    .px(px(5.))
                    .rounded(px(3.))
                    .max_w(px(146.))
                    .h(px(17.))
                    .bg(rgb(PAPER))
                    .border_1()
                    .border_color(rgb(tagtype))
                    .text_size(px(11.))
                    .text_color(rgb(tagtype))
                    .child(ellipsis(
                        tag.trim_start_matches("HEAD -> ")
                            .trim_start_matches("tag: ")
                            .to_owned(),
                    )),
            );
        }
        if refs.peek().is_some() {
            labels = labels.child(div().text_color(rgb(MUTED)).child("…"))
        }
        if cols.refs > 0. {
            line = line.child(
                labels
                    .w(px(cols.refs))
                    .h_full()
                    .px(px(5.))
                    .flex_shrink_0()
                    .border_l_1()
                    .border_color(rgb(EDGE)),
            );
        } else if badged {
            msg = msg.child(labels.max_w(px(126.)))
        }
        let title = if let Some(p) = &c.matched_path {
            format!("{}    ·    {p}", c.subject)
        } else {
            c.subject.clone()
        };
        line = line.child(msg.child(ellipsis(title).flex_1()));
        line.child(cell(
            if cols.date < 100. {
                c.date.get(..10).unwrap_or(&c.date)
            } else {
                &c.date
            },
            cols.date,
        ))
        .child(cell(&c.author, cols.author))
        .child(cell(&c.id[..8], 82.).font_family("Consolas"))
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
            .min((f32::from(w.viewport_size().height) - 375.).max(135.));
        let selected = self.timeline.selected();
        let space = f32::from(w.viewport_size().width) - self.sidebar;
        let cols = Columns::new(space, self.timeline.lanes);
        let width = cols.graph;
        let mut filters = row()
            .gap(px(5.))
            .w_full()
            .h(px(if self.page == Page::History { 27. } else { 34. }))
            .px(px(9.))
            .border_b_1()
            .border_color(rgb(EDGE))
            .flex_shrink_0()
            .bg(rgb(SOFT));
        if let Some(anchor) = &self.nav.anchor {
            filters = filters
                .child(
                    button("return-anchor", "返回原列表", false)
                        .on_click(cx.listener(|s, _, _, cx| s.leave_jump(cx))),
                )
                .child(ellipsis(format!("从 {} 向前追溯", &anchor[..8])).text_color(rgb(BLUE)));
        } else if self.page == Page::Search {
            for (i, scope) in history::SearchScope::ALL.into_iter().enumerate() {
                filters = filters.child(
                    button(("search-scope", i), scope.label(), self.scope == scope)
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
                    button("criteria", "组合筛选", self.nav.criteria.active())
                        .px(px(7.))
                        .on_click(cx.listener(|s, _, w, cx| s.trigger("criteria", w, cx))),
                )
                .child(button("find", "搜索", true).on_click(cx.listener(|s, _, _, cx| s.find(cx))))
                .child(button("reset", "返回历史", false).on_click(
                    cx.listener(|s, _, _, cx| s.history_for(s.branch_filter.clone(), cx)),
                ));
        } else {
            filters = filters
                .child(
                    button("filter-all", "所有分支", self.branch_filter.is_empty())
                        .h(px(23.))
                        .px(px(6.))
                        .on_click(cx.listener(|s, _, _, cx| s.history_for(String::new(), cx))),
                )
                .child(
                    button("filter-head", "当前分支", self.branch_filter == "HEAD")
                        .h(px(23.))
                        .px(px(6.))
                        .on_click(cx.listener(|s, _, _, cx| s.history_for("HEAD".into(), cx))),
                );
            for (id, title, checked) in [
                ("show-remote", "显示远程分支", !self.history_view.local_only),
                (
                    "first-parent",
                    "仅第一父提交",
                    self.history_view.first_parent,
                ),
            ] {
                filters = filters.child(
                    row()
                        .id(id)
                        .gap(px(5.))
                        .px(px(4.))
                        .h(px(27.))
                        .cursor_pointer()
                        .rounded_sm()
                        .hover(|r| r.bg(rgb(OVER)))
                        .child(icon(
                            if checked { "square-check" } else { "square" },
                            14.,
                            BLUE,
                        ))
                        .child(div().text_size(px(12.)).child(title))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if id == "show-remote" {
                                s.history_view.local_only = !s.history_view.local_only
                            } else {
                                s.history_view.first_parent = !s.history_view.first_parent
                            }
                            s.persist_view();
                            s.history_for(s.branch_filter.clone(), cx)
                        })),
                );
            }
            filters = filters.child(
                button(
                    "topo",
                    if self.history_view.topological {
                        "拓扑序"
                    } else {
                        "时间序"
                    },
                    false,
                )
                .h(px(23.))
                .px(px(7.))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.history_view.topological = !s.history_view.topological;
                    s.persist_view();
                    s.load_history(false, cx)
                })),
            );
            if !self.branch_filter.is_empty() && self.branch_filter != "HEAD" {
                filters = filters.child(ellipsis(self.branch_filter.clone()).text_color(rgb(BLUE)))
            }
        }
        if self.page == Page::History && self.nav.anchor.is_none() {
            filters = filters.child(flex()).child(
                div()
                    .w(px(if space >= 850. { 164. } else { 119. }))
                    .min_w(px(88.))
                    .child(Input::new(&self.author_filter).small().cleanable(true)),
            );
        }
        if self.page == Page::History || space > 925. {
            filters = filters
                .when(self.page != Page::History, |r| r.child(flex()))
                .when(self.page == Page::History, |f| {
                    f.child(
                        button(
                            "jump",
                            if space < 840. {
                                "跳转"
                            } else {
                                "跳转到提交…"
                            },
                            false,
                        )
                        .h(px(23.))
                        .px(px(6.))
                        .on_click(cx.listener(|s, _, w, cx| s.trigger("jump", w, cx))),
                    )
                })
                .when(space > 1130., |b| {
                    b.child(
                        ellipsis(format!("已加载 {} 条", self.timeline.rows.len()))
                            .text_color(rgb(MUTED))
                            .text_size(px(12.)),
                    )
                })
                .child(
                    row()
                        .id("find-history")
                        .size(px(24.))
                        .justify_center()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|r| r.bg(rgb(EDGE)))
                        .child(icon("search", 16., MUTED))
                        .on_click(cx.listener(|s, _, w, cx| s.trigger("search", w, cx))),
                );
        }
        let headers = row()
            .h(px(21.))
            .bg(rgb(0xf8f9fb))
            .flex_shrink_0()
            .text_size(px(12.))
            .text_color(rgb(MUTED))
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(cell("图谱", width))
            .when(cols.refs > 0., |r| r.child(cell("分支 / 标签", cols.refs)))
            .child(
                div()
                    .flex_1()
                    .pl(px(9.))
                    .border_l_1()
                    .border_color(rgb(EDGE))
                    .child("描述"),
            )
            .child(cell("日期", cols.date))
            .child(cell("作者", cols.author))
            .child(cell("提交", 82.));
        let mut upper = col().h(px(px_height)).flex_shrink_0().child(filters);
        if self.page == Page::Search
            && (self.nav.criteria.active()
                || self.nav.follow_from.is_some()
                || !self.branch_filter.is_empty())
        {
            let mut rules = vec![];
            if let Some(start) = &self.nav.follow_from {
                rules.push(format!(
                    "沿重命名追溯 · 起点 {}",
                    start.get(..8).unwrap_or(start)
                ));
            } else if !self.branch_filter.is_empty() {
                rules.push(self.branch_filter.clone())
            }
            let f = &self.nav.criteria;
            for (label, v) in [
                ("作者", &f.author),
                ("路径", &f.path),
                ("从", &f.since),
                ("到", &f.until),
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
                    .bg(rgb(TINT))
                    .child(ellipsis(rules.join("   ·   ")).flex_1())
                    .child(
                        button(
                            "clear-filter",
                            if self.nav.follow_from.is_some() {
                                "按当前路径搜索"
                            } else {
                                "清除筛选"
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
                "查询已取消，按 F5 重试"
            } else if self.reading {
                "加载提交历史…"
            } else if self.page == Page::Search {
                "未找到匹配的提交"
            } else {
                "没有提交记录"
            };
            upper = upper.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .text_color(rgb(MUTED))
                    .child(icon("git-graph", 32., 0x8b9bb0))
                    .child(tip)
                    .when(!self.reading && self.page != Page::Search, |d| {
                        d.child(
                            button("first", "查看文件状态", false)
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
                                    .bg(rgb(0xf5f9ff))
                                    .hover(|v| v.bg(rgb(TINT)))
                                    .child(row().w(px(width)).pl(px(7.)).child(icon(
                                        "circle-dashed",
                                        14.,
                                        MUTED,
                                    )))
                                    .child(
                                        div()
                                            .pl(px(9.))
                                            .text_color(rgb(BLUE))
                                            .child("未提交的更改"),
                                    )
                                    .child(flex())
                                    .child(
                                        div().pr(px(12.)).text_color(rgb(MUTED)).child("工作副本"),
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
        let mut meta = col().w(px(self.list_width)).flex_shrink_0().h_full();
        if let Some(c) = selected {
            if let Some(base) = &self.compare_base {
                let swap = base.clone();
                let target = c.id.clone();
                meta = meta.child(
                    row()
                        .h(px(34.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .bg(rgb(TINT))
                        .child(ellipsis(format!("{} → {}", &base[..8], &c.id[..8])).flex_1())
                        .child(
                            button("swap", "反向", false)
                                .px(px(6.))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.navigate(&swap, Some(target.clone()), cx)
                                })),
                        )
                        .child(
                            button("end-compare", "退出比较", false)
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
                meta =
                    meta.child(
                        row()
                            .h(px(34.))
                            .flex_shrink_0()
                            .gap(px(5.))
                            .px(px(6.))
                            .bg(rgb(TINT))
                            .child(ellipsis(format!("基准 {}", &base[..8])).flex_1())
                            .when(diff, |b| {
                                b.child(
                                    button("vs-pin", "与基准比较", false).px(px(5.)).on_click(
                                        cx.listener(|s, _, _, cx| s.compare_with_pin(cx)),
                                    ),
                                )
                            })
                            .child(button("unpin", "清除", false).px(px(5.)).on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.nav.pinned = None;
                                    cx.notify()
                                }),
                            )),
                    );
            }
            let initial = c
                .author
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string();
            meta = meta
                .child(
                    col()
                        .id("commit-metadata")
                        .max_h(px(((f32::from(w.viewport_size().height)
                            - layout::HEADER
                            - px_height
                            - 30.)
                            * 0.55)
                            .clamp(85., 218.)))
                        .overflow_y_scroll()
                        .p(px(12.))
                        .gap(px(6.))
                        .child(
                            row()
                                .gap(px(10.))
                                .child(
                                    row()
                                        .size(px(35.))
                                        .rounded_full()
                                        .bg(rgb(0xdce9fa))
                                        .justify_center()
                                        .text_color(rgb(BLUE))
                                        .font_weight(FontWeight::BOLD)
                                        .child(initial),
                                )
                                .child(
                                    col()
                                        .flex_1()
                                        .child(
                                            ellipsis(format!("{}  <{}>", c.author, c.email))
                                                .text_size(px(12.)),
                                        )
                                        .child(
                                            ellipsis(c.date.clone())
                                                .text_size(px(12.))
                                                .text_color(rgb(MUTED)),
                                        ),
                                ),
                        )
                        .child(
                            row()
                                .gap(px(8.))
                                .child("提交")
                                .child(
                                    ellipsis(c.id.clone())
                                        .font_family("Consolas")
                                        .text_color(rgb(BLUE))
                                        .text_size(px(12.))
                                        .flex_1(),
                                )
                                .child(
                                    row()
                                        .id("copy-id")
                                        .cursor_pointer()
                                        .child(icon("copy", 14., MUTED))
                                        .on_click(
                                            cx.listener(|s, _, w, cx| s.trigger("copy", w, cx)),
                                        ),
                                ),
                        )
                        .when(!c.refs.is_empty(), |d| {
                            d.child(
                                ellipsis(c.refs.clone())
                                    .text_color(rgb(BLUE))
                                    .text_size(px(12.)),
                            )
                        })
                        .when(!c.parents.is_empty(), |d| {
                            let mut links = row()
                                .id("parents")
                                .h(px(24.))
                                .gap(px(5.))
                                .overflow_x_scroll()
                                .child("父提交");
                            for (n, id) in c.parents.iter().enumerate() {
                                let parent = id.clone();
                                links = links.child(
                                    button(("parent", n), id[..8].to_owned(), false)
                                        .h(px(22.))
                                        .px(px(6.))
                                        .font_family("Consolas")
                                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                            if e.modifiers().control
                                                && let Some(i) = s.timeline.selected
                                            {
                                                s.load_commit(i, Some(parent.clone()), cx)
                                            } else {
                                                s.jump(&parent, w, cx)
                                            }
                                        })),
                                );
                            }
                            d.child(links)
                        })
                        .child(
                            div()
                                .id("message")
                                .max_h(px(65.))
                                .overflow_y_scroll()
                                .child(if self.details.message.is_empty() {
                                    c.subject.clone()
                                } else {
                                    self.details.message.clone()
                                }),
                        ),
                )
                .child(divider())
                .child(
                    row()
                        .flex_shrink_0()
                        .h(px(30.))
                        .bg(rgb(SOFT))
                        .px(px(11.))
                        .text_color(rgb(MUTED))
                        .child(format!("已更改的文件  ({})", self.details.files.len())),
                )
                .child(divider())
                .child(self.file_list(Side::Commit, cx));
        } else {
            meta = meta.child(empty("选择一条提交以查看详情"))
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

use super::*;
use std::sync::LazyLock;

mod files;
mod log;
mod stash;
pub(super) mod toolbar;
static APP_ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../assets/gitflux-48.png").to_vec(),
    ))
});

pub(super) const MENUS: [&str; 7] = ["文件", "编辑", "查看", "仓库", "操作", "工具", "帮助"];
const KEYS: [&str; 7] = ["F", "E", "V", "R", "A", "T", "H"];
pub(super) fn menu_key(key: &str) -> Option<&'static str> {
    KEYS.iter()
        .position(|k| k.eq_ignore_ascii_case(key))
        .map(|i| MENUS[i])
}
impl Desktop {
    fn show_tabs(&self) -> bool {
        self.prefs.tabs.len() > 1
    }
    pub(super) fn header_height(&self) -> f32 {
        layout::header(self.show_tabs())
    }
    fn menubar(&self, w: &Window, cx: &mut Context<Self>) -> component::TitleBar {
        let mut line = row()
            .h_full()
            .flex_shrink_0()
            .text_color(rgb(palette().text))
            .text_size(px(12.))
            .child(
                row()
                    .w(px(layout::MENU_START))
                    .justify_center()
                    .gap(px(7.))
                    .child(img(Arc::clone(&APP_ICON)).size(px(21.)))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::BOLD)
                            .child("GitFlux"),
                    ),
            );
        let blocked = self.form.is_some() || self.organizer.is_some();
        for (index, menu) in MENUS.into_iter().enumerate() {
            line = line.child(
                row()
                    .id(menu)
                    // Block the parent caption hitbox here, but leave the unused
                    // portion of the bar to native dragging and double clicks.
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .h_full()
                    .w(px(layout::MENU_WIDTH))
                    .justify_center()
                    .child(menu)
                    .tooltip(move |w, cx| {
                        component::tooltip::Tooltip::new(format!("Alt+{}", KEYS[index]))
                            .build(w, cx)
                    })
                    .when(blocked, |r| r.opacity(0.5))
                    .when(!blocked, |r| {
                        r.cursor_pointer()
                            .when(self.menu == Some(menu), |r| {
                                r.bg(rgb(palette().menu_active))
                            })
                            .hover(|r| r.bg(rgb(palette().menu_hover)))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.focus.focus(w, cx);
                                s.keys_state.clear_menu();
                                s.menu = if s.menu == Some(menu) {
                                    None
                                } else {
                                    Some(menu)
                                };
                                cx.notify();
                            }))
                    }),
            );
        }
        let p = palette();
        let wide = f32::from(w.viewport_size().width) >= 980.;
        let mut tools = row().gap(px(10.)).pr(px(6.));
        if self.repo.is_some() {
            let search = row()
                .id("title-search")
                .occlude()
                .h(px(26.))
                .px(px(8.))
                .rounded(px(6.))
                .gap(px(7.))
                .bg(rgb(p.raised))
                .text_size(px(12.))
                .text_color(rgb(p.muted))
                .child(icon("search", 14., p.muted))
                .when(wide, |d| {
                    d.w(px(260.))
                        .child("搜索提交、作者或文件")
                        .child(flex())
                        .child(div().text_size(px(11.)).child("Ctrl F"))
                });
            tools = tools.child(self.command_link("search", search, cx));
        }
        let settings = row()
            .id("title-settings")
            .occlude()
            .size(px(28.))
            .justify_center()
            .rounded(px(6.))
            .relative()
            .child(icon("settings", 16., p.text))
            .tooltip(|w, cx| component::tooltip::Tooltip::new("设置").build(w, cx))
            .when(self.updater.available(), |r| {
                r.child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .right(px(2.))
                        .rounded_full()
                        .size(px(6.))
                        .bg(rgb(p.link)),
                )
            });
        tools = tools.child(self.command_link("settings", settings, cx));
        component::TitleBar::new()
            .h(px(layout::TITLE))
            .pl(px(0.))
            .bg(rgb(palette().title))
            .text_color(rgb(palette().text))
            .child(line)
            .child(tools)
    }
    fn menu_popup(&self, menu: &'static str, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let menu_id = MENUS.iter().position(|m| *m == menu).unwrap_or(0);
        let mut popup = col()
            .id("menu-panel")
            .track_scroll(&self.keys_state.menu_scroll)
            .max_h((w.viewport_size().height - px(layout::TITLE + 4.)).min(px(456.)))
            .overflow_y_scroll()
            .absolute()
            .occlude()
            .top(px(layout::TITLE))
            .left(px(layout::MENU_START + layout::MENU_WIDTH * menu_id as f32))
            .w(px(302.))
            .rounded(px(9.))
            .p(px(4.))
            .bg(rgb(palette().panel))
            .shadow_lg()
            .border_1()
            .border_color(rgb(palette().border))
            .on_mouse_down_out(cx.listener(|s, event: &MouseDownEvent, _, cx| {
                // The bar handles switching and toggling its own menu.
                if event.position.y < px(layout::TITLE)
                    && event.position.x >= px(layout::MENU_START)
                    && event.position.x
                        < px(layout::MENU_START + layout::MENU_WIDTH * MENUS.len() as f32)
                {
                    return;
                }
                s.menu = None;
                cx.notify()
            }));
        for (i, command) in self
            .commands
            .commands()
            .iter()
            .filter(|c| c.menu == menu)
            .enumerate()
        {
            let view = row()
                .id(format!("menu-{}", command.id))
                .rounded(px(5.))
                .when(self.keys_state.cursor == Some(i), |r| {
                    r.bg(rgb(palette().menu_selection))
                })
                .w_full()
                .h(px(30.))
                .flex_shrink_0()
                .px(px(9.))
                .gap(px(10.))
                .child(icon(command.icon, 15., palette().muted))
                .child(
                    ellipsis(if command.id == "stageall" && self.list_mode() {
                        "全选未暂存文件"
                    } else {
                        command.label
                    })
                    .flex_1(),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(palette().muted))
                        .child(command.shortcut.replace('-', "+").to_uppercase()),
                );
            popup = popup.child(self.command_link(command.id, view, cx));
        }
        popup
    }
    fn tabs_bar(&self, cx: &mut Context<Self>) -> Div {
        let mut tabs = row()
            .h(px(layout::TABS))
            .pt(px(2.))
            .px(px(6.))
            .gap(px(3.))
            .bg(rgb(palette().tabs))
            .flex_shrink_0();
        tabs = tabs.child(
            row()
                .id("home")
                .w(px(42.))
                .h_full()
                .justify_center()
                .rounded_t(px(4.))
                .bg(rgb(if self.repo.is_none() {
                    palette().surface
                } else {
                    palette().home_tab
                }))
                .cursor_pointer()
                .hover(|r| r.bg(rgb(palette().panel)))
                .child(icon("folders", 18., palette().link))
                .on_click(cx.listener(|s, _, _, cx| s.home(cx))),
        );
        let mut strip = row()
            .id("tab-strip")
            .h_full()
            .min_w_0()
            .gap(px(3.))
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll);
        for (n, p) in self.prefs.tabs.iter().enumerate() {
            let context = p.clone();
            let target = p.clone();
            let close = p.clone();
            let active = self.repo.as_ref().is_some_and(|r| r.path() == p);
            let tab = row()
                .id(("tab", n))
                .border_b_2()
                .border_color(rgb(if active {
                    palette().link
                } else {
                    palette().inactive_tab
                }))
                .h_full()
                .min_w_0()
                .w(px(156.))
                .flex_shrink_0()
                .px(px(10.))
                .gap(px(8.))
                .rounded_t(px(4.))
                .cursor_pointer()
                .bg(rgb(if active {
                    palette().surface
                } else {
                    palette().inactive_tab
                }))
                .hover(|r| r.bg(rgb(palette().surface)))
                .child(icon(
                    "folder-git-2",
                    16.,
                    if active {
                        palette().link
                    } else {
                        palette().muted
                    },
                ))
                .child(ellipsis(repositories::tab_label(p, &self.prefs.tabs)).flex_1())
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        s.popup(context_menu::Target::Tab(context.clone()), e.position, cx)
                    }),
                )
                .child(
                    row()
                        .id(("tab-close", n))
                        .justify_center()
                        .size(px(19.))
                        .rounded_sm()
                        .hover(|r| r.bg(rgb(palette().border)))
                        .child(icon("x", 13., palette().muted))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.close_tab(&close, cx)
                        })),
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    if !active {
                        s.open(target.clone(), None, cx)
                    }
                }));
            strip = strip.child(tab);
        }
        tabs.child(strip).child(
            row()
                .id("new-tab")
                .flex_shrink_0()
                .cursor_pointer()
                .justify_center()
                .w(px(34.))
                .h_full()
                .hover(|r| r.bg(rgb(palette().panel)))
                .child(icon("plus", 17., palette().text))
                .on_click(cx.listener(|s, _, _, cx| s.home(cx))),
        )
    }
    fn home_view(&self, cx: &mut Context<Self>) -> Div {
        let mut panel = col()
            .w_full()
            .max_w(px(920.))
            .flex_shrink_0()
            .pt(px(36.))
            .px(px(50.))
            .child(
                row()
                    .gap(px(12.))
                    .child(icon("folders", 24., palette().link))
                    .text_size(px(23.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("本地仓库"),
            )
            .child(div().h(px(12.)))
            .child(
                div()
                    .w(px(280.))
                    .child(Input::new(&self.repo_filter).cleanable(true)),
            )
            .child(div().h(px(16.)));
        let query = self.repo_query.as_str();
        let mut n = 0usize;
        for (pinned, label, paths) in [
            (true, "书签", &self.prefs.bookmarks),
            (false, "最近仓库", &self.prefs.recent),
        ] {
            let mut header = false;
            for path in paths {
                if (!pinned && self.prefs.bookmarks.contains(path))
                    || (!query.is_empty() && !path.to_string_lossy().to_lowercase().contains(query))
                {
                    continue;
                }
                if !header {
                    panel = panel.child(
                        row()
                            .mt(px(18.))
                            .rounded(px(6.))
                            .h(px(33.))
                            .bg(rgb(palette().panel))
                            .px(px(12.))
                            .text_color(rgb(palette().muted))
                            .child(label),
                    );
                    header = true;
                }
                let open = path.clone();
                let star = path.clone();
                let forget = path.clone();
                panel = panel.child(
                    row()
                        .id(("local-repo", n))
                        .gap(px(12.))
                        .h(px(66.))
                        .rounded(px(6.))
                        .px(px(12.))
                        .border_b_1()
                        .border_color(rgb(palette().border))
                        .cursor_pointer()
                        .hover(|r| r.bg(rgb(palette().hover)))
                        .child(icon("folder-git-2", 21., palette().link))
                        .child(
                            col()
                                .flex_1()
                                .gap(px(3.))
                                .child(ellipsis(repo_title(path)).font_weight(FontWeight::SEMIBOLD))
                                .child(
                                    ellipsis(path.display().to_string())
                                        .text_color(rgb(palette().muted)),
                                ),
                        )
                        .child(
                            button(
                                ("bookmark", n),
                                if pinned {
                                    "删除书签"
                                } else {
                                    "存入书签"
                                },
                                false,
                            )
                            .on_click(cx.listener(
                                move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.bookmark(&star, cx)
                                },
                            )),
                        )
                        .when(!pinned, |r| {
                            r.child(
                                row()
                                    .id(("forget", n))
                                    .size(px(25.))
                                    .justify_center()
                                    .rounded_sm()
                                    .hover(|r| r.bg(rgb(palette().border)))
                                    .child(icon("x", 15., palette().muted))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        cx.stop_propagation();
                                        s.prefs.recent.retain(|p| p != &forget);
                                        s.save_session();
                                        cx.notify();
                                    })),
                            )
                        })
                        .on_click(cx.listener(move |s, _, _, cx| s.open(open.clone(), None, cx))),
                );
                n += 1;
            }
        }
        if n == 0 && !query.is_empty() {
            panel = panel.child(
                div()
                    .p(px(18.))
                    .text_color(rgb(palette().muted))
                    .child("没有匹配的仓库"),
            );
        }
        if self.prefs.recent.is_empty() && self.prefs.bookmarks.is_empty() {
            for (id, title, desc) in [
                ("open", "添加已有仓库", "选择本机已存在的工作目录"),
                ("clone", "克隆仓库", "从远端地址获取一份本地副本"),
                ("create", "创建新仓库", "在空目录中初始化 Git"),
            ] {
                let cmd = self.commands.get(id).unwrap();
                panel = panel.child(
                    self.command_link(
                        id,
                        row()
                            .id(id)
                            .gap(px(15.))
                            .h(px(70.))
                            .px(px(14.))
                            .border_t_1()
                            .border_color(rgb(palette().border))
                            .child(icon(cmd.icon, 22., palette().link))
                            .child(
                                col()
                                    .gap(px(4.))
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                                    .child(div().text_color(rgb(palette().muted)).child(desc)),
                            )
                            .child(flex())
                            .child(icon("chevron-right", 16., palette().muted)),
                        cx,
                    ),
                );
            }
        }
        flex().w_full().bg(rgb(palette().surface)).child(
            div()
                .id("home-scroll")
                .flex()
                .flex_col()
                .items_center()
                .size_full()
                .overflow_y_scroll()
                .child(panel),
        )
    }
    fn group_items(&self, key: &str) -> &[String] {
        match key {
            "branches" => &self.refs.branches,
            "tags" => &self.refs.tags,
            "backups" => &self.refs.backups,
            "remotes" => &self.refs.remotes,
            _ => &[],
        }
    }
    pub(super) fn filter_refs(&mut self, cx: &mut Context<Self>) {
        let filtered = refs::matching_refs(&self.refs, &self.ref_filter.read(cx).value());
        if filtered.is_empty() {
            for key in ["branches", "remotes"] {
                let names = if key == "branches" {
                    &self.refs.branches
                } else {
                    &self.refs.remotes
                };
                self.branch_trees.rebuild(key, names);
            }
        }
        self.ref_matches = Arc::new(filtered);
        self.sidebar_scroll = Default::default();
        cx.notify()
    }
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let filtered = self.ref_matches.clone();
        let mut count = 0;
        let mut groups = Vec::with_capacity(5);
        for (key, label, ico) in [
            ("branches", "本地分支", "git-branch"),
            ("tags", "标签", "tag"),
            ("remotes", "远程仓库", "cloud"),
            ("stashes", "贮藏", "archive"),
            ("backups", "历史备份", "archive-restore"),
        ] {
            if key == "backups" && self.refs.backups.is_empty() {
                continue;
            }
            let hide = filtered.is_empty() && self.hidden.contains(key);
            let start = count;
            count += 1 + if hide {
                0
            } else if let Some(matches) = filtered.get(key) {
                matches.len()
            } else if let Some(rows) = self.branch_trees.rows(key) {
                rows.len()
            } else if key == "stashes" {
                self.refs.stashes.len()
            } else {
                self.group_items(key).len()
            };
            groups.push((start, key, label, ico, hide));
        }
        let side = uniform_list(
            "sidebar",
            count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let &(start, key, label, ico, hide) =
                            groups.iter().rev().find(|g| i >= g.0)?;
                        if i == start {
                            return Some(
                                row()
                                    .id(key)
                                    .h(px(30.))
                                    .w_full()
                                    .px(px(9.))
                                    .gap(px(6.))
                                    .cursor_pointer()
                                    .hover(|d| d.bg(rgb(palette().hover)))
                                    .child(icon(
                                        if hide {
                                            "chevron-right"
                                        } else {
                                            "chevron-down"
                                        },
                                        13.,
                                        palette().muted,
                                    ))
                                    .text_color(rgb(palette().muted))
                                    .text_size(px(12.))
                                    .child(ellipsis(label).flex_1())
                                    .child(icon(ico, 14., palette().muted))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if !s.hidden.remove(key) {
                                            s.hidden.insert(key);
                                        }
                                        cx.notify()
                                    })),
                            );
                        }
                        let pos = i - start - 1;
                        let mut depth = 0;
                        let n = if let Some(matches) = filtered.get(key) {
                            *matches.get(pos)?
                        } else if let Some(rows) = s.branch_trees.rows(key) {
                            match rows.get(pos)? {
                                refs::BranchRow::Folder {
                                    prefix,
                                    level,
                                    collapsed,
                                } => {
                                    let path = prefix.clone();
                                    let name = prefix.rsplit('/').next()?.to_owned();
                                    return Some(
                                        row()
                                            .id((
                                                if key == "branches" {
                                                    "local-folder"
                                                } else {
                                                    "remote-folder"
                                                },
                                                pos,
                                            ))
                                            .h(px(30.))
                                            .w_full()
                                            .pl(px(17. + (*level).min(6) as f32 * 12.))
                                            .gap(px(5.))
                                            .cursor_pointer()
                                            .hover(|r| r.bg(rgb(palette().hover)))
                                            .child(icon(
                                                if *collapsed {
                                                    "chevron-right"
                                                } else {
                                                    "chevron-down"
                                                },
                                                13.,
                                                palette().muted,
                                            ))
                                            .child(icon("folder", 14., palette().muted))
                                            .child(ellipsis(name).flex_1())
                                            .on_click(cx.listener(move |s, _, _, cx| {
                                                let names = if key == "branches" {
                                                    &s.refs.branches
                                                } else {
                                                    &s.refs.remotes
                                                };
                                                s.branch_trees.toggle(key, &path, names);
                                                cx.notify()
                                            })),
                                    );
                                }
                                refs::BranchRow::Leaf { index, level } => {
                                    depth = *level;
                                    *index
                                }
                            }
                        } else {
                            pos
                        };
                        let stash = (key == "stashes")
                            .then(|| s.refs.stashes.get(n))
                            .flatten()
                            .cloned();
                        let name = if let Some(entry) = &stash {
                            &entry.label
                        } else {
                            s.group_items(key).get(n)?.as_str()
                        };
                        let group = if key == "branches" { "heads" } else { key };
                        let active = if let Some(entry) = &stash {
                            s.stash.as_ref() == Some(entry)
                        } else {
                            s.page == Page::History
                                && s.branch_filter == format!("refs/{group}/{name}")
                        };
                        let curr = key == "branches" && name == s.status.branch;
                        let target = name.to_string();
                        let mut item = row()
                            .id((key, n))
                            .h(px(30.))
                            .w_full()
                            .gap(px(7.))
                            .pl(px(21. + depth.min(6) as f32 * 12.))
                            .pr(px(9.))
                            .cursor_pointer()
                            .when(active, |r| {
                                r.bg(rgb(palette().ref_active))
                                    .text_color(rgb(palette().ref_text))
                            })
                            .when(!active, |r| r.hover(|r| r.bg(rgb(palette().ref_hover))));
                        if key == "branches" {
                            item = item.child(icon(
                                ico,
                                14.,
                                if curr {
                                    palette().link
                                } else {
                                    palette().muted
                                },
                            ));
                        }
                        if curr {
                            item = item
                                .text_color(rgb(palette().link))
                                .font_weight(FontWeight::SEMIBOLD)
                        }
                        let label = if depth == 0 {
                            target.clone()
                        } else {
                            target.rsplit('/').next()?.to_owned()
                        };
                        item = item
                            .child(ellipsis(label).flex_1())
                            .when(curr, |d| d.child(icon("check", 14., palette().link)));
                        if let Some(entry) = stash.clone() {
                            item = item.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                    s.popup(
                                        context_menu::Target::Stash(entry.clone()),
                                        e.position,
                                        cx,
                                    )
                                }),
                            );
                        }
                        if key == "branches"
                            && let Some(info) = s.refs.branch_info.get(&target)
                        {
                            if curr && (s.status.ahead + s.status.behind) > 0 {
                                item = item.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(palette().link))
                                        .child(format!("↑{} ↓{}", s.status.ahead, s.status.behind)),
                                );
                            } else if !curr && !info.worktree.is_empty() {
                                item = item.child(icon("folder", 13., palette().muted));
                            }
                        }
                        if matches!(key, "branches" | "remotes" | "tags") {
                            let name = target.clone();
                            item = item.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                    use context_menu::Target;
                                    s.popup(
                                        if key == "tags" {
                                            Target::Tag(name.clone())
                                        } else if key == "branches" {
                                            Target::Branch(name.clone())
                                        } else {
                                            Target::Remote(name.clone())
                                        },
                                        e.position,
                                        cx,
                                    );
                                }),
                            );
                        }
                        Some(item.on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                            if s.busy {
                                return;
                            }
                            match key {
                                "backups" => s.recover_branch(&target, w, cx),
                                "stashes" => {
                                    if let Some(entry) = &stash {
                                        s.view_stash(entry.clone(), cx)
                                    }
                                }
                                "branches" if e.click_count() >= 2 && !curr => {
                                    s.form = Some(Form {
                                        id: "checkout",
                                        title: "检出分支".into(),
                                        prompt: format!("切换到本地分支 {target}？"),
                                        fields: vec![],
                                        action: Some(FormAction::Git(Op::Switch(target.clone()))),
                                    });
                                    cx.notify();
                                }
                                _ => s.history_for(format!("refs/{group}/{target}"), cx),
                            }
                        })))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.sidebar_scroll)
        .size_full();
        let mut panel = col()
            .w(px(self.sidebar))
            .h_full()
            .flex_shrink_0()
            .pt(px(9.))
            .bg(rgb(palette().chrome));
        let narrow = self.sidebar < 180.;
        for (id, title, page, glyph) in [
            ("commit", "文件状态", Page::Files, "files"),
            ("history", "历史记录", Page::History, "rotate-ccw"),
            ("search", "搜索", Page::Search, "search"),
        ] {
            let active = self.page == page;
            panel = panel.child(
                row()
                    .id(("workspace", page as usize))
                    .h(px(34.))
                    .flex_shrink_0()
                    .gap(px(if narrow { 5. } else { 10. }))
                    .rounded(px(7.))
                    .mx(px(if narrow { 6. } else { 10. }))
                    .px(px(if narrow { 6. } else { 10. }))
                    .cursor_pointer()
                    .when(active, |d| {
                        d.bg(rgb(palette().nav_active))
                            .text_color(rgb(palette().link))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |d| d.hover(|d| d.bg(rgb(palette().hover))))
                    .child(icon(
                        glyph,
                        16.,
                        if active {
                            palette().link
                        } else {
                            palette().muted
                        },
                    ))
                    .child(ellipsis(title).flex_1())
                    .when(
                        page == Page::Files
                            && self.status.changed_paths > 0
                            && (!narrow || self.status.changed_paths < 100),
                        |d| d.child(count_badge(self.status.changed_paths)),
                    )
                    .on_click(cx.listener(move |s, _, w, cx| s.trigger(id, w, cx))),
            );
        }
        panel
            .child(div().mx(px(10.)).my(px(7.)).child(divider()))
            .child(
                div()
                    .mx(px(9.))
                    .mb(px(5.))
                    .child(Input::new(&self.ref_filter).small().cleanable(true)),
            )
            .child(
                flex()
                    .w_full()
                    .relative()
                    .overflow_hidden()
                    .child(side)
                    .child(Scrollbar::vertical(&self.sidebar_scroll)),
            )
            .children(
                [
                    ("explorer", "资源管理器", "folder-open"),
                    ("settings", "设置", "settings"),
                ]
                .into_iter()
                .map(|(id, label, glyph)| {
                    self.command_link(
                        id,
                        row()
                            .id(("side-action", id_index(&self.commands, id)))
                            .h(px(32.))
                            .flex_shrink_0()
                            .mx(px(10.))
                            .px(px(10.))
                            .gap(px(if narrow { 5. } else { 10. }))
                            .rounded(px(6.))
                            .when(narrow, |r| r.mx(px(6.)).px(px(6.)))
                            .child(icon(glyph, 16., palette().muted))
                            .child(ellipsis(label)),
                        cx,
                    )
                }),
            )
    }
    pub(super) fn splitter(&self, id: u8, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id(("split", id as usize))
            .flex_shrink_0()
            .bg(rgb(palette().panel))
            .border_color(rgb(palette().border))
            .when(id == 2, |d| {
                d.h(px(4.)).border_t_1().w_full().cursor_row_resize()
            })
            .when(id != 2, |d| {
                d.w(px(3.)).border_l_1().h_full().cursor_col_resize()
            })
            .hover(|d| d.bg(rgb(palette().splitter_hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, cx| {
                    s.splitter = Some(id);
                    cx.notify()
                }),
            )
    }
    fn footer(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let progress = self.sync.progress;
        let transmitting = self.sync.task.is_some();
        let note = if transmitting {
            if progress.cancelled {
                "正在停止传输…".into()
            } else if let Some(p) = progress.percent {
                format!("{}  {p}%", progress.stage)
            } else {
                format!("{}…", progress.stage)
            }
        } else if self.reading && !self.error && !self.busy {
            "正在加载历史记录…".into()
        } else {
            self.note.lines().next().unwrap_or("").to_owned()
        };
        row()
            .id("footer")
            .w_full()
            .h(px(26.))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(7.))
            .bg(rgb(if self.error {
                palette().error_bg
            } else {
                palette().panel
            }))
            .border_t_1()
            .border_color(rgb(palette().border))
            .text_color(rgb(if self.error {
                palette().danger
            } else {
                palette().muted
            }))
            .text_size(px(12.))
            .cursor_pointer()
            .when(self.error, |d| d.child(icon("info", 13., palette().danger)))
            .when(!self.error, |d| {
                d.child(div().size(px(6.)).rounded_full().bg(rgb(
                    if transmitting || self.busy || self.reading {
                        palette().warning
                    } else {
                        palette().success
                    },
                )))
            })
            .child(ellipsis(note).max_w(relative(0.6)))
            .when(transmitting, |bar| {
                bar.when_some(progress.percent, |bar, n| {
                    bar.child(
                        div()
                            .w(px(120.))
                            .h(px(5.))
                            .bg(rgb(palette().border))
                            .child(div().h_full().w(px(n as f32 * 1.2)).bg(rgb(palette().link))),
                    )
                })
                .when(progress.cancellable && !progress.cancelled, |bar| {
                    bar.child(
                        row()
                            .id("stop-transfer")
                            .cursor_pointer()
                            .px(px(8.))
                            .text_color(rgb(palette().link))
                            .child("取消传输  Esc")
                            .on_click(cx.listener(|s, _, _, cx| {
                                cx.stop_propagation();
                                s.cancel_transfer(cx)
                            })),
                    )
                })
            })
            .when(self.repo.is_some(), |d| {
                d.child(sep())
                    .child(icon("git-branch", 13., palette().muted))
                    .child(ellipsis(self.status.branch.clone()).max_w(px(140.)))
                    .when(
                        !transmitting && !self.error && !self.status.upstream.is_empty(),
                        |r| {
                            r.child(icon("cloud", 13., palette().muted))
                                .child(ellipsis(self.status.upstream.clone()).max_w(px(150.)))
                        },
                    )
            })
            .child(flex())
            .when_some(
                self.repo.as_ref().filter(|_| !transmitting && !self.error),
                |d, g| {
                    let path = g.path().display().to_string();
                    d.child(
                        row()
                            .id("status-repo")
                            .gap(px(6.))
                            .max_w(px(260.))
                            .child(icon("folder", 13., palette().muted))
                            .child(ellipsis(repo_title(g.path())))
                            .tooltip(move |w, cx| {
                                component::tooltip::Tooltip::new(path.clone()).build(w, cx)
                            }),
                    )
                },
            )
            .on_click(cx.listener(|s, _, _, cx| {
                if s.busy {
                    return;
                }
                s.form = Some(Form {
                    id: "about",
                    title: "操作信息".into(),
                    prompt: if let Some(repo) = s.repo.as_ref() {
                        format!(
                            "{}\n{}    {}",
                            s.note,
                            repo.path().display(),
                            s.status.branch
                        )
                    } else {
                        s.note.clone()
                    },
                    fields: vec![],
                    action: None,
                });
                cx.notify()
            }))
    }
}
fn id_index(reg: &Registry, id: &str) -> usize {
    reg.commands().iter().position(|cmd| cmd.id == id).unwrap()
}
impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.nav.trace)
            && matches!(self.page, Page::History | Page::Search)
            && !self.timeline.rows.is_empty()
        {
            w.on_next_frame(|_, _| timings::mark("history_rows_next_frame"));
            if let Some((oid, expected)) = self.nav.check_position.take() {
                let weak = cx.weak_entity();
                w.on_next_frame(move |_, cx| {
                    let Some(entity) = weak.upgrade() else { return };
                    let s = entity.read(cx);
                    let Some(i) = s.timeline.selected else { return };
                    let y = s.timeline_scroll.0.borrow().base_handle.offset().y
                        + px(i as f32 * navigation::HISTORY_ROW);
                    let kept = s.timeline.selected().is_some_and(|c| c.id == oid)
                        && f32::from(y - expected).abs() < 1.;
                    timings::mark(if kept {
                        "history_position_kept"
                    } else {
                        "history_position_changed"
                    });
                });
            }
        }
        if std::mem::take(&mut self.browser.trace_frame)
            && self.page == Page::Files
            && !self.browser.pending
        {
            let counts = self.browser.list.visible;
            let staged = counts.staged;
            let unstaged = counts.files - staged + counts.partial;
            w.on_next_frame(move |_, _| timings::frame(staged, unstaged));
        }
        if std::mem::take(&mut self.reset_inputs) {
            self.detail_files
                .input
                .update(cx, |v, c| v.set_value("", w, c));
            self.detail_files.order = workspace::Order::Status;
            self.browser.input.update(cx, |v, c| v.set_value("", w, c));
            self.ref_filter.update(cx, |v, c| v.set_value("", w, c));
            self.author_filter.update(cx, |v, c| v.set_value("", w, c));
            self.query.update(cx, |v, c| v.set_value("", w, c));
            self.focus.focus(w, cx);
        }
        if let Some(g) = &self.repo {
            self.draft = self
                .drafts
                .entry(g.path().to_owned())
                .or_insert_with(|| new_draft(w, cx))
                .clone();
        }
        self.restore_undo_draft(w, cx);
        self.receive_message(w, cx);
        let active = self
            .repo
            .as_ref()
            .map(|g| repo_title(g.path()))
            .unwrap_or_else(|| "本地仓库".to_string());
        if self.last_title != active {
            w.set_window_title(&format!("{active} - GitFlux"));
            self.last_title = active;
        }
        if self.splitter.is_none() {
            [self.sidebar, self.list_width, self.history_height] = layout::fit(
                [
                    w.viewport_size().width.into(),
                    w.viewport_size().height.into(),
                ],
                w.scale_factor(),
                self.desired,
                self.show_tabs(),
            );
        }
        // GPUI measures the diff's viewport during layout. Render once with
        // the measured width so split columns align even after a resize.
        let diff_layout = (self.selected.is_some()
            && self.summary.is_empty()
            && self.blame.is_none())
        .then(|| {
            (
                w.viewport_size().width - px(self.sidebar + self.list_width),
                self.conflict_preview.as_ref().is_some_and(|v| v.visible),
            )
        });
        if self.diff_layout != diff_layout {
            self.diff_layout = diff_layout;
            if diff_layout.is_some() {
                let weak = cx.weak_entity();
                w.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |_, cx| cx.notify());
                });
            }
        }
        self.probe_frame(w, cx);
        if (self.menu.is_some()
            || self.context.is_some()
            || self.form.as_ref().is_some_and(|f| f.fields.is_empty()))
            && !self.focus.is_focused(w)
        {
            self.focus.focus(w, cx);
        }
        if self.form.is_none() {
            self.keys_state.confirm = false;
        }
        let body = if self.page == Page::Home {
            self.home_view(cx)
        } else {
            row()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .items_start()
                .child(self.sidebar(cx))
                .child(self.splitter(1, cx))
                .child(if self.page == Page::Files {
                    self.files_view(w, cx)
                } else if self.page == Page::Stash {
                    self.stash_view(w, cx)
                } else {
                    self.log_view(w, cx)
                })
        };
        let display = self
            .prefs
            .display_for(self.repo.as_ref().map(Repository::path));
        col()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .font_family(display.font.clone())
            .text_size(px(display.size as f32))
            .text_color(rgb(palette().text))
            .bg(rgb(palette().surface))
            .on_key_down(cx.listener(Self::keys))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    if let Some(id) = s.splitter.take() {
                        match id {
                            1 => s.desired[0] = s.sidebar,
                            2 => s.desired[2] = s.history_height,
                            _ => s.desired[1] = s.list_width,
                        }
                        s.prefs.layout = Some(s.desired);
                        cx.notify();
                        if let Err(e) = s.prefs.save() {
                            s.fail(e)
                        }
                    }
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| {
                if !e.dragging() {
                    s.splitter = None;
                    return;
                }
                match s.splitter {
                    Some(1) => s.sidebar = f32::from(e.position.x).clamp(145., 340.),
                    Some(2) => {
                        s.history_height = (f32::from(e.position.y) - s.header_height()).clamp(
                            135.,
                            (f32::from(w.viewport_size().height) - layout::reserved(s.show_tabs()))
                                .max(135.),
                        )
                    }
                    Some(3) => {
                        s.list_width = (f32::from(e.position.x) - s.sidebar - 3.).clamp(
                            228.,
                            (f32::from(w.viewport_size().width) - s.sidebar - 348.).max(228.),
                        )
                    }
                    _ => return,
                }
                [s.sidebar, s.list_width, s.history_height] = layout::fit(
                    [
                        w.viewport_size().width.into(),
                        w.viewport_size().height.into(),
                    ],
                    w.scale_factor(),
                    [s.sidebar, s.list_width, s.history_height],
                    s.show_tabs(),
                );
                cx.notify();
            }))
            .child(self.menubar(w, cx))
            .when(self.show_tabs(), |d| d.child(self.tabs_bar(cx)))
            .child(self.toolbar_element(w, cx))
            .child(body)
            .when(self.updater.show_notice() && self.form.is_none(), |r| {
                r.child(self.update_notice(cx))
            })
            .child(self.footer(cx))
            .when_some(self.menu, |r, m| r.child(self.menu_popup(m, w, cx)))
            .when_some(self.context.as_ref(), |r, m| {
                r.child(self.context_menu(m, w, cx))
            })
            .when(self.organizer.is_some(), |r| {
                r.child(self.history_editor(cx))
            })
            .when(self.form.is_some(), |r| r.child(self.modal(cx)))
    }
}
#[cfg(test)]
mod tests {
    use super::menu_key;
    #[test]
    fn menu_mnemonics_are_distinct_and_match_the_windows_reference() {
        for (key, name) in [
            ("f", "文件"),
            ("e", "编辑"),
            ("v", "查看"),
            ("r", "仓库"),
            ("a", "操作"),
            ("t", "工具"),
            ("h", "帮助"),
        ] {
            assert_eq!(menu_key(key), Some(name));
            assert_eq!(menu_key(&key.to_uppercase()), Some(name));
        }
        assert_eq!(menu_key("enter"), None);
    }
}

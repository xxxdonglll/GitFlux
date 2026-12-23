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

impl Desktop {
    fn menubar(&self, cx: &mut Context<Self>) -> component::TitleBar {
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
        for (menu, key) in self.top_menus() {
            line = line.child(
                row()
                    .id(menu)
                    // Block the parent caption hitbox here, but leave the unused
                    // portion of the bar to native dragging and double clicks.
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .h_full()
                    .w(px(layout::menu_width()))
                    .justify_center()
                    .child(i18n::localize(menu))
                    .tooltip(move |w, cx| {
                        component::tooltip::Tooltip::new(format!("Alt+{key}")).build(w, cx)
                    })
                    .when(blocked, |r| r.opacity(0.5))
                    .when(!blocked, |r| {
                        r.cursor_pointer()
                            .when(self.menu_id() == Some(menu), |r| {
                                r.bg(rgb(palette().menu_active))
                            })
                            .hover(|r| r.bg(rgb(palette().menu_hover)))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.focus.focus(w, cx);
                                s.toggle_menu(menu);
                                cx.notify();
                            }))
                    }),
            );
        }
        component::TitleBar::new()
            .h(px(layout::TITLE))
            .pl(px(0.))
            .bg(rgb(palette().title))
            .text_color(rgb(palette().text))
            .child(line)
    }
    fn menu_popup(
        &self,
        menu: &Arc<top_menu::OpenMenu>,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let menu_id = self
            .top_menus()
            .position(|(id, _)| id == menu.id)
            .expect("visible menu");
        let bar_end = layout::MENU_START + layout::menu_width() * self.top_menus().count() as f32;
        let width = if menu.items.iter().any(|c| !c.shortcut.is_empty()) {
            i18n::ui().context_width + 64.
        } else {
            i18n::ui().context_width
        };
        let mut popup = col()
            .id("menu-panel")
            .track_scroll(&self.keys_state.menu_scroll)
            .max_h((w.viewport_size().height - px(layout::TITLE + 4.)).min(px(456.)))
            .overflow_y_scroll()
            .absolute()
            .occlude()
            .top(px(layout::TITLE))
            .left(px(
                layout::MENU_START + layout::menu_width() * menu_id as f32
            ))
            .w(px(width))
            .rounded(px(9.))
            .p(px(4.))
            .bg(rgb(palette().panel))
            .shadow_lg()
            .border_1()
            .border_color(rgb(palette().border))
            .on_mouse_down_out(cx.listener(move |s, event: &MouseDownEvent, _, cx| {
                // The bar handles switching and toggling its own menu.
                if event.position.y < px(layout::TITLE)
                    && event.position.x >= px(layout::MENU_START)
                    && event.position.x < px(bar_end)
                {
                    return;
                }
                s.menu = None;
                s.keys_state.clear_menu();
                cx.notify()
            }));
        for (i, command) in menu.items.iter().enumerate() {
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
                .child(ellipsis(i18n::localize(command.label)).flex_1())
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(palette().muted))
                        .child(command.shortcut.replace('-', "+").to_uppercase()),
                );
            let menu = menu.clone();
            popup = popup.child(if self.command_enabled(command.id) {
                view.cursor_pointer()
                    .hover(|r| r.bg(rgb(palette().tint)))
                    .on_click(cx.listener(move |s, _, w, cx| s.activate_menu(&menu, i, w, cx)))
            } else {
                view.opacity(0.42)
            });
        }
        popup
    }
    pub(super) fn has_local_repositories(&self) -> bool {
        !self.prefs.recent.is_empty() || !self.prefs.bookmarks.is_empty()
    }

    fn welcome(&self, short: bool, cx: &mut Context<Self>) -> Div {
        let t = i18n::ui();
        let p = palette();
        let mut actions = row().w_full().items_stretch().gap(px(12.));
        for (id, title, desc) in [
            (
                "open",
                t.add_existing_repository,
                t.choose_a_local_working_folder,
            ),
            (
                "clone",
                t.clone_repository,
                t.get_a_local_copy_from_a_remote,
            ),
            (
                "create",
                t.create_repository,
                t.initialize_git_in_an_empty_folder,
            ),
        ] {
            let cmd = self.commands.get(id).unwrap();
            let primary = id == "open";
            let card = col()
                .id(id)
                .flex_1()
                .p(px(if short { 10. } else { 16. }))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(if primary { p.link } else { p.border }))
                .bg(rgb(if primary { p.tint } else { p.panel }))
                .child(
                    row()
                        .child(icon(cmd.icon, 21., p.link))
                        .child(flex())
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.muted))
                                .child(cmd.shortcut.to_uppercase().replace('-', "+")),
                        ),
                )
                .child(
                    div()
                        .mt(px(if short { 4. } else { 12. }))
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(!short, |d| {
                    d.child(
                        div()
                            .mt(px(4.))
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(desc),
                    )
                });
            actions = actions.child(self.command_link(id, card, cx));
        }

        col()
            .gap(px(if short { 12. } else { 30. }))
            .flex_shrink_0()
            .child(
                row()
                    .gap(px(16.))
                    .child(img(Arc::clone(&APP_ICON)).size(px(48.)))
                    .child(
                        col()
                            .gap(px(2.))
                            .child(
                                row()
                                    .gap(px(12.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::BOLD)
                                            .text_size(px(28.))
                                            .child("GitFlux"),
                                    )
                                    .child(
                                        div()
                                            .rounded(px(5.))
                                            .px(px(7.))
                                            .py(px(2.))
                                            .bg(rgb(p.tint))
                                            .text_color(rgb(p.link))
                                            .text_size(px(12.))
                                            .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .text_color(rgb(p.muted))
                                    .child(t.home_tagline),
                            ),
                    ),
            )
            .child(actions)
    }

    fn home_features(compact: bool, short: bool) -> Div {
        let t = i18n::ui();
        let p = palette();
        let features = [
            ("sparkles", t.home_ai, t.home_ai_hint),
            ("git-merge", t.home_conflict, t.home_conflict_hint),
            ("zap", t.home_speed, t.home_speed_hint),
            ("undo-2", t.home_undo, t.home_undo_hint),
        ];
        let mut section = col()
            .mt(px(if short { 12. } else { 28. }))
            .gap(px(if short { 10. } else { 22. }))
            .flex_shrink_0()
            .child(divider());
        for group in features.chunks(if compact { 4 } else { 2 }) {
            let mut line = row().items_start().gap(px(if compact { 10. } else { 32. }));
            for &(glyph, title, hint) in group {
                let marker = div()
                    .flex_shrink_0()
                    .when(!compact, |d| d.rounded(px(8.)).bg(rgb(p.tint)).p(px(9.)))
                    .child(icon(glyph, if compact { 15. } else { 18. }, p.link));
                let entry = row()
                    .items_start()
                    .flex_1()
                    .min_w_0()
                    .gap(px(if compact { 6. } else { 12. }))
                    .child(marker)
                    .child(
                        col()
                            .flex_1()
                            .gap(px(5.))
                            .child(
                                div()
                                    .text_size(px(if compact { 12. } else { 15. }))
                                    .text_color(rgb(if compact { p.muted } else { p.text }))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .when(!compact, |d| {
                                d.child(
                                    div()
                                        .text_size(px(13.))
                                        .text_color(rgb(p.muted))
                                        .child(hint),
                                )
                            }),
                    );
                line = line.child(entry);
            }
            section = section.child(line);
        }
        section
    }

    fn home_view(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let populated = self.has_local_repositories();
        let short = w.viewport_size().height < px(610.);
        let mut panel = col()
            .w_full()
            .max_w(px(920.))
            .flex_shrink_0()
            .py(px(if short { 12. } else { 34. }))
            .px(px(40.));
        if populated {
            panel = panel.child(
                row()
                    .gap(px(12.))
                    .child(icon("folders", 24., palette().link))
                    .text_size(px(23.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(i18n::ui().local_repositories)
                    .child(flex())
                    .child(
                        div()
                            .w(px(280.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::NORMAL)
                            .child(Input::new(&self.repo_filter).cleanable(true)),
                    ),
            );
        } else {
            panel = panel.child(self.welcome(short, cx));
        }
        let query = self.repo_query.as_str();
        let mut n = 0usize;
        for (pinned, label, paths) in [
            (true, i18n::ui().bookmarks, &self.prefs.bookmarks),
            (false, i18n::ui().recent_repositories, &self.prefs.recent),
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
                                    i18n::ui().remove_bookmark
                                } else {
                                    i18n::ui().bookmark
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
        if populated && n == 0 && !query.is_empty() {
            panel = panel.child(
                div()
                    .p(px(18.))
                    .text_color(rgb(palette().muted))
                    .child(i18n::ui().no_matching_repositories),
            );
        }
        panel = panel.child(Self::home_features(populated, short));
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
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut count = 0;
        let mut groups = Vec::with_capacity(6);
        for (key, label, ico) in [
            ("branches", i18n::ui().local_branches, "git-branch"),
            ("tags", i18n::ui().tag_dialog, "tag"),
            ("remotes", i18n::ui().remotes, "cloud"),
            ("submodules", i18n::ui().module_group, "boxes"),
            ("stashes", i18n::ui().stash, "archive"),
            ("backups", i18n::ui().history_backups, "archive-restore"),
        ] {
            let hide = self.hidden.contains(key);
            let start = count;
            count += 1 + if hide {
                0
            } else if let Some(rows) = self.branch_trees.rows(key) {
                rows.len()
            } else if key == "submodules" {
                self.modules.rows()
            } else if key == "stashes" {
                self.refs.stashes.len()
            } else {
                self.group_items(key).len() + usize::from(key == "backups")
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
                                    .when(key == "submodules", |r| {
                                        r.on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(|s, e: &MouseDownEvent, _, cx| {
                                                s.popup(
                                                    context_menu::Target::Submodules,
                                                    e.position,
                                                    cx,
                                                )
                                            }),
                                        )
                                    })
                                    .child(icon(ico, 14., palette().muted))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if !s.hidden.remove(key) {
                                            s.hidden.insert(key);
                                        }
                                        cx.notify()
                                    })),
                            );
                        }
                        let mut pos = i - start - 1;
                        if key == "submodules" {
                            return s.submodule_row(pos, cx);
                        }
                        if key == "backups" {
                            if pos == 0 {
                                return Some(
                                    row()
                                        .id("open-recovery")
                                        .h(px(30.))
                                        .w_full()
                                        .pl(px(27.))
                                        .gap(px(7.))
                                        .cursor_pointer()
                                        .hover(|d| d.bg(rgb(palette().hover)))
                                        .text_color(rgb(palette().link))
                                        .text_size(px(13.))
                                        .child(icon("archive-restore", 14., palette().link))
                                        .child(ellipsis(i18n::ui().recovery_title))
                                        .on_click(
                                            cx.listener(|s, _, w, cx| s.open_recovery(w, cx)),
                                        ),
                                );
                            }
                            pos -= 1;
                        }
                        let mut depth = 0;
                        let n = if let Some(rows) = s.branch_trees.rows(key) {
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
                        if matches!(key, "branches" | "remotes" | "tags" | "backups") {
                            let name = target.clone();
                            item = item.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                    use context_menu::Target;
                                    s.popup(
                                        match key {
                                            "backups" => Target::Backup(name.clone()),
                                            "tags" => Target::Tag(name.clone()),
                                            "branches" => Target::Branch(name.clone()),
                                            _ => Target::Remote(name.clone()),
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
                                        title: i18n::ui().check_out_branch.into(),
                                        prompt: i18n::fmt!(switch_to_local_branch, target),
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
            ("commit", i18n::ui().file_status, Page::Files, "files"),
            ("history", i18n::ui().history, Page::History, "rotate-ccw"),
            ("search", i18n::ui().search, Page::Search, "search"),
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
                flex()
                    .w_full()
                    .relative()
                    .overflow_hidden()
                    .child(side)
                    .child(Scrollbar::vertical(&self.sidebar_scroll)),
            )
            .child(
                self.command_link(
                    "settings",
                    row()
                        .id("side-settings")
                        .h(px(32.))
                        .flex_shrink_0()
                        .mx(px(10.))
                        .px(px(10.))
                        .gap(px(if narrow { 5. } else { 10. }))
                        .rounded(px(6.))
                        .when(narrow, |r| r.mx(px(6.)).px(px(6.)))
                        .child(icon("settings", 16., palette().muted))
                        .child(ellipsis(i18n::ui().settings)),
                    cx,
                ),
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
        let mut note = if transmitting {
            if progress.cancelled {
                i18n::ui().stopping_transfer.into()
            } else if let Some((done, total)) = progress.files {
                let size = format!("{:.1}", progress.bytes_read as f64 / 1048576.);
                let files = i18n::fmt!(pull_progress, done, total, size);
                format!("{} · {files}", progress.stage)
            } else if let Some(p) = progress.percent {
                format!("{}  {p}%", progress.stage)
            } else {
                format!("{}…", progress.stage)
            }
        } else if self.reading && !self.error && !self.global_busy() {
            i18n::ui().loading_history.into()
        } else {
            self.note.lines().next().unwrap_or("").to_owned()
        };
        if transmitting {
            let secs = progress.elapsed_secs;
            note.push_str(&format!("  ·  {:02}:{:02}", secs / 60, secs % 60));
        }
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
                    if transmitting || self.global_busy() || self.reading {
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
                            .child(if progress.preparing_pull {
                                i18n::ui().pull_cancel_esc
                            } else {
                                i18n::ui().cancel_transfer_esc
                            })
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
                    title: i18n::ui().operation_details.into(),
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
            self.jump_input.update(cx, |v, c| v.set_value("", w, c));
            self.query.update(cx, |v, c| v.set_value("", w, c));
            self.focus.focus(w, cx);
        }
        if let Some(g) = &self.repo {
            // Rendering a scroll frame should not allocate a new path or
            // churn entity handles when the current draft is already bound.
            if let Some(draft) = self.drafts.get(g.path()) {
                if draft.entity_id() != self.draft.entity_id() {
                    self.draft = draft.clone();
                }
            } else {
                self.draft = new_draft(w, cx);
                self.drafts.insert(g.path().to_owned(), self.draft.clone());
            }
        }
        self.restore_undo_draft(w, cx);
        self.receive_message(w, cx);
        let active = self
            .repo
            .as_ref()
            .map(|g| repo_title(g.path()))
            .unwrap_or_else(|| i18n::ui().local_repositories.to_string());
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
        self.dismiss_stale_menu();
        if (self.menu.is_some()
            || self.context.is_some()
            || self.form.as_ref().is_some_and(|f| {
                f.fields.is_empty() && !matches!(f.action, Some(FormAction::Continue { .. }))
            }))
            && !self.focus.is_focused(w)
        {
            self.focus.focus(w, cx);
        }
        if self.form.is_none() {
            self.keys_state.confirm = false;
        }
        let body = if self.page == Page::Home {
            self.home_view(w, cx)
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
                        s.history_height = (f32::from(e.position.y) - layout::HEADER).clamp(
                            135.,
                            (f32::from(w.viewport_size().height) - layout::RESERVED).max(135.),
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
                );
                cx.notify();
            }))
            .child(self.menubar(cx))
            .child(self.toolbar_element(w, cx))
            .child(body)
            .when(self.updater.show_notice() && self.form.is_none(), |r| {
                r.child(self.update_notice(cx))
            })
            .child(self.footer(cx))
            .when_some(self.menu.as_ref(), |r, m| {
                r.child(self.menu_popup(m, w, cx))
            })
            .when_some(self.context.as_ref(), |r, m| {
                r.child(self.context_menu(m, w, cx))
            })
            .when(self.organizer.is_some(), |r| {
                r.child(self.history_editor(cx))
            })
            .when(self.form.is_some(), |r| r.child(self.modal(w, cx)))
    }
}

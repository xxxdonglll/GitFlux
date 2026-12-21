use super::*;

// Keep the targets stable while a background refresh replaces the ref list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Choice {
    Repository(PathBuf),
    Branch(String),
}

impl Choice {
    fn current(&self, s: &Desktop) -> bool {
        match self {
            Self::Repository(path) => s.repo.as_ref().is_some_and(|repo| repo.path() == path),
            Self::Branch(name) => name == &s.status.branch,
        }
    }

    pub(super) fn select(self, s: &mut Desktop, cx: &mut Context<Desktop>) {
        if s.busy || self.current(s) {
            return;
        }
        match self {
            Self::Repository(path) => s.open(path, None, cx),
            Self::Branch(name) if s.refs.branches.contains(&name) => s.run(Op::Switch(name), cx),
            Self::Branch(_) => s.fail(i18n::ui().local_branches_changed_select_again),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PickerKind {
    Repositories,
    LocalBranches,
}

impl PickerKind {
    fn choices(self, prefs: &native::Preferences, refs: &Refs) -> Vec<Choice> {
        match self {
            Self::Repositories => prefs.tabs.iter().cloned().map(Choice::Repository).collect(),
            Self::LocalBranches => refs.branches.iter().cloned().map(Choice::Branch).collect(),
        }
    }
}

#[derive(Clone)]
pub struct Picker {
    kind: PickerKind,
    pub(super) items: Vec<Choice>,
    pub(crate) scroll: UniformListScrollHandle,
}

impl Desktop {
    pub(crate) fn picker_button(
        &self,
        button: Stateful<Div>,
        kind: PickerKind,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // The popup dismisses on outside mouse-down. Avoid reopening it on the
        // same press when the user clicks its own trigger a second time.
        let open = matches!(self.context.as_ref().map(|p| &p.target),
            Some(Target::Picker(picker)) if picker.kind == kind);
        button
            .cursor_pointer()
            .hover(|r| r.bg(rgb(palette().hover)))
            .when(self.context.is_none() && self.menu.is_none(), |r| {
                r.tooltip(move |w, cx| {
                    let hint = match kind {
                        PickerKind::Repositories => i18n::ui().repository_picker_hint,
                        PickerKind::LocalBranches => i18n::ui().switch_local_branch,
                    };
                    component::tooltip::Tooltip::new(hint).build(w, cx)
                })
            })
            .when(open, |r| r.bg(rgb(palette().hover)))
            .when(!open, |r| {
                r.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, _, _, cx| s.show_picker(kind, cx)),
                )
            })
    }

    fn show_picker(&mut self, kind: PickerKind, cx: &mut Context<Self>) {
        let items = kind.choices(&self.prefs, &self.refs);
        let left = match kind {
            PickerKind::Repositories => 9.,
            PickerKind::LocalBranches => self.sidebar + 9.,
        };
        let scroll = UniformListScrollHandle::new();
        let current = items.iter().position(|item| item.current(self));
        if let Some(index) = current {
            scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        self.popup(
            Target::Picker(Picker {
                kind,
                items,
                scroll,
            }),
            point(px(left), px(layout::HEADER - 4.)),
            cx,
        );
        if matches!(
            self.context.as_ref().map(|p| &p.target),
            Some(Target::Picker(_))
        ) {
            self.keys_state.cursor = current;
        }
    }
}

impl Picker {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(super) fn menu(
        &self,
        pos: Point<Pixels>,
        w: &Window,
        cx: &mut Context<Desktop>,
    ) -> Stateful<Div> {
        let p = palette();
        let height = (w.viewport_size().height - pos.y - px(20.))
            .min(px(32. * self.len().clamp(1, 12) as f32));
        let menu = col()
            .id("toolbar-picker")
            .absolute()
            .occlude()
            .left(pos.x)
            .top(pos.y)
            .w(px(288.))
            .p(px(4.))
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.border))
            .shadow_lg()
            .rounded(px(9.))
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.context = None;
                s.keys_state.clear_menu();
                cx.notify();
            }));
        if self.items.is_empty() {
            return menu.child(row().h(height).px(px(9.)).text_color(rgb(p.muted)).child(
                match self.kind {
                    PickerKind::Repositories => i18n::ui().no_open_repositories,
                    PickerKind::LocalBranches => i18n::ui().no_local_branches,
                },
            ));
        }
        let list = uniform_list(
            "picker-list",
            self.len(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                let Some(Target::Picker(picker)) = s.context.as_ref().map(|p| &p.target) else {
                    return Vec::new();
                };
                range
                    .filter_map(|i| {
                        let item = picker.items.get(i)?;
                        let active = item.current(s);
                        let (glyph, label, hint) = match item {
                            Choice::Repository(path) => (
                                "folder-git-2",
                                repositories::tab_label(path, &s.prefs.tabs),
                                path.display().to_string(),
                            ),
                            Choice::Branch(name) => ("git-branch", name.clone(), name.clone()),
                        };
                        let p = palette();
                        Some(
                            row()
                                .id(("picker-item", i))
                                .h(px(32.))
                                .w_full()
                                .pl(px(9.))
                                .pr(px(15.))
                                .gap(px(8.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .when(active, |r| r.bg(rgb(p.nav_active)).text_color(rgb(p.link)))
                                .when(!active && s.keys_state.cursor == Some(i), |r| {
                                    r.bg(rgb(p.menu_selection))
                                })
                                .hover(|r| r.bg(rgb(p.hover)))
                                .child(icon(glyph, 15., if active { p.link } else { p.muted }))
                                .child(ellipsis(label).flex_1())
                                .when(active, |r| r.child(icon("check", 14., p.link)))
                                .tooltip(move |w, cx| {
                                    component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                                })
                                .on_click(
                                    cx.listener(move |s, _, w, cx| s.activate_context(i, w, cx)),
                                ),
                        )
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        menu.child(
            div()
                .relative()
                .w_full()
                .h(height)
                .overflow_hidden()
                .child(list)
                .child(Scrollbar::vertical(&self.scroll)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, PickerKind};
    use git_model::Refs;
    use platform::Preferences;

    #[test]
    fn branch_picker_excludes_remotes_and_tags_and_keeps_full_names() {
        let refs = Refs {
            branches: vec!["feature/one".into(), "main".into()],
            remotes: vec!["origin/topic".into()],
            tags: vec!["v1".into()],
            ..Default::default()
        };
        assert_eq!(
            PickerKind::LocalBranches.choices(&Default::default(), &refs),
            [
                Choice::Branch("feature/one".into()),
                Choice::Branch("main".into())
            ]
        );
    }

    #[test]
    fn repository_picker_keeps_open_order_and_excludes_bookmarks_and_recents() {
        let prefs = Preferences {
            tabs: vec!["b/project".into(), "a/project".into()],
            bookmarks: vec!["bookmarked".into()],
            recent: vec!["closed".into()],
            ..Default::default()
        };
        assert_eq!(
            PickerKind::Repositories.choices(&prefs, &Default::default()),
            [
                Choice::Repository("b/project".into()),
                Choice::Repository("a/project".into())
            ]
        );
    }
}

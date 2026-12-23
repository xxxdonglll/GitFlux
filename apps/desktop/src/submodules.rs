use super::*;
use context_menu::Target;

#[derive(Default)]
pub(super) struct Panel {
    cancel: Cancel,
    entries: Vec<repo_session::Submodule>,
    error: Option<String>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Panel {
    pub fn rows(&self) -> usize {
        self.entries.len() + usize::from(self.error.is_some())
    }

    pub(super) fn can_update(&self, path: &str) -> bool {
        self.entries.iter().any(|m| m.path == path && m.configured)
    }

    pub(super) fn can_update_all(&self) -> bool {
        !self.entries.is_empty() && self.entries.iter().all(|m| m.configured)
    }
}

impl Desktop {
    pub(super) fn refresh_submodules(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let cancel = engine::next(&mut self.modules.cancel);
        let check = cancel.clone();
        let epoch = self.epoch.repo;
        engine::worker(
            cx,
            move || repo.submodules(&cancel),
            move |s, result, _| {
                if check.cancelled() || epoch != s.epoch.repo {
                    return;
                }
                match result {
                    Ok(items) => {
                        s.modules.entries = items;
                        s.modules.error = None;
                    }
                    Err(err) => {
                        s.modules.entries.clear();
                        s.modules.error = Some(format!("{err:#}"));
                    }
                }
            },
        );
    }

    pub(super) fn open_submodule(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let epoch = self.epoch.repo;
        self.busy = true;
        engine::worker(
            cx,
            move || repo.submodule_root(&path, &Cancel::default()),
            move |s, result, cx| {
                if epoch != s.epoch.repo {
                    return;
                }
                s.busy = false;
                match result {
                    Ok(root) => s.open(root, None, cx),
                    Err(err) => {
                        s.fail(format!("{err:#}"));
                        s.refresh_submodules(cx);
                    }
                }
            },
        );
    }

    pub(super) fn submodule_row(
        &self,
        pos: usize,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let p = palette();
        let line = row()
            .id(("module", pos))
            .h(px(30.))
            .w_full()
            .pl(px(21.))
            .pr(px(9.))
            .gap(px(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .hover(|d| d.bg(rgb(palette().ref_hover)));
        if let Some(error) = self.modules.error.clone() {
            return Some(
                line.child(ellipsis(i18n::ui().module_retry).flex_1())
                    .text_color(rgb(p.danger))
                    .child(icon("refresh-cw", 14., p.muted))
                    .tooltip(move |w, cx| {
                        component::tooltip::Tooltip::new(error.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(|s, _, _, cx| s.refresh_submodules(cx))),
            );
        }
        let item = self.modules.entries.get(pos)?;
        let initialized = item.current.is_some();
        let (status, tint) = if !item.configured {
            (i18n::ui().module_unconfigured, p.warning)
        } else if item.conflict {
            (i18n::ui().module_conflict, p.danger)
        } else if item.dirty {
            (i18n::ui().module_changed, p.warning)
        } else if !initialized {
            (i18n::ui().uninitialized, p.muted)
        } else if item.pending() {
            (i18n::ui().module_pending, p.warning)
        } else {
            (i18n::ui().module_current, p.success)
        };
        let path = item.path.clone();
        let details = item.description();
        let target = Target::Submodule(path.clone(), initialized);
        let menu = target.clone();
        Some(
            line.child(icon("folder-git-2", 14., tint))
                .child(ellipsis(path.clone()).flex_1().min_w_0())
                .child(
                    div()
                        .id(("module-options", pos))
                        .text_size(px(11.))
                        .flex_shrink_0()
                        .text_color(rgb(tint))
                        .child(status)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                s.popup(menu.clone(), e.position, cx);
                            }),
                        ),
                )
                .tooltip(move |w, cx| {
                    component::tooltip::Tooltip::new(details.clone()).build(w, cx)
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        s.popup(target.clone(), e.position, cx)
                    }),
                )
                .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                    if s.busy || e.click_count() < 2 || s.context.is_some() {
                        return;
                    }
                    if initialized {
                        s.open_submodule(path.clone(), cx);
                    } else if s.modules.can_update(&path) {
                        s.inspect_submodule(path.clone(), cx);
                    } else {
                        s.fail(i18n::fmt!(module_missing_mapping, path));
                        cx.notify();
                    }
                })),
        )
    }
}

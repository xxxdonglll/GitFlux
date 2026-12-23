//! Dispatch overlays before background lists. Keep IME composition separate from commands.
use super::*;

#[derive(Default)]
pub(super) struct KeyState {
    pub cursor: Option<usize>,
    pub menu_scroll: ScrollHandle,
    pub confirm: bool,
    pub integration: Option<usize>,
    pub file_row: Option<usize>,
}
impl KeyState {
    pub fn clear_menu(&mut self) {
        self.cursor = None;
        self.menu_scroll = Default::default();
    }
}

fn cycle(n: usize, current: Option<usize>, backward: bool) -> Option<usize> {
    if n == 0 {
        return None;
    }
    Some(match current.filter(|&i| i < n) {
        Some(i) if backward => (i + n - 1) % n,
        Some(i) => (i + 1) % n,
        None if backward => n - 1,
        None => 0,
    })
}

fn menu_target(enabled: &[bool], current: Option<usize>, key: &str) -> Option<usize> {
    let mut i = if matches!(key, "home" | "end") {
        None
    } else {
        current
    };
    for _ in 0..enabled.len() {
        i = cycle(enabled.len(), i, matches!(key, "up" | "end"));
        if let Some(j) = i
            && enabled[j]
        {
            return i;
        }
    }
    None
}
pub(super) fn file_target(
    key: &str,
    i: usize,
    n: usize,
    step: usize,
    file: impl Fn(usize) -> bool,
) -> Option<usize> {
    if i >= n {
        return None;
    }
    let dest = match key {
        "home" => 0,
        "end" => n - 1,
        "pageup" => i.saturating_sub(step),
        "pagedown" => (i + step).min(n - 1),
        "up" => i.saturating_sub(1),
        "down" => (i + 1).min(n - 1),
        _ => return None,
    };
    if dest < i {
        (0..=dest)
            .rev()
            .find(|&j| file(j))
            .or_else(|| (dest..i).find(|&j| file(j)))
    } else if dest > i {
        (dest..n)
            .find(|&j| file(j))
            .or_else(|| (i + 1..dest).rev().find(|&j| file(j)))
    } else {
        None
    }
}

impl Desktop {
    pub(super) fn composing(&self, w: &Window, cx: &App) -> bool {
        let active = |input: &Entity<InputState>| {
            let state = input.read(cx);
            state.is_composing() && state.focus_handle(cx).is_focused(w)
        };
        if let Some(form) = &self.form
            && (form.fields.iter().any(active)
                || matches!(&form.action, Some(FormAction::Continue {editor, ..}) if editor.read(cx).is_composing()))
        {
            return true;
        }
        [
            &self.repo_filter,
            &self.jump_input,
            &self.query,
            &self.browser.input,
            &self.detail_files.input,
        ]
        .into_iter()
        .any(active)
            || (self.draft.read(cx).is_composing()
                && self.draft.read(cx).focus_handle(cx).is_focused(w))
    }

    pub(super) fn install_keys(w: &Window, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let id = w.window_handle().window_id();
        // Intercept only the keys which the input component normally binds before
        // bubbling. Ordinary text, clipboard shortcuts and cursor movement stay local.
        cx.intercept_keystrokes(move |event, w, cx| {
            let k = &event.keystroke;
            if !matches!(k.key.as_str(), "tab" | "enter" | "escape" | "f6")
                || w.window_handle().window_id() != id
            {
                return;
            }
            let _ = weak.update(cx, |s, cx| {
                if s.input_key(k, w, cx) {
                    cx.stop_propagation();
                }
            });
        })
        .detach();
    }

    fn input_key(&mut self, k: &Keystroke, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = k.key.as_str();
        let m = k.modifiers;
        if m.alt || m.platform {
            return false;
        }
        if self.composing(w, cx) {
            return true;
        }
        if self.context.is_some() || self.menu.is_some() || self.organizer.is_some() {
            return false;
        }
        if self.language_picker_key(k, w, cx) {
            return false;
        }
        if let Some(handled) = self.ai_picker_keys(k, w, cx) {
            return handled;
        }
        if let Some(form) = &self.form {
            if form.id == "pull-recovery" {
                if key == "escape" {
                    self.close_recovery(w, cx);
                }
                return true;
            }
            if key == "escape" {
                if self.close_conflict(w, cx) {
                    return true;
                }
                self.stop_key_test();
                self.cancel_settings_preview(w, cx);
                self.cancel_sync_dialog();
                self.form = None;
                self.active_panel = None;
                self.keys_state.confirm = false;
                self.focus.focus(w, cx);
                cx.notify();
                return true;
            }
            if let Some(FormAction::Continue { editor, .. }) = &form.action {
                let focus = editor.read(cx).focus_handle(cx);
                if key == "enter" && focus.is_focused(w) {
                    return false;
                }
                if key == "tab" && !m.control {
                    self.keys_state.confirm = focus.is_focused(w);
                    if self.keys_state.confirm {
                        self.focus.focus(w, cx);
                    } else {
                        focus.focus(w, cx);
                    }
                    cx.notify();
                    return true;
                }
            }
            if form.id == "sync-diverged" && !m.control {
                if key == "tab" {
                    self.keys_state.integration = cycle(3, self.keys_state.integration, m.shift);
                    cx.notify();
                    return true;
                }
                if key == "enter" && !self.busy {
                    match self.keys_state.integration {
                        Some(0) => self.integrate_pull(git_model::Integration::Merge, w, cx),
                        Some(1) => self.preview_pull(w, cx),
                        Some(2) => {
                            self.cancel_sync_dialog();
                            self.form = None;
                            self.focus.focus(w, cx);
                            cx.notify()
                        }
                        _ => {}
                    }
                    return true;
                }
            }
            if key == "tab" && m.control && form.id == "settings" {
                let tabs = ::settings::TABS;
                let at = tabs.iter().position(|(p, _)| *p == self.options.tab);
                if let Some(i) = cycle(tabs.len(), at, m.shift) {
                    self.select_options_tab(tabs[i].0, w, cx);
                }
                return true;
            }
            if form.id == "settings"
                && self.options.tab == ::settings::Page::Updates
                && key == "enter"
                && !m.control
            {
                self.update_action(cx);
                return true;
            }
            if key == "tab" && !m.control {
                if form.id == "settings" && self.focus_language(m.shift, w, cx) {
                    return true;
                }
                let order = if form.id == "settings" {
                    self.options.focus_order(self.repo.is_some())
                } else {
                    (0..form.fields.len()).collect()
                };
                let active = order
                    .iter()
                    .position(|&i| form.fields[i].read(cx).focus_handle(cx).is_focused(w));
                if let Some(pos) = cycle(order.len(), active, m.shift) {
                    form.fields[order[pos]].update(cx, |input, cx| input.focus(w, cx));
                } else if form.id != "sync-diverged" {
                    self.keys_state.confirm = !self.keys_state.confirm;
                    cx.notify();
                }
                return true;
            }
            if key == "enter" {
                let edit = form
                    .fields
                    .iter()
                    .any(|f| f.read(cx).focus_handle(cx).is_focused(w));
                let allowed = if form.id == "settings" {
                    m.control
                } else if form.fields.is_empty() {
                    self.keys_state.confirm || matches!(form.id, "about" | "about-gitflux")
                } else {
                    edit
                };
                if allowed && !self.busy && form.id != "sync-diverged" {
                    self.accept(w, cx);
                }
                return true;
            }
            return false;
        }
        if self.busy {
            return false;
        }
        if key == "enter"
            && m.control
            && !m.shift
            && self.page == Page::Files
            && self.draft.read(cx).focus_handle(cx).is_focused(w)
        {
            self.submit_commit(cx);
            return true;
        }
        if key == "escape" && !self.focus.is_focused(w) {
            self.focus.focus(w, cx);
            cx.notify();
            return true;
        }
        if key == "f6" && !m.control {
            let mut panes = vec![self.focus.clone()];
            if self.page == Page::Home {
                if self.has_local_repositories() {
                    panes.push(self.repo_filter.read(cx).focus_handle(cx));
                }
            } else {
                match self.page {
                    Page::Files => {
                        panes.push(self.browser.input.read(cx).focus_handle(cx));
                        panes.push(self.draft.read(cx).focus_handle(cx));
                    }
                    Page::History => panes.push(self.jump_input.read(cx).focus_handle(cx)),
                    Page::Search if self.nav.anchor.is_none() => {
                        panes.push(self.query.read(cx).focus_handle(cx))
                    }
                    _ => {}
                }
            }
            if matches!(self.page, Page::History | Page::Search)
                && self.timeline.selected().is_some()
            {
                panes.push(self.detail_files.input.read(cx).focus_handle(cx));
            }
            let at = panes.iter().position(|h| h.is_focused(w));
            if let Some(i) = cycle(panes.len(), at, m.shift) {
                panes[i].focus(w, cx);
            }
            cx.notify();
            return true;
        }
        false
    }
    pub(super) fn overlay_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &e.keystroke;
        let key = k.key.as_str();
        if self.menu.is_none() && self.context.is_none() {
            return false;
        }
        if key == "escape" {
            self.menu = None;
            self.context = None;
            self.keys_state.clear_menu();
            cx.notify();
            return true;
        }
        if self.dismiss_stale_menu() {
            cx.notify();
            return true;
        }
        if k.modifiers.alt && self.menu_key(key).is_some() {
            return false;
        }
        if let Some(menu) = self.menu_id()
            && matches!(key, "left" | "right")
        {
            let menus: Vec<_> = self.top_menus().map(|(id, _)| id).collect();
            let at = menus.iter().position(|m| *m == menu);
            if let Some(i) = cycle(menus.len(), at, key == "left") {
                self.toggle_menu(menus[i]);
            }
        }
        if matches!(key, "up" | "down" | "home" | "end" | "left" | "right") {
            if let Some(context_menu::Target::Picker(picker)) =
                self.context.as_ref().map(|p| &p.target)
            {
                let cursor = if matches!(key, "home" | "end") {
                    None
                } else {
                    self.keys_state.cursor
                };
                self.keys_state.cursor = cycle(picker.len(), cursor, matches!(key, "up" | "end"));
                if let Some(i) = self.keys_state.cursor {
                    picker.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
                }
                cx.notify();
                return true;
            }
            let enabled: Vec<_> = if let Some(p) = &self.context {
                self.context_entries(p)
                    .iter()
                    .map(|(cmd, _)| self.context_available(&p.target, cmd))
                    .collect()
            } else {
                self.menu
                    .iter()
                    .flat_map(|menu| &menu.items)
                    .map(|c| self.command_enabled(c.id))
                    .collect()
            };
            self.keys_state.cursor = menu_target(&enabled, self.keys_state.cursor, key);
            if let Some(i) = self.keys_state.cursor {
                self.keys_state.menu_scroll.scroll_to_item(i);
            }
            cx.notify();
        } else if matches!(key, "enter" | "space")
            && !e.is_held
            && let Some(i) = self.keys_state.cursor
        {
            if self.context.is_some() {
                self.activate_context(i, w, cx);
            } else if let Some(menu) = self.menu.clone() {
                self.activate_menu(&menu, i, w, cx);
            }
        }
        true
    }
    pub(super) fn list_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &e.keystroke;
        if k.modifiers.control || k.modifiers.alt {
            return false;
        }
        if k.key == "f10" && k.modifiers.shift && !e.is_held {
            let target = if self.page == Page::Files {
                self.selected.clone().map(context_menu::Target::File)
            } else if matches!(self.page, Page::History | Page::Search) {
                self.timeline
                    .selected()
                    .map(|c| context_menu::Target::Commit(c.id.clone()))
            } else {
                None
            };
            if let Some(t) = target {
                self.popup(t, point(px(self.sidebar + 16.), px(186.)), cx);
            }
            return true;
        }
        if self.page != Page::Files || self.browser.pending {
            return false;
        }
        if matches!(
            k.key.as_str(),
            "up" | "down" | "home" | "end" | "pageup" | "pagedown"
        ) {
            self.move_file(&k.key, k.modifiers.shift, w, cx);
            return true;
        }
        if k.key == "space"
            && !e.is_held
            && !k.modifiers.shift
            && let Some(f) = self.selected.clone()
            && f.side != Side::Commit
        {
            if self.browser.is_list()
                && f.side == Side::Worktree
                && self.files_selected.count() <= 1
            {
                self.toggle_check(self.keys_state.file_row, self.browser.generation, cx);
            } else if self.browser.is_list() {
                self.apply_selected(f.side, cx);
            } else if self.files_selected.count() > 1 {
                let has_work = self.browser.list.visible().any(|e| {
                    e.change(&self.status, Side::Worktree)
                        .is_some_and(|c| c.code != 'U' && self.files_selected.includes(c))
                });
                self.apply_selected(
                    if has_work {
                        Side::Worktree
                    } else {
                        Side::Index
                    },
                    cx,
                );
            } else if let Some(row) = self.keys_state.file_row {
                self.toggle_check(Some(row), self.browser.generation, cx);
            }
            return true;
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::{cycle, file_target, menu_target};
    #[test]
    fn menu_skips_disabled_entries_and_wraps() {
        let enabled = [false, true, false, true, false];
        assert_eq!(menu_target(&enabled, None, "down"), Some(1));
        assert_eq!(menu_target(&enabled, Some(1), "up"), Some(3));
        assert_eq!(menu_target(&enabled, Some(3), "down"), Some(1));
        assert_eq!(menu_target(&enabled, Some(1), "end"), Some(3));
        assert_eq!(menu_target(&[false; 4], None, "up"), None);
        assert_eq!(cycle(0, None, true), None);
        assert_eq!(cycle(3, Some(0), true), Some(2));
    }
    #[test]
    fn navigation_does_not_land_on_directories() {
        let file = |i| matches!(i, 1 | 2 | 6 | 8);
        for (k, from, dest) in [
            ("home", 8, 1),
            ("end", 1, 8),
            ("down", 2, 6),
            ("up", 6, 2),
            ("pageup", 8, 2),
            ("pagedown", 2, 6),
        ] {
            assert_eq!(file_target(k, from, 10, 4, file), Some(dest));
        }
        assert_eq!(file_target("down", 8, 10, 4, file), None);
    }
}

//! Application appearance is shared across tabs. A pending choice is kept
//! outside Preferences so layout writes cannot persist an unconfirmed preview.
use super::*;
use gpui_kit::component::ThemeMode;
use native::ThemePreference::{self, Dark, Light, System};

const MODES: [(ThemePreference, &str); 3] = [(Light, "浅色"), (Dark, "深色"), (System, "跟随系统")];

pub(super) struct Appearance {
    pub choice: ThemePreference,
    system_dark: bool,
}

impl Appearance {
    pub fn new(choice: ThemePreference, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let system_dark = ThemeMode::from(window.appearance()).is_dark();
        let state = Self {
            choice,
            system_dark,
        };
        set_palette(state.dark(), cx);
        cx.observe_window_appearance(window, |s, w, cx| {
            let dark = ThemeMode::from(w.appearance()).is_dark();
            if s.appearance.update(s.appearance.choice, dark) {
                s.refresh_palette(cx);
            }
        })
        .detach();
        state
    }
    fn dark(&self) -> bool {
        self.choice.is_dark(self.system_dark)
    }
    fn update(&mut self, choice: ThemePreference, system_dark: bool) -> bool {
        let previous = self.dark();
        self.choice = choice;
        self.system_dark = system_dark;
        previous != self.dark()
    }
}

impl Desktop {
    fn refresh_palette(&mut self, cx: &mut Context<Self>) {
        let dark = self.appearance.dark();
        set_palette(dark, cx);
        self.toolbar_cache = None;
        timings::mark(if dark { "theme_dark" } else { "theme_light" });
        cx.notify();
    }
    fn preview_theme(&mut self, choice: ThemePreference, cx: &mut Context<Self>) {
        if self.appearance.update(choice, self.appearance.system_dark) {
            self.refresh_palette(cx);
        } else {
            // The selected radio value can change without a color change.
            cx.notify();
        }
    }
    pub(super) fn cancel_theme_preview(&mut self, cx: &mut Context<Self>) {
        if self.form.as_ref().is_some_and(|form| form.id == "settings") {
            self.preview_theme(self.prefs.theme, cx);
            timings::mark("theme_preview_cancelled");
        }
    }
    pub(super) fn cycle_theme(&mut self, reverse: bool, cx: &mut Context<Self>) {
        let current = MODES
            .iter()
            .position(|(mode, _)| *mode == self.appearance.choice)
            .unwrap_or(1);
        let next = (current + if reverse { MODES.len() - 1 } else { 1 }) % MODES.len();
        self.preview_theme(MODES[next].0, cx);
    }
    pub(super) fn theme_picker(&self, cx: &mut Context<Self>) -> Div {
        let mut line = row()
            .gap(px(7.))
            .child(div().w(px(104.)).whitespace_nowrap().child("主题（全局）"));
        for (choice, label) in MODES {
            let active = self.appearance.choice == choice;
            let title = if active {
                format!("✓ {label}")
            } else {
                label.to_owned()
            };
            line = line.child(
                button(label, title, active)
                    .w(px(if choice == System { 103. } else { 76. }))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.focus.focus(w, cx);
                        s.preview_theme(choice, cx);
                    })),
            );
        }
        line.child(
            div()
                .text_size(px(12.))
                .text_color(rgb(palette().muted))
                .child("选中即可预览，保存到所有仓库"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Appearance, Dark, Light, System};
    #[test]
    fn preview_uses_latest_system_preference_on_cancel() {
        let mut state = Appearance {
            choice: System,
            system_dark: true,
        };
        assert!(!state.update(Dark, true));
        assert!(!state.update(Dark, false));
        assert!(state.dark());
        assert!(state.update(System, false));
        assert!(!state.dark());
        assert!(state.update(System, true));
        assert!(state.update(Light, true));
        assert!(!state.update(Light, false));
        assert!(!state.dark());
    }
}

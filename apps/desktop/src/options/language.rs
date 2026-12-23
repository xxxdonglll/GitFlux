use super::*;
use gpui_kit::component::{
    IndexPath,
    select::{Select, SelectEvent, SelectItem, SelectState},
};
use i18n::Language;

pub(super) fn placeholders() -> [SharedString; ApiKey as usize + 1] {
    let text = i18n::ui();
    let size = SharedString::from(i18n::fmt!(
        font_range_placeholder,
        native::limits::MIN_FONT_SIZE,
        native::limits::MAX_FONT_SIZE
    ));
    [
        text.leave_blank_for_system_git.into(),
        text.ui_font.into(),
        size.clone(),
        text.repository_font.into(),
        size,
        text.leave_blank_for_default_editor.into(),
        text.diff_tool_exe.into(),
        "{left} {right}".into(),
        text.merge_tool_exe.into(),
        "{base} {local} {remote} {merged}".into(),
        text.text_0_disables.into(),
        text.remote_name.into(),
        text.optional_validator_exe_outside_repository.into(),
        text.optional_unity_yamlmerge_exe.into(),
        text.recovery_keep.into(),
        text.api_key_placeholder.into(),
    ]
}

#[derive(Clone)]
pub(super) struct Item(Language);
impl SelectItem for Item {
    type Value = Language;
    fn title(&self) -> SharedString {
        self.0.name().into()
    }
    fn value(&self) -> &Language {
        &self.0
    }
}
type Picker = Entity<SelectState<Vec<Item>>>;
pub(super) struct Pickers {
    interface: Picker,
    pub(super) output: Picker,
    triggers: [FocusHandle; 2],
}

impl Pickers {
    pub(super) fn new(
        prefs: &native::Preferences,
        w: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        let mut picker = |value| {
            let index = Language::ALL
                .iter()
                .position(|l| *l == value)
                .map(|i| IndexPath::default().row(i));
            cx.new(|cx| SelectState::new(Language::ALL.map(Item).to_vec(), index, w, cx))
        };
        let interface = picker(prefs.language);
        let output = picker(prefs.ai_language);
        cx.subscribe_in(
            &interface,
            w,
            |s, _, event: &SelectEvent<Vec<Item>>, w, cx| {
                if let SelectEvent::Confirm(Some(lang)) = event {
                    s.preview_language(*lang, w, cx);
                }
            },
        )
        .detach();
        cx.subscribe(&output, |s, _, event: &SelectEvent<Vec<Item>>, cx| {
            if let SelectEvent::Confirm(Some(lang)) = event {
                s.options.ai_language = *lang;
                cx.notify();
            }
        })
        .detach();
        Self {
            triggers: [interface.focus_handle(cx), output.focus_handle(cx)],
            interface,
            output,
        }
    }
}

impl Desktop {
    pub(super) fn language_picker(&self, output: bool) -> Div {
        let Some(p) = &self.options.languages else {
            return div();
        };
        let (id, label, picker) = if output {
            ("output-language", i18n::ui().ai_output_language, &p.output)
        } else {
            ("ui-language", i18n::ui().language, &p.interface)
        };
        row()
            .gap(px(7.))
            .child(
                div()
                    .w(px(if output { 145. } else { 90. }))
                    .flex_shrink_0()
                    .child(label),
            )
            .child(
                Select::new(picker)
                    .id(id)
                    .accessibility_label(label)
                    .w(px(175.)),
            )
    }
    pub(crate) fn focus_language(&self, shift: bool, w: &mut Window, cx: &mut App) -> bool {
        let Some(p) = &self.options.languages else {
            return false;
        };
        if self.options.tab != Panel::Display {
            return false;
        }
        let Some(form) = self.form.as_ref() else {
            return false;
        };
        let order = self.options.focus_order(self.repo.is_some());
        let picker = p.interface.focus_handle(cx);
        let fields = order
            .iter()
            .map(|&i| form.fields[i].focus_handle(cx))
            .collect::<Vec<_>>();
        let mut handles = vec![picker];
        handles.extend(fields);
        let current = handles.iter().position(|f| f.is_focused(w));
        let next = match (current, shift) {
            (Some(i), true) => (i + handles.len() - 1) % handles.len(),
            (Some(i), false) => (i + 1) % handles.len(),
            (None, true) => handles.len() - 1,
            (None, false) => 0,
        };
        handles[next].focus(w, cx);
        true
    }
    pub(crate) fn language_picker_key(&self, key: &Keystroke, w: &Window, cx: &App) -> bool {
        if !self.form.as_ref().is_some_and(|f| f.id == "settings") {
            return false;
        }
        let Some(p) = &self.options.languages else {
            return false;
        };
        let (picker, trigger) = match self.options.tab {
            Panel::Display => (&p.interface, &p.triggers[0]),
            Panel::Ai => (&p.output, &p.triggers[1]),
            _ => return false,
        };
        picker.focus_handle(cx).is_focused(w)
            && (key.key == "enter" || (key.key == "escape" && !trigger.is_focused(w)))
    }
    pub(crate) fn cancel_settings_preview(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.as_ref().is_some_and(|f| f.id == "settings") {
            if let Some(p) = &self.options.selectors {
                p.agent.cancel.cancel();
            }
            self.options.rules.close_preview();
            self.preview_language(self.prefs.language, w, cx);
            self.cancel_theme_preview(cx);
        }
    }
    fn preview_language(&mut self, language: Language, w: &mut Window, cx: &mut Context<Self>) {
        if i18n::language() == language {
            return;
        }
        let old = i18n::ui();
        i18n::set_language(language);
        let new = i18n::ui();
        // Never replace free-form paths, Git output, or a user's draft.
        for (before, after) in [
            (old.ready, new.ready),
            (old.done, new.done),
            (old.options_saved, new.options_saved),
            (old.options_not_saved, new.options_not_saved),
            (old.opening_repository, new.opening_repository),
        ] {
            if self.note == before {
                self.note = after.into();
                break;
            }
        }
        if self.author_line.as_deref() == Some(old.set_git_name_and_email) {
            self.author_line = Some(new.set_git_name_and_email.into());
        }
        for (before, after) in [
            (old.loading_diff, new.loading_diff),
            (old.no_text_diff_to_display, new.no_text_diff_to_display),
            (old.loading_line_history, new.loading_line_history),
        ] {
            if self.summary == before {
                self.summary = after.into();
                break;
            }
        }
        self.toolbar_cache = None;
        self.history_labels = Default::default();
        for (input, text) in [
            (&self.browser.input, i18n::ui().filter_files_or_paths),
            (&self.detail_files.input, i18n::ui().filter_files_or_paths),
            (&self.query, i18n::ui().enter_keywords_and_press_enter),
            (&self.jump_input, i18n::ui().commit_id),
            (&self.repo_filter, i18n::ui().search_local_repositories),
        ] {
            input.update(cx, |state, cx| state.set_placeholder(text, w, cx));
        }
        for draft in std::iter::once(&self.draft).chain(self.drafts.values()) {
            draft.update(cx, |state, cx| {
                state.set_placeholder(i18n::ui().enter_commit_message, w, cx)
            });
        }
        if let Some(form) = self.form.as_ref() {
            for (field, text) in form.fields.iter().zip(placeholders()) {
                field.update(cx, |state, cx| state.set_placeholder(text, w, cx));
            }
        }
        self.probe_tools(cx);
        if timings::enabled() {
            timings::mark(&format!("language_{}", new.locale_code));
        }
        cx.notify();
    }
}

//! GITFLUX_CASE=ime only. Exercise the same UTF-16 callbacks as the window,
//! then deliver navigation keys exclusively to our own GPUI window.
use super::*;
use gpui_kit::{EntityInputHandler, Keystroke};

fn highlighted(s: &Desktop) -> Option<&'static str> {
    Some(s.menu.as_ref()?.items.get(s.keys_state.cursor?)?.id)
}

fn focused_field(s: &Desktop, i: usize, w: &Window, cx: &App) -> bool {
    s.form
        .as_ref()
        .and_then(|f| f.fields.get(i))
        .is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(w))
}
impl Desktop {
    pub(super) fn input_probe(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // Let each real scale-change event wake the probe, without spinning.
        if let Some(&expected) = self
            .diagnostics
            .iteration
            .checked_sub(35)
            .and_then(|i| [125, 150, 175, 200, 100].get(i))
            && (w.scale_factor() * 100.).round() as i32 != expected
        {
            return;
        }
        self.diagnostics.pending = true;
        let weak = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let key = weak.update(cx, |s, cx| {
                s.diagnostics.pending = false;
                let step = s.diagnostics.iteration;
                s.diagnostics.iteration += 1;
                let draft = s.draft.read(cx);
                let text = draft.value();
                let preedit = s.composing(w, cx);
                let in_draft = draft.focus_handle(cx).is_focused(w);
                let key = match step {
                    0 if text.is_empty() && !preedit => {
                        s.draft.update(cx, |d, cx| {
                            d.focus(w, cx);
                            d.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, cx);
                        });
                        None
                    }
                    1 if preedit && text == "zhong" => Some("enter"),
                    2 if preedit && text == "zhong" => {
                        s.draft.update(cx, |d, cx| {
                            d.replace_and_mark_text_in_range(None, "中文提", Some(3..3), w, cx)
                        });
                        Some("tab")
                    }
                    3 if preedit && text == "中文提" => {
                        s.draft.update(cx, |d, cx| {
                            d.replace_text_in_range(None, "中文提交 🚀", w, cx)
                        });
                        None
                    }
                    4 if in_draft && !preedit && text == "中文提交 🚀" => {
                        timings::mark("ime_composition_verified");
                        Some("shift-f6")
                    }
                    5 if s.browser.input.read(cx).focus_handle(cx).is_focused(w) => {
                        s.browser.input.update(cx, |f, c| {
                            f.replace_and_mark_text_in_range(None, "zhong", Some(5..5), w, c)
                        });
                        None
                    }
                    6 if preedit && s.browser.view.needle.is_empty() => {
                        s.browser
                            .input
                            .update(cx, |f, c| f.replace_text_in_range(None, "中文", w, c));
                        None
                    }
                    7 if !preedit && s.browser.view.needle == "中文" => {
                        s.browser
                            .input
                            .update(cx, |f, c| f.replace_text_in_range(Some(0..2), "", w, c));
                        None
                    }
                    8 if s.browser.view.needle.is_empty() && s.selected.is_some() => {
                        timings::mark("ime_filter_verified");
                        Some("f6")
                    }
                    9 if in_draft => Some("escape"),
                    10 if s.focus.is_focused(w)
                        && s.list_mode()
                        && s.browser.checked.count() == 0
                        && !s.status.unstaged.is_empty() =>
                    {
                        Some("ctrl-shift-a")
                    }
                    11 if s.list_mode() && s.browser.checked.count() == s.status.unstaged.len() => {
                        timings::mark("list_check_all_verified");
                        s.all_checks(false, cx);
                        None
                    }
                    12 if s.browser.checked.count() == 0 && s.focus.is_focused(w) => {
                        Some("shift-f10")
                    }
                    13 if s.context.is_some() => Some("down"),
                    14 if s.context.is_some() && s.keys_state.cursor.is_some() => Some("escape"),
                    15 if s.context.is_none() => Some("alt-f"),
                    16 if s.menu_id() == Some(i18n::id::FILE) => Some("right"),
                    17 if s.menu_id() == Some(i18n::id::REPOSITORY) => Some("alt-a"),
                    18 if s.menu_id() == Some(i18n::id::ACTIONS) => Some("home"),
                    19 if highlighted(s) == Some("copy-path") => Some("end"),
                    20 if highlighted(s) == Some("discard") => Some("alt-t"),
                    21 if s.menu_id() == Some(i18n::id::TOOLS) => Some("left"),
                    22 if s.menu_id() == Some(i18n::id::ACTIONS) => Some("alt-r"),
                    23 if s.menu_id() == Some(i18n::id::REPOSITORY) => Some("left"),
                    24 if s.menu_id() == Some(i18n::id::FILE) => Some("home"),
                    25 if highlighted(s) == Some("create") => Some("enter"),
                    26 if s.form.as_ref().is_some_and(|f| f.id == "create") => Some("escape"),
                    27 if s.form.is_none() => Some("f1"),
                    28 if s.form.as_ref().is_some_and(|f| f.id == "about-gitflux") => {
                        Some("escape")
                    }
                    29 if s.form.is_none() && s.menu.is_none() => {
                        timings::mark("menu_keys_verified");
                        None
                    }
                    30 if s.menu.is_none() && s.form.is_none() => {
                        s.trigger("remote", w, cx);
                        None
                    }
                    31 if focused_field(s, 0, w, cx) => Some("tab"),
                    32 if focused_field(s, 1, w, cx) => Some("shift-tab"),
                    33 if focused_field(s, 0, w, cx) => Some("escape"),
                    34 if s.form.is_none() && text == "中文提交 🚀" => {
                        timings::mark("keyboard_verified");
                        if std::env::var_os("GITFLUX_DPI_TEST").is_some() {
                            let end = text.encode_utf16().count();
                            s.draft.update(cx, |d, c| {
                                d.focus(w, c);
                                d.replace_and_mark_text_in_range(
                                    Some(end..end),
                                    "ceshi",
                                    Some(5..5),
                                    w,
                                    c,
                                );
                            });
                        } else {
                            s.diagnostics.done = true;
                        }
                        None
                    }
                    35..=39 if in_draft && preedit && text == "中文提交 🚀ceshi" => {
                        timings::mark("ime_dpi_preedit_kept");
                        if step == 39 {
                            s.draft
                                .update(cx, |d, c| d.replace_text_in_range(None, "测试", w, c));
                        }
                        None
                    }
                    40 if in_draft && !preedit && text == "中文提交 🚀测试" => {
                        timings::mark("ime_dpi_verified");
                        s.diagnostics.done = true;
                        None
                    }
                    _ => {
                        timings::mark(&format!("input_probe_failed_step_{step}"));
                        s.diagnostics.done = true;
                        None
                    }
                };
                cx.notify();
                key
            });
            if let Ok(Some(key)) = key {
                w.dispatch_keystroke(Keystroke::parse(key).expect("known test key"), cx);
            }
        });
    }
}

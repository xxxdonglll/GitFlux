use super::*;

#[derive(Default)]
pub(super) struct Checkpoint {
    pub(super) saving: bool,
    pub(super) edit: Option<bool>,
    pub(super) warn: bool,
    failed: bool,
    error: Option<String>,
}

impl Checkpoint {
    pub(super) fn failed(&mut self, error: &anyhow::Error) {
        *self = Self {
            failed: true,
            error: Some(format!("{}\n{error:#}", i18n::ui().ai_recovery_failed)),
            ..Default::default()
        };
    }
    // The click must come from a button that already disclosed the downgrade.
    pub(super) fn confirm(
        &mut self,
        saved: anyhow::Result<bool>,
        explicit_skip: bool,
    ) -> Option<bool> {
        let enabled = match saved {
            Ok(enabled) => enabled,
            Err(error) => {
                self.warn = false;
                self.error = Some(format!("{error:#}"));
                return None;
            }
        };
        let warned = self.warn;
        self.warn = self.failed && !enabled;
        self.error = None;
        if self.warn && !(warned && explicit_skip) {
            return None;
        }
        Some(enabled)
    }
    fn saved(&mut self, enabled: bool) {
        self.warn = !enabled;
        self.edit = None;
        self.error = None;
    }

    pub(super) fn label(&self, partial: bool, rebase: bool) -> &'static str {
        let t = i18n::ui();
        if self.warn {
            if partial {
                t.ai_recovery_skip_partial
            } else {
                t.ai_recovery_skip
            }
        } else if self.failed || self.error.is_some() {
            t.ai_recovery_retry
        } else if partial {
            t.ai_apply_partial
        } else if rebase {
            t.ai_rebase_confirm
        } else {
            t.ai_apply_preview
        }
    }
}

impl Desktop {
    pub(super) fn checkpoint_controls(
        &self,
        checkpoint: &Checkpoint,
        configurable: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = i18n::ui();
        let p = palette();
        let mut panel = col().gap(px(8.));
        if let Some(error) = &checkpoint.error {
            panel = panel.child(
                div()
                    .p(px(9.))
                    .rounded(px(6.))
                    .bg(rgb(p.warning_bg))
                    .child(error.clone()),
            );
        }
        if checkpoint.warn {
            panel = panel.child(
                div()
                    .text_color(rgb(p.warning))
                    .child(t.ai_recovery_warning),
            );
        }
        if !checkpoint.failed || !configurable {
            return panel;
        }
        if let Some(enabled) = checkpoint.edit {
            panel
                .child(
                    Self::recovery_toggle(enabled).on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(live) = &mut s.ai.conflict {
                            live.checkpoint.edit = Some(!enabled);
                        }
                        cx.notify();
                    })),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.muted))
                        .child(t.ai_recovery_hint),
                )
                .child(
                    row()
                        .gap(px(8.))
                        .justify_end()
                        .child(
                            button("cancel-checkpoint", t.cancel, false).on_click(cx.listener(
                                |s, _, _, cx| {
                                    if let Some(live) = &mut s.ai.conflict {
                                        live.checkpoint.edit = None;
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            button("save-checkpoint", t.save, true).on_click(cx.listener(
                                |s, _, _, cx| {
                                    let Some(live) = &mut s.ai.conflict else {
                                        return;
                                    };
                                    let state = &mut live.checkpoint;
                                    let Some(value) = state.edit else { return };
                                    match native::Preferences::save_ai_recovery(value) {
                                        Ok(()) => {
                                            s.prefs.ai_recovery = value;
                                            state.saved(value);
                                        }
                                        Err(error) => state.error = Some(format!("{error:#}")),
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                )
        } else {
            panel.child(row().child(
                button("edit-checkpoint", t.ai_recovery_settings, false).on_click(cx.listener(
                    |s, _, _, cx| {
                        let Some(live) = &mut s.ai.conflict else {
                            return;
                        };
                        match native::Preferences::saved_ai_recovery() {
                            Ok(value) => live.checkpoint.edit = Some(value),
                            Err(error) => live.checkpoint.error = Some(format!("{error:#}")),
                        }
                        cx.notify();
                    },
                )),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Checkpoint;
    #[test]
    fn ordinary_off_and_unreadable_settings_are_distinct() {
        let mut state = Checkpoint::default();
        assert_eq!(state.confirm(Ok(false), false), Some(false));
        assert!(!state.warn);
        assert_eq!(state.confirm(Err(anyhow::anyhow!("locked")), false), None);
        assert_eq!(state.error.as_deref(), Some("locked"));
        assert_eq!(state.confirm(Ok(true), false), Some(true));
    }

    #[test]
    fn a_failed_checkpoint_needs_explicit_consent_to_downgrade() {
        for inline in [true, false] {
            let mut state = Checkpoint::default();
            state.failed(&anyhow::anyhow!("disk full"));
            assert!(state.error.as_ref().unwrap().contains("disk full"));
            if inline {
                state.edit = Some(false);
                state.edit.take();
                assert!(!state.warn);
                state.saved(false);
            } else {
                assert_eq!(state.confirm(Ok(false), false), None);
            }
            assert_eq!(state.label(false, true), i18n::ui().ai_recovery_skip);
            assert_eq!(
                state.label(true, false),
                i18n::ui().ai_recovery_skip_partial
            );
            assert_eq!(state.confirm(Ok(false), false), None);
            assert_eq!(state.confirm(Ok(false), true), Some(false));
            assert_eq!(state.confirm(Ok(true), true), Some(true));
            assert!(!state.warn);
        }
    }
}

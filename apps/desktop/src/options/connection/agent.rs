use super::*;
use conflict_agent::{Kind, Program, TrialFailure};
mod trial;
use trial::{Outcome, Trial};

#[derive(Default)]
pub(crate) struct PanelState {
    pub(crate) cancel: Cancel,
    program: Option<Program>,
    alternatives: Vec<Program>,
    status: String,
    running: bool,
    details: bool,
    confirm: bool,
    trial: Option<Trial>,
    login_code: Option<String>,
}
impl PanelState {
    pub(super) fn should_recheck(&self) -> bool {
        self.confirm || self.trial.is_some()
    }
    fn picker_token(&mut self) -> Cancel {
        // Keep the successful trial watcher alive if the picker is dismissed.
        // After a stopped or failed action the old token is already invalid.
        if self.cancel.cancelled() {
            self.cancel = Cancel::default();
        }
        self.cancel.clone()
    }
    fn scan(&mut self) -> Cancel {
        let token = engine::next(&mut self.cancel);
        self.status = i18n::ui().agent_detecting.into();
        self.trial = None;
        self.running = true;
        self.program = None;
        self.alternatives.clear();
        self.confirm = false;
        self.login_code = None;
        token
    }
    fn detected(
        &mut self,
        token: &Cancel,
        result: anyhow::Result<(Option<Program>, bool)>,
        ai: &native::AiPreferences,
    ) {
        if token.cancelled() {
            return;
        }
        self.running = false;
        let t = i18n::ui();
        self.status = match result {
            Ok((Some(exe), auth)) => {
                let label = if !exe.trusted(ai) {
                    t.agent_untrusted
                } else if !exe.alternate() && !exe.native_allowed() && !auth {
                    t.agent_native_required
                } else if auth {
                    t.agent_pending
                } else {
                    t.agent_needs_login
                };
                self.program = Some(exe);
                label.into()
            }
            Ok((None, _)) => t.agent_absent.into(),
            Err(e) => e.to_string(),
        };
    }
    fn begin_action(&mut self, login: bool) -> Option<Cancel> {
        if self.running || (!login && !self.confirm) {
            return None;
        }
        self.confirm = false;
        self.trial = (!login).then(Trial::new);
        self.running = true;
        if login {
            self.status = i18n::ui().agent_login_wait.into();
        }
        Some(engine::next(&mut self.cancel))
    }
    fn complete(&mut self, token: &Cancel, result: anyhow::Result<String>) -> bool {
        if token.cancelled() {
            return false;
        }
        if let Some(trial) = &mut self.trial {
            let outcome = match result {
                Ok(model) => Outcome::Passed(model),
                Err(e) => Outcome::Failed(TrialFailure::diagnose(trial.progress.stage(), &e)),
            };
            trial.finish(outcome);
        } else {
            self.status = result.unwrap_or_else(|e| e.to_string());
        }
        self.running = false;
        self.login_code = None;
        true
    }
    fn stop(&mut self) {
        self.cancel.cancel();
        self.login_code = None;
        self.running = false;
        if let Some(trial) = &mut self.trial {
            trial.finish(Outcome::Cancelled);
        } else {
            self.status = i18n::ui().stopped_waiting.into();
        }
    }
}
impl Drop for PanelState {
    fn drop(&mut self) {
        self.cancel.cancel()
    }
}
impl Selectors {
    fn kind(&self) -> Kind {
        if self.chat() { Kind::Codex } else { Kind::Dsh }
    }
}
impl Desktop {
    pub(in crate::options) fn detect_agent(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.options.selectors.as_mut() else {
            return;
        };
        let kind = p.kind();
        let draft = p.draft.clone();
        let repo = self.repo.as_ref().map(|r| r.path().to_owned());
        let token = p.agent.scan();
        let c = token.clone();
        engine::worker(
            cx,
            move || {
                let (selected, others) =
                    kind.settings_scan(&draft, repo.as_deref(), &|| c.cancelled());
                let selected = selected.map(|p| {
                    let auth = p.as_ref().is_some_and(Program::login_detected);
                    (p, auth)
                });
                Ok((selected, others))
            },
            move |s, result, _| {
                if token.cancelled() {
                    return;
                }
                let Some(p) = s.options.selectors.as_mut().filter(|p| p.kind() == kind) else {
                    return;
                };
                let (selected, others) = result.unwrap_or_else(|e| (Err(e), vec![]));
                p.agent.alternatives = others;
                p.agent.detected(&token, selected, &p.draft);
            },
        )
    }
    fn choose_agent(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.options.selectors.as_mut() else {
            return;
        };
        let kind = p.kind();
        let token = p.agent.picker_token();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(i18n::ui().agent_browse.into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.first()
            {
                let _ = this.update(cx, |s, cx| {
                    if token.cancelled() {
                        return;
                    }
                    if let Some(p) = s.options.selectors.as_mut().filter(|p| p.kind() == kind) {
                        kind.select(&mut p.draft, Some(path.clone()), None);
                        s.detect_agent(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
    fn agent_action(&mut self, login: bool, cx: &mut Context<Self>) {
        let Some(p) = self.options.selectors.as_mut() else {
            return;
        };
        let Some(program) = p.agent.program.clone().filter(|v| v.trusted(&p.draft)) else {
            return;
        };
        if login && !program.alternate() {
            return;
        }
        let Some(token) = p.agent.begin_action(login) else {
            return;
        };
        let c = token.clone();
        let progress = p.agent.trial.as_ref().map(|v| v.progress.clone());
        if progress.is_some() {
            self.tick_agent_trial(token.clone(), cx);
        }
        let show = token.clone();
        let (send, recv) = async_channel::bounded(1);
        cx.spawn(async move |this, cx| {
            if let Ok(code) = recv.recv().await {
                let _ = this.update(cx, |s, cx| {
                    if !show.cancelled()
                        && let Some(p) = s.options.selectors.as_mut()
                    {
                        p.agent.login_code = Some(code);
                        cx.open_url("https://auth.openai.com/codex/device");
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        engine::worker(
            cx,
            move || {
                if let Some(progress) = progress {
                    let changed = program.watch_package()?;
                    let model = program.trial_with_progress(&|| c.cancelled(), &progress)?;
                    anyhow::ensure!(!changed(), i18n::ui().agent_stale);
                    let observed = program
                        .observed_files()
                        .ok_or_else(|| anyhow::anyhow!(i18n::ui().agent_stale))?;
                    Ok((model, Some((program, observed, changed))))
                } else {
                    program.login(&|| c.cancelled(), |code| {
                        let _ = send.try_send(code);
                    })?;
                    Ok((i18n::ui().agent_login_done.to_string(), None))
                }
            },
            move |s, result, cx| {
                if token.cancelled() {
                    return;
                }
                if let Some(p) = s.options.selectors.as_mut() {
                    let (status, watch) = match result {
                        Ok((message, watch)) => (Ok(message), watch),
                        Err(error) => (Err(error), None),
                    };
                    if !p.agent.complete(&token, status) {
                        return;
                    }
                    let Some((program, observed, changed)) = watch else {
                        token.cancel();
                        return;
                    };
                    program.remember(&mut p.draft);
                    cx.spawn(async move |this, cx| {
                        let executor = cx.background_executor().clone();
                        let clock = executor.clone();
                        let stop = token.clone();
                        executor
                            .spawn(async move {
                                while !stop.cancelled()
                                    && !changed()
                                    && program.observed_files().as_ref() == Some(&observed)
                                {
                                    clock.timer(std::time::Duration::from_secs(2)).await;
                                }
                            })
                            .await;
                        if !token.cancelled() {
                            let _ = this.update(cx, |s, cx| {
                                if !token.cancelled() {
                                    s.detect_agent(cx);
                                    cx.notify()
                                }
                            });
                        }
                    })
                    .detach();
                }
            },
        );
        cx.notify()
    }
    pub(super) fn agent_panel(&self, p: &Selectors, cx: &mut Context<Self>) -> Div {
        let t = i18n::ui();
        let a = &p.agent;
        let kind = p.kind();
        let trusted = a.program.as_ref().is_some_and(|v| v.trusted(&p.draft));
        let name = kind.label();
        let mut panel =
            col()
                .gap(px(7.))
                .border_1()
                .border_color(rgb(palette().border))
                .rounded(px(7.))
                .p(px(10.))
                .child(
                    row()
                        .gap(px(7.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("{} · {name}", t.agent_title)),
                        )
                        .child(flex())
                        .child(button("agent-details", t.agent_details, false).on_click(
                            cx.listener(|s, _, _, cx| {
                                if let Some(p) = &mut s.options.selectors {
                                    p.agent.details = !p.agent.details
                                }
                                cx.notify()
                            }),
                        )),
                )
                .when(a.trial.is_none(), |panel| {
                    panel.child(
                        div()
                            .text_color(rgb(palette().muted))
                            .child(a.status.clone()),
                    )
                });
        if let Some(program) = &a.program {
            let mut line = vec![kind.protocol()];
            if program.is_desktop() {
                line.push("DeepSeek Harness · Electron")
            }
            if program.is_node() {
                line.push("Node.js")
            }
            if !program.version_label().is_empty() {
                line.push(program.version_label())
            }
            if program.signed() {
                line.push(t.agent_signed)
            }
            panel = panel
                .child(
                    div()
                        .text_color(rgb(palette().link))
                        .child(line.join(" · ")),
                )
                .child(div().text_size(px(12.)).child(format!(
                    "{} · {}",
                    t.agent_source,
                    program.login_label()
                )));
            let entry = program.cli_entry();
            for (index, (label, path)) in [
                (t.agent_exec_path, Some(program.executable())),
                (t.agent_cli_path, entry.as_deref()),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(path) = path {
                    let full = path.display().to_string().replace('/', "\\");
                    let visible = full.replace('\\', "\\\u{200b}");
                    panel = panel.child(
                        row()
                            .items_start()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(rgb(palette().muted))
                                    .child(label),
                            )
                            .child(div().min_w_0().flex_1().text_size(px(12.)).child(visible))
                            .child(
                                button(("agent-copy-path", index), t.agent_copy_path, false)
                                    .h(px(24.))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            full.clone(),
                                        ));
                                    })),
                            ),
                    );
                }
            }
        }
        if a.details || !trusted && (a.program.is_some() || !a.alternatives.is_empty()) {
            if a.program.is_none()
                && let Some(path) = kind.configured(&p.draft)
            {
                panel = panel.child(div().min_w_0().text_size(px(12.)).child(format!(
                    "{} · {}",
                    t.agent_browse,
                    path.display()
                )))
            }
            if let Some(v) = &a.program {
                panel = panel.child(
                    div()
                        .text_size(px(11.))
                        .child(format!("SHA-256 · {}", v.fingerprint)),
                );
            }
            if a.program.as_ref().is_some_and(Program::is_node) {
                panel = panel.child(div().text_size(px(12.)).child(t.agent_manifest));
            }
            if a.program.as_ref().is_some_and(Program::is_desktop) {
                panel = panel.child(div().text_size(px(12.)).child(t.agent_desktop_manifest));
            }
            if trusted {
                panel = panel.child(t.agent_trusted);
            }
            if !a.running && !a.confirm {
                if !a.alternatives.is_empty() {
                    panel = panel.child(t.agent_other_versions);
                    for (i, other) in a.alternatives.iter().enumerate() {
                        let path = other.path.clone();
                        panel = panel.child(
                            row()
                                .gap(px(6.))
                                .child(button(("agent-pick", i), t.agent_browse, false).on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        if let Some(p) = s
                                            .options
                                            .selectors
                                            .as_mut()
                                            .filter(|p| p.kind() == kind)
                                        {
                                            kind.select(&mut p.draft, Some(path.clone()), None);
                                            s.detect_agent(cx);
                                            cx.notify();
                                        }
                                    }),
                                ))
                                .child(
                                    div()
                                        .min_w_0()
                                        .text_size(px(12.))
                                        .child(other.path.display().to_string()),
                                ),
                        );
                    }
                }
                if let Some(program) = &a.program {
                    let (native, other) = match kind {
                        Kind::Codex => (t.agent_native_codex, t.agent_dedicated),
                        Kind::Dsh => (t.agent_native_dsh, t.agent_key),
                    };
                    let mut sources = row().flex_wrap().gap(px(6.));
                    for (id, label, value) in
                        [("agent-native", native, false), ("agent-alt", other, true)]
                    {
                        sources = sources.child(
                            choice(id, label, program.alternate() == value).on_click(cx.listener(
                                move |s, _, _, cx| {
                                    if let Some(p) = s
                                        .options
                                        .selectors
                                        .as_mut()
                                        .filter(|p| p.kind() == kind && !p.agent.running)
                                    {
                                        match kind {
                                            Kind::Codex => p.draft.codex_use_dedicated = value,
                                            Kind::Dsh => p.draft.dsh_use_key = value,
                                        }
                                        s.detect_agent(cx);
                                        cx.notify();
                                    }
                                },
                            )),
                        );
                    }
                    panel = panel.child(sources).child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(palette().muted))
                            .child(t.agent_switch_notice),
                    );
                }
                let direct = kind.direct(&p.draft);
                let mut route = row().flex_wrap().gap(px(6.));
                for (id, label, value) in [
                    ("agent-system", t.agent_system, false),
                    ("agent-direct", t.agent_direct, true),
                ] {
                    route = route.child(choice(id, label, direct == value).on_click(cx.listener(
                        move |s, _, _, cx| {
                            if let Some(p) = s
                                .options
                                .selectors
                                .as_mut()
                                .filter(|p| p.kind() == kind && !p.agent.running)
                            {
                                match kind {
                                    Kind::Codex => p.draft.codex_direct = value,
                                    Kind::Dsh => p.draft.dsh_direct = value,
                                }
                                s.detect_agent(cx);
                                cx.notify();
                            }
                        },
                    )));
                }
                panel = panel.child(route).child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(palette().muted))
                        .child(t.agent_direct_hint),
                );
            }
        }
        let mut actions = row().flex_wrap().gap(px(6.));
        if a.running {
            if let Some(code) = &a.login_code {
                panel = panel.child(
                    div()
                        .text_color(rgb(palette().link))
                        .child(format!("auth.openai.com/codex/device · {code}")),
                );
            }
            actions = actions.child(button("agent-stop", t.cancel, false).on_click(cx.listener(
                |s, _, _, cx| {
                    if let Some(p) = &mut s.options.selectors {
                        p.agent.stop();
                    }
                    cx.notify();
                },
            )));
        } else if a.confirm {
            panel = panel.child(
                div()
                    .text_color(rgb(palette().warning))
                    .child(t.agent_notice),
            );
            actions = actions
                .child(
                    button("agent-run", t.agent_confirm, true)
                        .on_click(cx.listener(|s, _, _, cx| s.agent_action(false, cx))),
                )
                .child(
                    button("agent-decline", t.cancel, false).on_click(cx.listener(
                        |s, _, _, cx| {
                            if let Some(p) = &mut s.options.selectors {
                                p.agent.confirm = false
                            }
                            cx.notify()
                        },
                    )),
                );
        } else {
            if a.program
                .as_ref()
                .is_some_and(|v| !trusted || (!v.alternate() && !v.native_allowed()))
            {
                actions = actions.child(button("agent-trust", t.agent_trust, true).on_click(
                    cx.listener(|s, _, _, cx| {
                        if let Some(p) = &mut s.options.selectors
                            && let Some(v) = p.agent.program.as_ref()
                        {
                            v.kind
                                .select(&mut p.draft, Some(v.path.clone()), Some(v.approval()));
                            s.detect_agent(cx);
                        }
                        cx.notify()
                    }),
                ));
            } else if trusted {
                let label = if a.trial.as_ref().is_some_and(Trial::retryable) {
                    t.agent_trial_retry
                } else {
                    t.agent_try
                };
                actions = actions.child(button("agent-test", label, true).on_click(cx.listener(
                    |s, _, _, cx| {
                        if let Some(p) = &mut s.options.selectors {
                            p.agent.confirm = true
                        }
                        cx.notify()
                    },
                )));
                if kind == Kind::Codex && p.draft.codex_use_dedicated {
                    actions = actions.child(
                        button("agent-login", t.agent_login, false)
                            .on_click(cx.listener(|s, _, _, cx| s.agent_action(true, cx))),
                    );
                }
                panel = panel.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(palette().muted))
                        .child(match kind {
                            Kind::Codex => t.agent_codex_hint,
                            Kind::Dsh => t.agent_dsh_auth,
                        }),
                );
            }
            actions = actions.child(button("agent-refresh", t.agent_detect, false).on_click(
                cx.listener(|s, _, _, cx| {
                    s.detect_agent(cx);
                    cx.notify()
                }),
            ));
            if a.details || !trusted {
                actions = actions.child(
                    button("agent-select", t.agent_browse, false)
                        .on_click(cx.listener(|s, _, _, cx| s.choose_agent(cx))),
                );
                if kind.configured(&p.draft).is_some() {
                    actions = actions.child(button("agent-auto", t.agent_auto, false).on_click(
                        cx.listener(move |s, _, _, cx| {
                            if let Some(p) = &mut s.options.selectors {
                                kind.select(&mut p.draft, None, None)
                            }
                            s.detect_agent(cx);
                            cx.notify()
                        }),
                    ));
                }
            }
        }
        // Keep the result beside the controls even when configuration details
        // and long executable paths push the top of the panel out of view.
        panel
            .when_some(a.trial.as_ref(), |panel, trial| panel.child(trial.view(cx)))
            .child(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, PanelState, native};
    use std::fs;
    #[test]
    fn failed_cancelled_and_retried_trials_do_not_share_results() {
        let mut state = PanelState::default();
        state.confirm = true;
        let token = state.begin_action(false).unwrap();
        assert!(state.complete(&token, Err(anyhow::anyhow!(i18n::ui().agent_timeout))));
        let trial = state.trial.as_ref().unwrap();
        assert!(trial.retryable());
        assert!(
            matches!(&trial.result,Some((_,super::Outcome::Failed(f))) if f.reason==i18n::ui().agent_trial_timeout)
        );
        state.confirm = true;
        let retry = state.begin_action(false).unwrap();
        assert!(token.cancelled() && state.trial.as_ref().unwrap().result.is_none());
        state.stop();
        assert!(!state.complete(&retry, Ok("late".into())));
        assert!(matches!(
            &state.trial.as_ref().unwrap().result,
            Some((_, super::Outcome::Cancelled))
        ));
        state.scan();
        assert!(state.trial.is_none());
    }

    #[test]
    fn detection_trial_and_late_completion_are_independent_of_builtin_binding() -> anyhow::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.exe");
        let mut bytes = [0u8; 128];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60] = 64;
        bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        fs::write(&path, bytes)?;
        let mut ai = native::AiPreferences::default();
        let mut state = PanelState::default();
        let t = i18n::ui();
        for kind in [Kind::Codex, Kind::Dsh] {
            let scan = state.scan();
            assert!(state.running && state.status == t.agent_detecting);
            state.detected(&scan, Ok((None, true)), &ai);
            assert_eq!(state.status, t.agent_absent);
            for message in [
                t.agent_timeout,
                t.agent_trial_unknown,
                t.agent_account_models,
                t.agent_protocol,
                t.agent_home_blocked,
                t.agent_no_auth,
            ] {
                state.detected(&scan, Err(anyhow::anyhow!(message)), &ai);
                assert_eq!(state.status, message);
            }
            kind.select(&mut ai, Some(path.clone()), None);
            let program = kind.detect(&ai, None)?.unwrap();
            state.detected(&scan, Ok((Some(program.clone()), true)), &ai);
            assert_eq!(state.status, t.agent_untrusted);
            state.alternatives.push(program.clone());
            state.detected(&scan, Err(anyhow::anyhow!(t.agent_runtime_missing)), &ai);
            assert_eq!(state.status, t.agent_runtime_missing);
            state.alternatives.clear();
            state.detected(&scan, Err(anyhow::anyhow!(t.agent_runtime_missing)), &ai);
            assert_eq!(state.status, t.agent_runtime_missing);
            kind.select(
                &mut ai,
                Some(path.clone()),
                Some(program.fingerprint.clone()),
            );
            state.detected(&scan, Ok((Some(program.clone()), false)), &ai);
            assert_eq!(state.status, t.agent_native_required);
            state.detected(&scan, Ok((Some(program), true)), &ai);
            assert_eq!(state.status, t.agent_pending);
            assert!(state.begin_action(false).is_none());
            state.confirm = true;
            let old = state.begin_action(false).unwrap();
            assert!(state.begin_action(false).is_none());
            let next = state.scan();
            assert!(!state.complete(&old, Ok("late".into())));
            assert!(state.running && state.status == t.agent_detecting);
            state.detected(&next, Err(anyhow::anyhow!(t.agent_invalid)), &ai);
            assert_eq!(state.status, t.agent_invalid);
            assert!(state.program.is_none());
            assert!(!state.complete(&old, Ok("late".into())));
            let request = state.scan();
            state.detected(&request, Ok((kind.detect(&ai, None)?, true)), &ai);
            state.confirm = true;
            let trial = state.begin_action(false).unwrap();
            assert!(state.complete(&trial, Ok("demo-model".into())));
            assert!(state.should_recheck());
            assert!(
                matches!(state.trial.as_ref().unwrap().result.as_ref(),Some((_,super::Outcome::Passed(model))) if model=="demo-model")
            );
            let picker = state.picker_token();
            assert!(!trial.cancelled());
            let scan = state.scan();
            assert!(trial.cancelled() && picker.cancelled() && !state.should_recheck());
            bytes[68] = 0x4c;
            bytes[69] = 1;
            fs::write(&path, bytes)?;
            state.detected(&scan, kind.probe(&ai, None), &ai);
            assert_eq!(state.status, t.agent_incompatible);
            assert!(state.program.is_none());
            state.cancel.cancel();
            assert!(!state.picker_token().cancelled());
            bytes[68..70].copy_from_slice(b"\x64\x86");
            fs::write(&path, bytes)?;
        }
        Ok(())
    }
}

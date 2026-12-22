use super::*;
use conflict_agent::{Kind, Program};

#[derive(Default)]
pub(crate) struct PanelState {
    pub(crate) cancel: Cancel,
    program: Option<Program>,
    status: String,
    running: bool,
    details: bool,
    confirm: bool,
    trial: bool,
    login_code: Option<String>,
}
impl PanelState {
    pub(super) fn should_recheck(&self) -> bool {
        self.confirm || self.trial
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
        self.trial = false;
        self.running = true;
        self.program = None;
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
        self.trial = !login;
        self.running = true;
        self.status = if login {
            i18n::ui().agent_login_wait
        } else {
            i18n::ui().agent_testing
        }
        .into();
        Some(engine::next(&mut self.cancel))
    }
    fn complete(&mut self, token: &Cancel, status: String) -> bool {
        if token.cancelled() {
            return false;
        }
        self.status = status;
        self.running = false;
        self.login_code = None;
        true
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
        engine::worker(
            cx,
            move || kind.probe(&draft, repo.as_deref()),
            move |s, result, _| {
                if token.cancelled() {
                    return;
                }
                let Some(p) = s.options.selectors.as_mut().filter(|p| p.kind() == kind) else {
                    return;
                };
                p.agent.detected(&token, result, &p.draft);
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
    fn install_agent(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.options.selectors.as_mut() else {
            return;
        };
        if p.agent.running {
            return;
        }
        let token = engine::next(&mut p.agent.cancel);
        let c = token.clone();
        let kind = p.kind();
        p.agent.status = i18n::ui().agent_installing.into();
        p.agent.running = true;
        let root = self.repo.as_ref().map(|r| r.path().to_owned());
        engine::worker(
            cx,
            move || kind.install(root.as_deref(), &|| c.cancelled()),
            move |s, result, cx| {
                if token.cancelled() {
                    return;
                }
                if let Some(p) = s.options.selectors.as_mut().filter(|p| p.kind() == kind) {
                    p.agent.running = false;
                    match result {
                        Ok(program) => {
                            kind.select(
                                &mut p.draft,
                                Some(program.path),
                                Some(program.fingerprint),
                            );
                            s.detect_agent(cx)
                        }
                        Err(e) => p.agent.status = e.to_string(),
                    }
                }
            },
        );
        cx.notify()
    }
    fn agent_action(&mut self, login: bool, cx: &mut Context<Self>) {
        let Some(p) = self.options.selectors.as_mut() else {
            return;
        };
        let Some(program) = p.agent.program.clone().filter(|v| v.trusted(&p.draft)) else {
            return;
        };
        let Some(token) = p.agent.begin_action(login) else {
            return;
        };
        let c = token.clone();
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
                if login {
                    program.login(&|| c.cancelled(), |code| {
                        let _ = send.try_send(code);
                    })?;
                    Ok((i18n::ui().agent_login_done.to_string(), None))
                } else {
                    let model = program.trial(&|| c.cancelled())?;
                    let observed = program
                        .observed_files()
                        .ok_or_else(|| anyhow::anyhow!(i18n::ui().agent_stale))?;
                    Ok((
                        format!("{} · {model}", i18n::ui().agent_ok),
                        Some((program, observed)),
                    ))
                }
            },
            move |s, result, cx| {
                if token.cancelled() {
                    return;
                }
                if let Some(p) = s.options.selectors.as_mut() {
                    let (status, watch) = result.unwrap_or_else(|e| (e.to_string(), None));
                    if !p.agent.complete(&token, status) {
                        return;
                    }
                    let Some((program, observed)) = watch else {
                        p.agent.trial = false;
                        token.cancel();
                        return;
                    };
                    cx.spawn(async move |this, cx| {
                        let executor = cx.background_executor().clone();
                        let clock = executor.clone();
                        let stop = token.clone();
                        executor
                            .spawn(async move {
                                while !stop.cancelled()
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
                .child(
                    div()
                        .text_color(rgb(palette().muted))
                        .child(a.status.clone()),
                );
        if a.program.as_ref().is_some_and(Program::official) {
            panel = panel.child(div().text_color(rgb(palette().link)).child(format!(
                "{} · {}",
                kind.protocol(),
                kind.version()
            )));
        }
        if a.details || !trusted && a.program.is_some() {
            let path = a
                .program
                .as_ref()
                .map(|v| v.path.as_path())
                .or_else(|| kind.configured(&p.draft));
            panel = panel.child(div().text_color(rgb(palette().link)).child(kind.protocol()));
            if let Some(path) = path {
                panel = panel.child(
                    div()
                        .min_w_0()
                        .text_size(px(12.))
                        .child(path.display().to_string()),
                )
            }
            if let Some(v) = &a.program {
                panel = panel.child(
                    div()
                        .text_size(px(11.))
                        .child(format!("SHA-256 · {}", v.fingerprint)),
                );
            }
            if trusted {
                panel = panel.child(t.agent_trusted);
            }
            if !a.running && !a.confirm {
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
                        p.agent.cancel.cancel();
                        p.agent.login_code = None;
                        p.agent.running = false;
                        p.agent.trial = false;
                        p.agent.status = i18n::ui().stopped_waiting.into();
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
            if a.program.is_none() {
                actions = actions.child(
                    button(
                        "agent-download",
                        format!("{} {name} {}", t.agent_install, kind.version()),
                        true,
                    )
                    .on_click(cx.listener(|s, _, _, cx| s.install_agent(cx))),
                );
            } else if !trusted {
                actions = actions.child(button("agent-trust", t.agent_trust, true).on_click(
                    cx.listener(|s, _, _, cx| {
                        if let Some(p) = &mut s.options.selectors
                            && let Some(v) = p.agent.program.as_ref()
                        {
                            v.kind.select(
                                &mut p.draft,
                                Some(v.path.clone()),
                                Some(v.fingerprint.clone()),
                            );
                            s.detect_agent(cx);
                        }
                        cx.notify()
                    }),
                ));
            } else {
                actions = actions.child(button("agent-test", t.agent_try, true).on_click(
                    cx.listener(|s, _, _, cx| {
                        if let Some(p) = &mut s.options.selectors {
                            p.agent.confirm = true
                        }
                        cx.notify()
                    }),
                ));
                if kind == Kind::Codex {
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
        panel.child(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, PanelState, native};
    use std::fs;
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
            kind.select(&mut ai, Some(path.clone()), None);
            let program = kind.detect(&ai, None)?.unwrap();
            state.detected(&scan, Ok((Some(program.clone()), true)), &ai);
            assert_eq!(state.status, t.agent_untrusted);
            kind.select(
                &mut ai,
                Some(path.clone()),
                Some(program.fingerprint.clone()),
            );
            state.detected(&scan, Ok((Some(program.clone()), false)), &ai);
            assert_eq!(state.status, t.agent_needs_login);
            state.detected(&scan, Ok((Some(program), true)), &ai);
            assert_eq!(state.status, t.agent_pending);
            assert!(state.begin_action(false).is_none());
            state.confirm = true;
            let old = state.begin_action(false).unwrap();
            assert!(state.begin_action(false).is_none());
            let next = state.scan();
            assert!(!state.complete(&old, t.agent_ok.into()));
            assert!(state.running && state.status == t.agent_detecting);
            state.detected(&next, Err(anyhow::anyhow!(t.agent_invalid)), &ai);
            assert_eq!(state.status, t.agent_invalid);
            assert!(state.program.is_none());
            assert!(!state.complete(&old, t.agent_ok.into()));
            let request = state.scan();
            state.detected(&request, Ok((kind.detect(&ai, None)?, true)), &ai);
            state.confirm = true;
            let trial = state.begin_action(false).unwrap();
            assert!(state.complete(&trial, t.agent_ok.into()));
            assert!(state.should_recheck() && state.status == t.agent_ok);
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

//! GPUI binding only. Network, verification and unpacking run off the UI thread.
use super::*;
use anyhow::{Context as _, Result};
use update_core::Release;
use update_windows::{Instance, VERSION};
use updates::{Github, Progress};

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Current,
    Found(Release),
    Downloading(Arc<Progress>),
    Waiting(Release),
    Error(String),
}
#[derive(Default)]
pub(super) struct Updater {
    instance: Option<Instance>,
    state: Phase,
    dismissed: bool,
}
impl Updater {
    pub fn available(&self) -> bool {
        matches!(self.state, Phase::Found(_) | Phase::Waiting(_))
    }
    pub fn show_notice(&self) -> bool {
        !self.dismissed
            && matches!(
                self.state,
                Phase::Found(_) | Phase::Waiting(_) | Phase::Downloading(_) | Phase::Error(_)
            )
    }
    fn status(&self) -> String {
        match &self.state {
            Phase::Idle => i18n::ui().update_check_hint.into(),
            Phase::Checking => i18n::ui().checking_github_releases.into(),
            Phase::Current => i18n::ui().up_to_date.into(),
            Phase::Found(r) => i18n::fmt!(update_available_v, r.version),
            Phase::Downloading(p) if p.cancelled() => i18n::ui().canceling_download.into(),
            Phase::Downloading(p) if p.percent() == 100 => i18n::ui().verifying_update.into(),
            Phase::Downloading(p) => i18n::fmt!(downloading_update, p.percent()),
            Phase::Waiting(_) => i18n::ui().update_waiting.into(),
            Phase::Error(e) => e.clone(),
        }
    }
}
impl Desktop {
    pub(super) fn init_updates(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let instance = match update_windows::instance() {
            Ok(Some(i)) => i,
            Ok(None) => return,
            Err(e) => {
                self.fail(e);
                cx.quit();
                return;
            }
        };
        let Ok(drafts) = instance.install.load_drafts() else {
            self.fail(i18n::ui().draft_restore_failed);
            self.updater.instance = Some(instance);
            self.updater.state =
                Phase::Error(i18n::ui().cannot_read_saved_drafts_check_the_profile.into());
            return;
        };
        for (path, text) in drafts {
            let draft = new_draft(w, cx);
            draft.update(cx, |d, c| d.set_value(text, w, c));
            self.drafts.insert(path, draft);
        }
        self.updater.instance = Some(instance);
        let weak = cx.weak_entity();
        w.on_next_frame(move |_, app| {
            let _ = weak.update(app, |s, cx| {
                let install = &s.updater.instance.as_ref().unwrap().install;
                if install.ready().is_ok() {
                    if let Ok(path) = install.session() {
                        let _ = std::fs::remove_file(path);
                    }
                    #[cfg(windows)]
                    if std::env::var("GITFLUX_UPDATE_PROBE").as_deref() == Ok(VERSION) {
                        let layout = install.clone();
                        engine::worker(
                            cx,
                            move || update_windows::setup::ensure_cleanup_entry(&layout),
                            |s, result, _| {
                                if let Err(e) = result {
                                    s.fail(i18n::fmt!(uninstall_entry_failed, e))
                                }
                            },
                        );
                    }
                }
                if matches!(s.updater.state, Phase::Idle) {
                    s.check_updates(true, cx)
                }
            });
        });
    }
    fn check_updates(&mut self, auto: bool, cx: &mut Context<Self>) {
        if matches!(
            self.updater.state,
            Phase::Checking | Phase::Downloading(_) | Phase::Waiting(_)
        ) {
            return;
        }
        let i = self.updater.instance.as_ref().map(|i| i.install.clone());
        self.updater.state = Phase::Checking;
        cx.notify();
        engine::worker(
            cx,
            move || updates::check(&Github, i.as_ref(), VERSION),
            move |s, r, _| {
                s.updater.dismissed = false;
                s.updater.state = match r {
                    Ok(Some(r)) => Phase::Found(r),
                    Ok(None) => Phase::Current,
                    Err(e) => {
                        s.updater.dismissed = auto;
                        Phase::Error(e.to_string())
                    }
                };
            },
        )
    }
    pub(super) fn update_action(&mut self, cx: &mut Context<Self>) {
        match &self.updater.state {
            Phase::Downloading(p) => {
                p.cancel();
                cx.notify()
            }
            Phase::Waiting(_) => {
                self.updater.state = Phase::Idle;
                cx.notify()
            }
            Phase::Found(r) => {
                let Some(i) = self.updater.instance.as_ref() else {
                    self.updater.state = Phase::Error(i18n::ui().install_release_hint.into());
                    cx.notify();
                    return;
                };
                let install = i.install.clone();
                let progress = Arc::new(Progress::default());
                let release = r.clone();
                self.updater.state = Phase::Downloading(progress.clone());
                self.updater.dismissed = false;
                cx.notify();
                let selected = release.clone();
                engine::worker(
                    cx,
                    move || {
                        install.verify_current()?;
                        updates::download(&Github, &install, &release, &progress)
                    },
                    move |s, r, cx| {
                        if let Phase::Downloading(p) = &s.updater.state
                            && p.cancelled()
                        {
                            s.updater.state = Phase::Found(selected);
                            s.updater.dismissed = true;
                            return;
                        }
                        match r {
                            Ok(()) => {
                                s.updater.state = Phase::Waiting(selected);
                                s.try_restart(cx)
                            }
                            Err(e) => {
                                s.updater.state = Phase::Error(e.to_string());
                                s.updater.dismissed = false
                            }
                        }
                    },
                );
                cx.spawn(async move |this, cx| {
                    let mut last = None;
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(250))
                            .await;
                        if !this
                            .update(cx, |s, cx| match &s.updater.state {
                                Phase::Downloading(p) => {
                                    if last != Some(p.percent()) {
                                        last = Some(p.percent());
                                        cx.notify()
                                    }
                                    true
                                }
                                Phase::Waiting(_) => {
                                    s.try_restart(cx);
                                    true
                                }
                                _ => false,
                            })
                            .unwrap_or(false)
                        {
                            break;
                        }
                    }
                })
                .detach();
            }
            _ => self.check_updates(false, cx),
        }
    }
    fn try_restart(&mut self, cx: &mut Context<Self>) {
        if self.busy
            || self.ai.active()
            || self.sync.task.is_some()
            || self.organizer.is_some()
            || self.form.is_some() && !self.clean_settings(cx)
            || self.drafts.values().any(|d| d.read(cx).is_composing())
        {
            return;
        }
        let Phase::Waiting(release) = &self.updater.state else {
            return;
        };
        let Some(i) = self.updater.instance.as_ref() else {
            return;
        };
        if !i.alone() {
            return;
        }
        let mut save = || -> Result<()> {
            let drafts = self
                .drafts
                .iter()
                .filter_map(|(p, v)| {
                    let text = v.read(cx).value().to_string();
                    (!text.is_empty()).then(|| (p.clone(), text))
                })
                .collect();
            self.prefs
                .save_session()
                .context(i18n::ui().update_settings_failed)?;
            i.install
                .save_drafts(&drafts)
                .context(i18n::ui().update_draft_failed)?;
            i.install
                .handoff(release)
                .context(i18n::ui().cannot_launch_updater)?;
            Ok(())
        };
        if let Err(e) = save() {
            self.updater.state = Phase::Error(format!("{e:#}"));
            cx.notify();
            return;
        }
        self.busy = true;
        self.schedule = None;
        cx.quit();
    }
    pub(super) fn github_button(cx: &mut Context<Self>) -> impl IntoElement {
        button("github-repository", "GitHub", false)
            .on_click(cx.listener(|_, _, _, cx| cx.open_url(update_core::REPO)))
    }

    pub(super) fn updates_panel(&self, cx: &mut Context<Self>) -> Div {
        let mut panel = col()
            .gap(px(12.))
            .child(
                row()
                    .gap(px(9.))
                    .child(icon("download", 20., palette().link))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(16.))
                            .child(format!("GitFlux  v{VERSION}")),
                    )
                    .child(
                        div()
                            .text_color(rgb(palette().muted))
                            .child(i18n::ui().windows_x64_stable),
                    )
                    .child(flex())
                    .child(Self::github_button(cx)),
            )
            .child(divider())
            .child(
                div()
                    .text_color(rgb(if matches!(self.updater.state, Phase::Error(_)) {
                        palette().danger
                    } else {
                        palette().text
                    }))
                    .child(self.updater.status()),
            );
        let mut actions = row().gap(px(8.));
        if let Phase::Found(r) = &self.updater.state {
            panel = panel.child(r.notes.clone());
            actions = actions.child(
                button("install", i18n::ui().update_now, true)
                    .on_click(cx.listener(|s, _, _, cx| s.update_action(cx))),
            );
        }
        match &self.updater.state {
            Phase::Downloading(_) | Phase::Waiting(_) => {
                actions = actions.child(
                    button("stop-update", i18n::ui().cancel_update, false)
                        .on_click(cx.listener(|s, _, _, cx| s.update_action(cx))),
                );
            }
            Phase::Checking => {}
            _ => {
                actions = actions.child(
                    button(
                        "check-update",
                        i18n::ui().check_for_updates,
                        !self.updater.available(),
                    )
                    .on_click(cx.listener(|s, _, _, cx| s.check_updates(false, cx))),
                )
            }
        }
        panel.child(actions).child(
            div()
                .text_color(rgb(palette().muted))
                .child(i18n::ui().update_install_hint),
        )
    }
    pub(super) fn update_notice(&self, cx: &mut Context<Self>) -> Div {
        row()
            .absolute()
            .right(px(12.))
            .top(px(layout::HEADER + 10.))
            .occlude()
            .rounded(px(9.))
            .shadow_lg()
            .bg(rgb(palette().surface))
            .border_1()
            .border_color(rgb(palette().border))
            .p(px(10.))
            .gap(px(8.))
            .child(icon("download", 16., palette().link))
            .child(ellipsis(self.updater.status()).max_w(px(320.)))
            .child(
                button("view-update", i18n::ui().view, true).on_click(cx.listener(
                    |s, _, w, cx| {
                        s.open_options(w, cx);
                        s.options.tab = ::settings::Page::Updates;
                        cx.notify()
                    },
                )),
            )
            .child(
                button("dismiss-update", i18n::ui().close, false).on_click(cx.listener(
                    |s, _, _, cx| {
                        s.updater.dismissed = true;
                        cx.notify()
                    },
                )),
            )
    }
}

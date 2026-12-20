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
            Phase::Idle => "启动后自动检查稳定版，也可在此手动检查。".into(),
            Phase::Checking => "正在检查 GitHub Releases…".into(),
            Phase::Current => "已是最新稳定版".into(),
            Phase::Found(r) => format!("有新版本  v{}", r.version),
            Phase::Downloading(p) if p.cancelled() => "正在取消下载…".into(),
            Phase::Downloading(p) if p.percent() == 100 => "正在验证更新包…".into(),
            Phase::Downloading(p) => format!("正在下载更新  {}%", p.percent()),
            Phase::Waiting(_) => "下载完成。等待其他实例退出、任务结束或未保存的编辑完成…".into(),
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
            self.fail("恢复更新草稿失败，已保留原文件");
            self.updater.instance = Some(instance);
            self.updater.state =
                Phase::Error("无法读取更新草稿，请检查个人配置目录并重新启动。".into());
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
                                    s.fail(format!("更新卸载入口失败，请使用新版安装程序修复。{e}"))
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
                    self.updater.state =
                        Phase::Error("请先从 GitHub Releases 安装正式版或完整解压便携包。".into());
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
        let save = || -> Result<()> {
            let drafts = self
                .drafts
                .iter()
                .filter_map(|(p, v)| {
                    let text = v.read(cx).value().to_string();
                    (!text.is_empty()).then(|| (p.clone(), text))
                })
                .collect();
            self.prefs.save().context("设置保存失败，已取消安装")?;
            i.install
                .save_drafts(&drafts)
                .context("草稿保存失败，已取消安装")?;
            i.install.handoff(release).context("无法启动更新器")?;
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
                            .child("Windows x64  ·  稳定版"),
                    ),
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
                button("install", "立即更新", true)
                    .on_click(cx.listener(|s, _, _, cx| s.update_action(cx))),
            );
        }
        match &self.updater.state {
            Phase::Downloading(_) | Phase::Waiting(_) => {
                actions = actions.child(
                    button("stop-update", "取消更新", false)
                        .on_click(cx.listener(|s, _, _, cx| s.update_action(cx))),
                );
            }
            Phase::Checking => {}
            _ => {
                actions = actions.child(
                    button("check-update", "检查更新", !self.updater.available())
                        .on_click(cx.listener(|s, _, _, cx| s.check_updates(false, cx))),
                )
            }
        }
        panel
            .child(actions)
            .child(div().text_color(rgb(palette().muted)).child(
                "启动后检查一次。点击「立即更新」后下载，校验通过且 Git 任务结束后自动安装并重启。",
            ))
    }
    pub(super) fn update_notice(&self, cx: &mut Context<Self>) -> Div {
        row()
            .absolute()
            .right(px(12.))
            .top(px(self.header_height() + 10.))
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
                button("view-update", "查看", true).on_click(cx.listener(|s, _, w, cx| {
                    s.open_options(w, cx);
                    s.options.tab = ::settings::Page::Updates;
                    cx.notify()
                })),
            )
            .child(
                button("dismiss-update", "关闭", false).on_click(cx.listener(|s, _, _, cx| {
                    s.updater.dismissed = true;
                    cx.notify()
                })),
            )
    }
}

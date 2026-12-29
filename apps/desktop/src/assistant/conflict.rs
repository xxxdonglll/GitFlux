//! A task owns its event stream and preview. Closing it never invokes Git.
use super::*;
use ai::FileProgress;
use conflict_agent::{Agent, Answer, Interaction, Kind, Notice, Program, Question};
use repo_session::{CommitPolicy, ConflictActivity, ConflictPreview, PreviewOptions};
use std::{collections::HashSet, sync::Mutex, time::Instant};

mod checkpoint;
use checkpoint::Checkpoint;

fn concise_feedback(message: &str) -> Option<String> {
    let line = message.trim().lines().next()?.trim();
    if line.contains("GITFLUX_REPORT")
        || line.contains(['{', '}', '`'])
        || [
            "git ",
            "PS ",
            "$ ",
            ">",
            "[",
            "▶",
            "diff ",
            "powershell ",
            "cmd ",
        ]
        .iter()
        .any(|s| line.starts_with(s))
    {
        return None;
    }
    let mut text = line.chars().take(120).collect::<String>();
    if text.len() < line.len() {
        text.push('…');
    }
    Some(text)
}

struct Activity {
    model: Option<String>,
    started: Instant,
    elapsed: Option<Duration>,
    round: usize,
    files: usize,
    resolved: HashSet<String>,
    skipped: HashSet<String>,
    file: String,
    status: String,
    feedback: String,
    log: Vec<(u64, String)>,
}
impl Activity {
    fn new() -> Self {
        Self {
            model: None,
            started: Instant::now(),
            elapsed: None,
            round: 0,
            files: 0,
            resolved: HashSet::new(),
            skipped: HashSet::new(),
            file: String::new(),
            status: i18n::ui().checking_conflicts.into(),
            feedback: String::new(),
            log: vec![],
        }
    }
    fn record(&mut self, event: ConflictActivity) {
        use ConflictActivity::*;
        let msg = match event {
            Round(n, count, phase) => {
                self.round = n;
                self.files = count;
                self.resolved.clear();
                self.skipped.clear();
                self.feedback.clear();
                self.file.clear();
                i18n::fmt!(ai_round_type, n, phase)
            }
            File(FileProgress::Reading(path)) => {
                self.file = path.clone();
                i18n::fmt!(ai_read_file, path)
            }
            File(FileProgress::Solved(path, note)) => {
                self.file = path.clone();
                self.skipped.remove(&path);
                self.resolved.insert(path.clone());
                self.feedback = concise_feedback(&note)
                    .filter(|s| !s.starts_with('#'))
                    .unwrap_or_default();
                i18n::fmt!(ai_solved_file, path)
            }
            File(FileProgress::Feedback(note)) => {
                let Some(text) = concise_feedback(&note) else {
                    return;
                };
                if text == i18n::ui().ai_tool_exec || text == i18n::ui().ai_tool_edit {
                    text
                } else {
                    self.feedback = text.clone();
                    text
                }
            }
            Skipped(path, why) => {
                self.resolved.remove(&path);
                self.skipped.insert(path.clone());
                self.file = path.clone();
                self.feedback = why.clone();
                i18n::fmt!(ai_skip_file, path, why)
            }
            Related(path) => i18n::fmt!(related_fix, path),
            Lookup(path) => i18n::fmt!(ai_read_file, path),
            Status(msg) => msg,
        };
        if self.log.last().is_none_or(|(_, prev)| prev != &msg) {
            if self.log.len() >= 1000 {
                self.log.drain(..100);
            }
            self.log
                .push((self.started.elapsed().as_secs(), msg.clone()));
        }
        self.status = if msg == self.feedback {
            i18n::ui().agent_processing.to_owned()
        } else {
            msg
        };
    }
}

pub(super) struct Live {
    activity: Arc<Mutex<Activity>>,
    expanded: bool,
    details: bool,
    technical: Option<usize>,
    automatic: bool,
    review_notice: bool,
    preview: Option<ConflictPreview>,
    failure: Option<String>,
    applying: bool,
    checkpoint: Checkpoint,
    stopping: bool,
    selected: Option<(usize, usize, String)>,
    recovery: conflict_agent::Recovery,
    service: AiService,
    builtin: bool,
    confirm_fallback: bool,
    permission: Pending,
    reply: Option<(usize, Entity<InputState>)>,
}
#[derive(Clone, Copy)]
enum Restart {
    Retry,
    SwitchToBuiltin,
}
impl Restart {
    fn route(self, current_builtin: bool, bound: bool, confirmed: bool) -> Option<bool> {
        match self {
            Self::Retry => Some(current_builtin),
            Self::SwitchToBuiltin if !current_builtin && bound && confirmed => Some(true),
            Self::SwitchToBuiltin => None,
        }
    }
}
struct Permission {
    id: usize,
    request: Question,
    answer: std::sync::mpsc::Sender<Answer>,
}
type Pending = Arc<Mutex<Option<Permission>>>;
fn respond(slot: &Pending, id: usize, answer: Answer) {
    let mut guard = slot.lock().unwrap();
    if guard.as_ref().is_some_and(|req| req.id == id)
        && let Some(req) = guard.take()
    {
        let _ = req.answer.send(answer);
    }
}
fn interaction(slot: Pending, activity: Arc<Mutex<Activity>>, token: Cancel) -> Interaction {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    Arc::new(move |notice| {
        let t = i18n::ui();
        anyhow::ensure!(!token.cancelled(), t.ai_task_stopped);
        let request = match notice {
            Notice::Activity(msg) => {
                let msg = if ai::sensitive(&msg) {
                    t.agent_private_feedback.to_owned()
                } else {
                    msg
                };
                activity
                    .lock()
                    .unwrap()
                    .record(ConflictActivity::File(FileProgress::Feedback(msg)));
                return Ok(Answer::Ack);
            }
            Notice::Ask(question) => question,
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        *slot.lock().unwrap() = Some(Permission {
            id,
            request,
            answer: tx,
        });
        loop {
            if token.cancelled() {
                slot.lock().unwrap().take();
                anyhow::bail!(t.ai_task_stopped)
            }
            match rx.recv_timeout(Duration::from_millis(80)) {
                Ok(answer) => return Ok(answer),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => anyhow::bail!(t.ai_task_stopped),
            }
        }
    })
}
fn clock(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}
impl Desktop {
    pub(super) fn start_conflict(&mut self, repo: Repository, cx: &mut Context<Self>) {
        self.start_conflict_mode(repo, false, cx)
    }
    fn restart_conflict(&mut self, action: Restart, cx: &mut Context<Self>) {
        let Some(live) = self.ai.conflict.as_ref() else {
            return;
        };
        if live.applying
            || self.ai.job.is_some()
            || live.failure.is_none()
            || self.ai_service(Purpose::Conflict) != Some(live.service)
        {
            return;
        }
        if let Some(builtin) = action.route(
            live.builtin,
            self.bound(live.service),
            live.confirm_fallback,
        ) && let Some(repo) = self.repo.clone()
        {
            self.start_conflict_mode(repo, builtin, cx)
        }
    }
    fn start_conflict_mode(&mut self, repo: Repository, builtin: bool, cx: &mut Context<Self>) {
        let Some(service) = self.ai_service(Purpose::Conflict) else {
            return self.fail(i18n::ui().configure_ai_first);
        };
        let resume = self
            .ai
            .conflict
            .as_ref()
            .is_some_and(|live| !builtin && !live.builtin && live.failure.is_some());
        // Retain the previous lease while switching routes. The worker must
        // finish discarding the failed preview before contacting the backup.
        let recovery = if resume || builtin {
            self.ai.conflict.as_ref().unwrap().recovery.clone()
        } else {
            conflict_agent::Recovery::default()
        };
        let id = self.ai.pull.clone();
        let target = self.status.clone();
        let epoch = self.epoch.repo;
        let access = self.prefs.ai_access;
        let selection = self.prefs.ai.clone();
        let automatic = !resume && self.prefs.conflict_authorized(repo.path());
        let auto_apply = automatic && matches!(target.operation.as_deref(), None | Some("merge"));
        let language = self.prefs.ai_language;
        let mut checks = self
            .prefs
            .projects
            .get(repo.path())
            .filter(|p| p.trusted)
            .map(|p| repo_session::Verification {
                isolated: !builtin,
                checker: (!p.ai_check.as_os_str().is_empty()).then(|| p.ai_check.clone()),
                unity: (!p.unity_merge.as_os_str().is_empty()).then(|| p.unity_merge.clone()),
            })
            .unwrap_or_default();
        self.cancel_ai();
        let token = Cancel::default();
        self.ai.job = Some(token.clone());
        self.ai.solving = true;
        self.busy = true;
        let activity = Arc::new(Mutex::new(Activity::new()));
        let permission = Arc::new(Mutex::new(None));
        self.ai.conflict = Some(Live {
            recovery: recovery.clone(),
            reply: None,
            permission: permission.clone(),
            service,
            builtin,
            confirm_fallback: false,
            activity: activity.clone(),
            expanded: false,
            details: false,
            technical: None,
            automatic: auto_apply,
            review_notice: false,
            preview: None,
            failure: None,
            applying: false,
            checkpoint: Checkpoint::default(),
            stopping: false,
            selected: None,
        });
        self.form = Some(Form {
            id: "ai-conflict",
            title: i18n::ui().resolve_with_ai.into(),
            fields: vec![],
            action: None,
            prompt: String::new(),
        });
        let watch = token.clone();
        cx.spawn(async move |this, cx| {
            while !watch.cancelled() {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    watch.cancel();
                    break;
                }
            }
        })
        .detach();
        let c = token.clone();
        let abandoned = recovery.clone();
        let owner = activity.clone();
        engine::worker(
            cx,
            move || {
                i18n::with_output(language, || {
                    let observer = |event| {
                        if !c.cancelled()
                            && let Ok(mut a) = activity.lock()
                        {
                            a.record(event)
                        }
                    };
                    if builtin {
                        recovery.clear()?;
                        anyhow::ensure!(!c.cancelled(), i18n::ui().ai_task_stopped);
                        let fallback = provider(service, &selection, &c)?;
                        return repo.preview_conflicts_with_policy(
                            &target,
                            id.as_deref(),
                            PreviewOptions {
                                access,
                                checks: &checks,
                                model: fallback.as_ref(),
                                cancel: &c,
                                observer: &observer,
                            },
                            CommitPolicy::ManualMerge,
                        );
                    }
                    let program =
                        Program::verified(Kind::from(service), &selection, Some(repo.path()))?;
                    let t = i18n::ui();
                    observer(ConflictActivity::Status(format!(
                        "{} · {}",
                        t.agent_source,
                        program.login_label()
                    )));
                    let stamp = repo.native_stamp(access, &c)?;
                    let scope = format!(
                        "native-v1/{access:?}/{language:?}/{:?}/{:?}/{}",
                        checks.checker,
                        checks.unity,
                        program.path.display()
                    );
                    recovery.open(repo.path(), &program, &scope, &stamp, resume, &|| {
                        c.cancelled()
                    })?;
                    let ui = interaction(permission, activity.clone(), c.clone());
                    let (workspace, restoring) = recovery.workspace()?;
                    if !automatic {
                        let mut detail = format!(
                            "{}\n\n{} · {}\n{} · {}",
                            t.agent_risk,
                            t.agent_exec_path,
                            program.executable().display(),
                            t.agent_source,
                            program.login_label()
                        );
                        if let Some(entry) = program.cli_entry() {
                            detail.push_str(&format!(
                                "\n{} · {}",
                                t.agent_cli_path,
                                entry.display()
                            ));
                        }
                        anyhow::ensure!(
                            ui(Notice::Ask(Question {
                                title: t.agent_ask_launch.into(),
                                detail,
                                technical: false,
                                purpose: None,
                                choices: vec![t.agent_launch.into(), t.cancel.into()],
                                secret: false,
                                text: false
                            }))? == Answer::Choice(0),
                            t.ai_task_stopped
                        );
                        if let Some(path) = &checks.checker
                            && ui(Notice::Ask(Question {
                                title: t.agent_check.into(),
                                technical: false,
                                purpose: None,
                                detail: format!("{}\n{}", t.agent_check_note, path.display()),
                                choices: vec![t.agent_check.into(), t.agent_reject.into()],
                                secret: false,
                                text: false,
                            }))? != Answer::Choice(0)
                        {
                            checks.checker = None;
                            observer(ConflictActivity::Status(t.agent_check_declined.into()));
                        }
                    }
                    let source = repo.clone();
                    let token = c.clone();
                    let log = activity.clone();
                    let agent = Agent::new(
                        program,
                        recovery,
                        move || stamp.verify(&source.native_stamp(access, &token)?),
                        move |msg| {
                            if let Ok(mut a) = log.lock() {
                                let status = match msg {
                                    conflict_agent::Event::Model(m) => {
                                        a.model = Some(m);
                                        i18n::ui().agent_processing.to_owned()
                                    }
                                    conflict_agent::Event::Status(s) => s.to_owned(),
                                };
                                a.record(ConflictActivity::Status(status))
                            }
                        },
                    );
                    repo.preview_native_with_policy(
                        &target,
                        id.as_deref(),
                        repo_session::NativePreviewOptions {
                            workspace: &workspace,
                            access,
                            cancel: &c,
                            observer: &observer,
                            checks: &checks,
                            resume: restoring,
                        },
                        CommitPolicy::ManualMerge,
                        |dir| agent.solve_with_authorization(dir, ui, automatic, &|| c.cancelled()),
                    )
                })
            },
            move |s, result, cx| {
                if token.cancelled() || s.epoch.repo != epoch {
                    drop(result);
                    if s.epoch.repo == epoch
                        && s.ai.conflict.as_ref().is_some_and(|live| {
                            live.stopping && Arc::ptr_eq(&live.activity, &owner)
                        })
                    {
                        s.ai.job = None;
                        s.ai.conflict = None;
                        s.ai.solving = false;
                        s.busy = false;
                        s.form = None;
                        s.keys_state.confirm = false;
                        s.info(i18n::ui().agent_discarded);
                        s.refresh(true, cx);
                        cx.notify();
                    }
                    s.clean_preview(abandoned, false, cx);
                    return;
                }
                let Some(live) = s.ai.conflict.as_mut() else {
                    return;
                };
                if !Arc::ptr_eq(&live.activity, &owner) || live.stopping {
                    return;
                }
                token.cancel();
                s.ai.job = None;
                if let Ok(mut a) = live.activity.lock() {
                    a.elapsed = Some(a.started.elapsed())
                }
                match result {
                    Ok(plan) => {
                        // A single edge on completion owns the automatic attempt.
                        // Rendering, settings changes and backup failures never retry it.
                        let attempt = live.automatic && plan.can_auto_apply();
                        live.automatic = false;
                        live.preview = Some(plan);
                        if attempt {
                            if s.repo
                                .as_ref()
                                .is_some_and(|r| s.prefs.conflict_authorized(r.path()))
                            {
                                s.approve_conflict(false, cx);
                            } else {
                                live.review_notice = true;
                            }
                        }
                    }
                    Err(e) => {
                        live.failure = Some(format!("{e:#}"));
                        s.refresh_bindings(cx)
                    }
                }
            },
        );
        cx.notify();
    }
    pub(crate) fn close_conflict(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(live) = &mut self.ai.conflict else {
            return false;
        };
        if live.applying || live.stopping {
            return true;
        }
        if live.checkpoint.edit.take().is_some() {
            cx.notify();
            return true;
        }
        let native = !live.builtin;
        if native && let Some(job) = self.ai.job.as_ref() {
            live.stopping = true;
            job.cancel();
            self.focus.focus(w, cx);
            cx.notify();
            return true;
        }
        if let Some(job) = self.ai.job.take() {
            // The worker will release the sandbox before clearing its journal.
            job.cancel()
        } else {
            let recovery = live.recovery.clone();
            self.clean_preview(recovery, false, cx);
        }
        self.ai.conflict = None;
        self.ai.solving = false;
        self.busy = false;
        self.form = None;
        self.keys_state.confirm = false;
        self.focus.focus(w, cx);
        self.info(if native {
            i18n::ui().agent_discarded
        } else {
            i18n::ui().ai_cancelled_preview
        });
        self.refresh(true, cx);
        cx.notify();
        true
    }
    pub(crate) fn clean_preview(
        &mut self,
        records: conflict_agent::Recovery,
        retry: bool,
        cx: &mut Context<Self>,
    ) {
        let worker = records.clone();
        let epoch = self.epoch.repo;
        engine::worker(
            cx,
            move || worker.clear(),
            move |s, result, _| {
                if s.epoch.repo != epoch {
                    return;
                }
                match result {
                    Err(error) if s.form.is_none() => {
                        s.cleanup_prompt(records, format!("{error:#}"))
                    }
                    Err(error) => s.fail(format!("{}\n{error:#}", i18n::ui().agent_cleanup_failed)),
                    Ok(()) if retry => s.info(i18n::ui().agent_cleanup_done),
                    Ok(()) => {}
                }
            },
        )
    }
    fn cleanup_prompt(&mut self, records: conflict_agent::Recovery, prompt: String) {
        self.keys_state.confirm = false;
        self.form = Some(Form {
            id: "confirm",
            title: i18n::ui().agent_cleanup_retry.into(),
            prompt: format!("{}\n{prompt}", i18n::ui().agent_cleanup_failed),
            fields: vec![],
            action: Some(FormAction::CleanupPreview(records)),
        });
    }
    fn approve_conflict(&mut self, explicit_skip: bool, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let Some(live) = self.ai.conflict.as_mut() else {
            return;
        };
        let Some(plan) = &live.preview else { return };
        if !plan.can_apply() || live.applying || live.stopping || live.checkpoint.edit.is_some() {
            return;
        }
        let enabled = if plan.uses_recovery_setting() {
            let Some(value) = live
                .checkpoint
                .confirm(native::Preferences::saved_ai_recovery(), explicit_skip)
            else {
                cx.notify();
                return;
            };
            value
        } else {
            false
        };
        live.checkpoint.saving = plan.needs_recovery(enabled);
        let (started, writing) = async_channel::bounded(1);
        if live.checkpoint.saving {
            cx.spawn(async move |this, cx| {
                if writing.recv().await.is_ok() {
                    let _ = this.update(cx, |s, cx| {
                        if let Some(live) = &mut s.ai.conflict {
                            live.checkpoint.saving = false;
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
        let preview = live.preview.take().unwrap();
        let recovery = live.recovery.clone();
        live.applying = true;
        let original_draft = self.draft.read(cx).value().to_string();
        let language = self.prefs.ai_language;
        let epoch = self.epoch.repo;
        engine::worker(
            cx,
            move || {
                Ok(i18n::with_output(language, || {
                    let report = repo.apply_conflict_preview_with_recovery(
                        preview,
                        &original_draft,
                        enabled,
                        |round, complete| {
                            if round == 1 && !complete {
                                let _ = started.try_send(());
                            }
                            recovery.applying(round, complete)
                        },
                    );
                    let cleanup = if report.result.is_ok() {
                        recovery.clear().err().map(|error| (recovery, error))
                    } else {
                        None
                    };
                    (report, cleanup)
                }))
            },
            move |s, mut out, cx| {
                if s.epoch.repo != epoch {
                    return;
                }
                if let Ok((report, _)) = &mut out
                    && let Some(preview) = report.retry_preview.take()
                    && let Err(error) = &report.result
                    && let Some(live) = &mut s.ai.conflict
                {
                    live.applying = false;
                    live.preview = Some(*preview);
                    live.checkpoint.failed(error);
                    return;
                }
                let mut cleanup = None;
                let result = out.and_then(|(report, pending)| {
                    cleanup = pending;
                    s.ai.draft_language = language;
                    s.ai.draft_notes.extend(report.draft);
                    report.result
                });
                s.finish_resolution(result, true, cx);
                if let Some((records, error)) = cleanup {
                    let done = s.form.take().map(|f| f.prompt).unwrap_or_default();
                    s.cleanup_prompt(
                        records,
                        format!("{done}\n{}\n{error:#}", i18n::ui().agent_cleanup),
                    );
                }
            },
        );
        cx.notify();
    }

    pub(crate) fn conflict_modal(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(live) = self.ai.conflict.as_mut() else {
            return div();
        };
        let p = palette();
        let t = i18n::ui();
        let prompt = live
            .permission
            .lock()
            .unwrap()
            .as_ref()
            .filter(|_| !live.stopping)
            .map(|p| (p.id, p.request.clone()));
        if let Some((id, q)) = prompt.as_ref()
            && q.text
        {
            if live.reply.as_ref().is_none_or(|(key, _)| key != id) {
                live.reply = Some((
                    *id,
                    cx.new(|cx| {
                        InputState::new(w, cx)
                            .masked(q.secret)
                            .placeholder(t.agent_write)
                    }),
                ));
            }
        } else {
            live.reply = None;
        }
        let live = self.ai.conflict.as_ref().unwrap();
        let activity = live.activity.lock().unwrap_or_else(|e| e.into_inner());
        let a = &*activity;
        let elapsed = clock(a.elapsed.unwrap_or_else(|| a.started.elapsed()).as_secs());
        let review = live
            .preview
            .as_ref()
            .is_some_and(ConflictPreview::can_apply);
        let partial = live
            .preview
            .as_ref()
            .is_some_and(|p| !p.skipped().is_empty());
        let stage = if live.checkpoint.saving {
            t.ai_recovery_saving
        } else {
            t.ai_applying
        };
        let heading = if live.stopping {
            t.agent_stopping
        } else if live.applying {
            stage
        } else if prompt.is_some() {
            t.agent_wait
        } else if partial && !review {
            t.ai_manual_remaining
        } else if review {
            t.ai_wait_confirm
        } else if live.failure.is_some() {
            t.ai_blocked
        } else {
            &a.status
        };
        let header = row()
            .gap(px(10.))
            .flex_shrink_0()
            .child(icon("sparkles", 18., p.link))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(16.))
                    .child(t.resolve_with_ai),
            )
            .child(
                ellipsis(
                    self.repo
                        .as_ref()
                        .and_then(|r| r.path().file_name())
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                )
                .text_color(rgb(p.muted))
                .flex_1(),
            )
            .when(!live.applying && !live.stopping, |r| {
                r.child(
                    row()
                        .id("close-conflict")
                        .size(px(28.))
                        .justify_center()
                        .cursor_pointer()
                        .rounded(px(6.))
                        .hover(|d| d.bg(rgb(p.hover)))
                        .child(icon("x", 17., p.muted))
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.close_conflict(w, cx);
                        })),
                )
            });
        let mut body = col().gap(px(10.)).flex_shrink_0().child(
            row()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if live.failure.is_some() {
                            p.warning
                        } else {
                            p.text
                        }))
                        .child(heading.to_owned()),
                )
                .child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(i18n::fmt!(ai_clock, elapsed)),
                ),
        );
        let name = if live.builtin {
            format!("{} · {}", t.agent_built_in, live.service.label())
        } else {
            Kind::from(live.service).protocol().to_owned()
        };
        let mut tool = row()
            .gap(px(6.))
            .text_size(px(12.))
            .text_color(rgb(p.link))
            .child(name);
        if let Some(model) = &a.model {
            tool = tool.child(ellipsis(model.clone()).flex_1())
        } else {
            tool = tool.child(flex());
        }
        if let Some((sec, _)) = a.log.last() {
            tool = tool.child(i18n::fmt!(agent_last, clock(*sec)));
        }
        body = body.child(tool);
        if let Some((id, request)) = prompt {
            let mut buttons = col().gap(px(6.));
            for (index, label) in request.choices.into_iter().enumerate() {
                buttons = buttons.child(
                    div()
                        .id(("agent-choice", index))
                        .w_full()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(p.hover)))
                        .child(label)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(live) = s.ai.conflict.as_ref() {
                                respond(&live.permission, id, Answer::Choice(index))
                            }
                            cx.notify();
                        })),
                );
            }
            body = body.child(div().text_color(rgb(p.warning)).child(request.title));
            if let Some(reason) = request.purpose.as_deref()
                && !ai::sensitive(reason)
                && let Some(short) = concise_feedback(reason)
            {
                body = body.child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(format!("{} · {short}", t.ai_feedback)),
                );
            }
            let show = live.technical == Some(id);
            if request.technical {
                body = body.child(
                    row().child(
                        button(
                            "permission-details",
                            if show {
                                t.ai_detail_close
                            } else {
                                t.ai_detail_open
                            },
                            false,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(live) = &mut s.ai.conflict {
                                live.technical = (!show).then_some(id);
                            }
                            cx.notify();
                        })),
                    ),
                );
            }
            if show || !request.technical {
                body = body.child(div().min_w_0().text_size(px(13.)).child(request.detail));
            }
            body = body.child(buttons);
            if request.text
                && let Some((_, input)) = live.reply.as_ref()
            {
                body =
                    body.child(
                        row()
                            .gap(px(8.))
                            .child(flex().child(Input::new(input)))
                            .child(button("agent-answer", t.agent_send, true).on_click(
                                cx.listener(move |s, _, _, cx| {
                                    if let Some(live) = s.ai.conflict.as_ref()
                                        && let Some((current, input)) = &live.reply
                                        && *current == id
                                    {
                                        let text = input.read(cx).value().to_string();
                                        if !text.trim().is_empty() {
                                            respond(&live.permission, id, Answer::Text(text))
                                        }
                                    }
                                    cx.notify()
                                }),
                            )),
                    );
            }
        }
        if let Some(plan) = &live.preview {
            if live.review_notice {
                body = body.child(div().text_color(rgb(p.warning)).child(t.ai_auto_review));
            }
            if plan.is_rebase() && review {
                body = body.child(div().text_color(rgb(p.link)).child(t.ai_rebase_note));
            }
            body = body.child(self.checkpoint_controls(
                &live.checkpoint,
                plan.uses_recovery_setting(),
                cx,
            ));
            if let Some(n) = plan.completed_prefix() {
                body = body.child(div().text_color(rgb(p.warning)).child(i18n::fmt!(
                    agent_prefix,
                    n,
                    n + 1
                )));
            }
            body = body.child(self.conflict_files(plan, live, cx));
        } else if !live.applying {
            if a.files > 0 && (live.builtin || !a.resolved.is_empty() || !a.skipped.is_empty()) {
                body = body
                    .child(
                        div()
                            .h(px(5.))
                            .w_full()
                            .rounded(px(3.))
                            .bg(rgb(p.border))
                            .child(
                                div().h_full().rounded(px(3.)).bg(rgb(p.link)).w(relative(
                                    ((a.resolved.len() + a.skipped.len()) as f32 / a.files as f32)
                                        .min(1.0),
                                )),
                            ),
                    )
                    .child(
                        row()
                            .gap(px(10.))
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(if !a.skipped.is_empty() {
                                i18n::fmt!(ai_partial_count, a.resolved.len(), a.skipped.len())
                            } else {
                                i18n::fmt!(ai_round_files, a.round, a.resolved.len(), a.files)
                            })
                            .child(ellipsis(a.file.clone()).flex_1()),
                    );
            }
            if let Some(err) = &live.failure {
                body = body.child(
                    div()
                        .rounded(px(6.))
                        .bg(rgb(p.warning_bg))
                        .p(px(12.))
                        .child(err.clone()),
                );
                let builtin = live.builtin;
                let mut actions = row()
                    .gap(px(6.))
                    .flex_wrap()
                    .child(
                        button(
                            "agent-retry",
                            if err == t.agent_unfinished || err == t.agent_interrupted {
                                t.agent_resume
                            } else {
                                t.agent_retry
                            },
                            false,
                        )
                        .on_click(
                            cx.listener(move |s, _, _, cx| s.restart_conflict(Restart::Retry, cx)),
                        ),
                    )
                    .child(
                        button("agent-settings", t.agent_open_settings, false).on_click(
                            cx.listener(|s, _, w, cx| {
                                if s.close_conflict(w, cx) {
                                    s.open_options(w, cx);
                                    s.options.tab = ::settings::Page::Ai;
                                    s.enter_ai_panel(w, cx);
                                }
                            }),
                        ),
                    );
                if !builtin && self.bound(live.service) {
                    if live.confirm_fallback {
                        body = body.child(
                            div()
                                .text_color(rgb(p.warning))
                                .child(t.agent_fallback_warning),
                        );
                        actions = actions.child(
                            button("agent-confirm-fallback", t.agent_fallback_confirm, true)
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.restart_conflict(Restart::SwitchToBuiltin, cx)
                                })),
                        );
                    } else {
                        actions = actions.child(
                            button("agent-fallback", t.agent_fallback, false).on_click(
                                cx.listener(|s, _, _, cx| {
                                    if let Some(live) = &mut s.ai.conflict {
                                        live.confirm_fallback = true;
                                    }
                                    cx.notify()
                                }),
                            ),
                        );
                    }
                }
                body = body.child(actions);
            } else if !a.feedback.is_empty() {
                body = body.child(
                    col()
                        .gap(px(4.))
                        .rounded(px(6.))
                        .bg(rgb(p.tint))
                        .p(px(12.))
                        .child(div().text_color(rgb(p.link)).child(t.ai_feedback))
                        .child(a.feedback.clone()),
                );
            }
        }
        if !live.applying && !a.log.is_empty() {
            body = body.child(
                row().child(t.ai_events).child(flex()).child(
                    button(
                        "ai-log",
                        if live.expanded {
                            t.ai_detail_close.to_string()
                        } else {
                            i18n::fmt!(ai_show_all, a.log.len())
                        },
                        false,
                    )
                    .h(px(25.))
                    .text_color(rgb(p.link))
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(v) = &mut s.ai.conflict {
                            v.expanded = !v.expanded
                        }
                        cx.notify();
                    })),
                ),
            );
            for (sec, msg) in a
                .log
                .iter()
                .rev()
                .take(if live.expanded { a.log.len() } else { 0 })
            {
                body = body.child(
                    row()
                        .gap(px(10.))
                        .items_start()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.muted))
                                .child(clock(*sec)),
                        )
                        .child(div().flex_1().min_w_0().child(msg.clone())),
                );
            }
        }
        let editing = live.checkpoint.edit.is_some();
        let explicit_skip = live.checkpoint.warn;
        let footer = row()
            .gap(px(9.))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(if live.applying {
                        stage
                    } else if live.automatic && live.failure.is_none() {
                        t.ai_auto_running
                    } else if !live.builtin {
                        t.agent_copy_status
                    } else {
                        t.ai_isolated
                    }),
            )
            .when(!editing && !live.applying && !live.stopping, |r| {
                r.child(
                    button(
                        "ai-drop",
                        if live.preview.is_some() || live.failure.is_some() {
                            t.ai_abandon
                        } else {
                            t.ai_hand_over
                        },
                        false,
                    )
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.close_conflict(w, cx);
                    })),
                )
            })
            .when(review && !editing, |r| {
                r.child(
                    button(
                        if explicit_skip {
                            "ai-approve-without-backup"
                        } else {
                            "ai-approve"
                        },
                        live.checkpoint.label(
                            partial,
                            live.preview
                                .as_ref()
                                .is_some_and(ConflictPreview::is_rebase),
                        ),
                        true,
                    )
                    .on_click(cx.listener(
                        move |s, event: &ClickEvent, _, cx| {
                            if event.click_count() <= 1 {
                                s.approve_conflict(explicit_skip, cx);
                            }
                        },
                    )),
                )
            });
        let panel = col()
            .w(px(678.))
            .max_w(relative(0.97))
            .max_h(relative(0.95))
            .gap(px(13.))
            .p(px(18.))
            .text_size(px(13.))
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .shadow_lg()
            .child(header)
            .child(divider())
            .child(
                div()
                    .id(("conflict-body", usize::from(review)))
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(divider())
            .child(footer);
        row()
            .absolute()
            .inset_0()
            .top(px(layout::TITLE))
            .occlude()
            .justify_center()
            .bg(rgba(p.scrim))
            .child(panel)
    }

    fn conflict_files(&self, plan: &ConflictPreview, live: &Live, cx: &mut Context<Self>) -> Div {
        let t = i18n::ui();
        let p = palette();
        let conflicts = plan.files().filter(|v| v.3).count();
        let mut list = col()
            .gap(px(7.))
            .child(i18n::fmt!(
                ai_preview_totals,
                plan.rounds(),
                conflicts,
                plan.files().count() - conflicts
            ))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(t.ai_preview_verified),
            );
        if !plan.skipped().is_empty() {
            let mut skipped = col()
                .p(px(10.))
                .gap(px(6.))
                .rounded(px(6.))
                .bg(rgb(p.warning_bg))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.warning))
                        .child(i18n::fmt!(
                            ai_partial_count,
                            conflicts,
                            plan.skipped().len()
                        )),
                )
                .child(div().text_size(px(12.)).child(if plan.can_apply() {
                    t.ai_partial_preview
                } else {
                    t.ai_no_apply
                }));
            for (path, why) in plan.skipped() {
                skipped = skipped
                    .child(div().text_color(rgb(p.warning)).child(path.clone()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(why.clone()),
                    );
            }
            list = list.child(skipped);
        }
        if plan.can_apply() {
            for (round, summary) in plan.outcomes() {
                list = list.child(div().child(if plan.is_rebase() {
                    i18n::fmt!(ai_round_type, round, summary)
                } else {
                    summary
                }));
            }
            list = list.child(
                row().child(
                    button(
                        "preview-details",
                        if live.details {
                            t.ai_detail_close
                        } else {
                            t.ai_detail_open
                        },
                        false,
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(live) = &mut s.ai.conflict {
                            live.details = !live.details;
                        }
                        cx.notify();
                    })),
                ),
            );
        }
        if !live.details {
            return list;
        }
        let mut group = None;
        for (n, (i, j, path, is_conflict, reason)) in plan.files().enumerate() {
            if group != Some((i, is_conflict)) {
                group = Some((i, is_conflict));
                list = list
                    .child(div().pt(px(6.)).text_color(rgb(p.link)).child(i18n::fmt!(
                        ai_round_type,
                        i + 1,
                        if is_conflict { t.ai_fix } else { t.ai_related }
                    )))
                    .child(divider());
            }
            let selected = live
                .selected
                .as_ref()
                .filter(|(a, b, _)| (*a, *b) == (i, j));
            list = list.child(
                row()
                    .id(("preview-file", n))
                    .gap(px(5.))
                    .py(px(4.))
                    .cursor_pointer()
                    .hover(|r| r.bg(rgb(p.hover)))
                    .child(icon(
                        if selected.is_some() {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        14.,
                        p.muted,
                    ))
                    .child(div().flex_1().child(path.to_owned()))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(live) = &mut s.ai.conflict
                            && let Some(plan) = &live.preview
                        {
                            live.selected = if live
                                .selected
                                .as_ref()
                                .is_some_and(|(a, b, _)| (*a, *b) == (i, j))
                            {
                                None
                            } else {
                                plan.diff(i, j).map(|d| (i, j, d))
                            };
                        }
                        cx.notify();
                    })),
            );
            list = list.child(
                div()
                    .pl(px(19.))
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(reason.to_owned()),
            );
            if let Some((_, _, diff)) = selected {
                list = list.child(
                    div()
                        .id(("conflict-diff", n))
                        .bg(rgb(p.panel))
                        .p(px(10.))
                        .overflow_x_scroll()
                        .child(col().text_size(px(12.)).whitespace_nowrap().children(
                            diff.lines().map(|line| {
                                let color = match line.as_bytes().first() {
                                    Some(b'+') => p.success,
                                    Some(b'-') => p.danger,
                                    Some(b'@') => p.link,
                                    _ => p.text,
                                };
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(color))
                                    .child(line.to_owned())
                            }),
                        )),
                );
            }
        }
        list.child(divider()).child(
            div()
                .text_color(rgb(p.muted))
                .text_size(px(12.))
                .child(plan.summary().to_owned()),
        )
    }
}

#[cfg(all(test, windows))]
mod acceptance;
#[cfg(test)]
mod tests {
    use super::{Activity, ConflictActivity, FileProgress, clock};
    #[test]
    fn feedback_is_one_short_line_without_reports_or_commands() {
        use super::concise_feedback;
        for s in [
            "GITFLUX_REPORT",
            "{\"files\":[]}",
            "git diff",
            "```rust",
            "PS D:\\repo>",
        ] {
            assert_eq!(concise_feedback(s), None);
        }
        assert_eq!(
            concise_feedback("正在检查分页逻辑\n详细内容").as_deref(),
            Some("正在检查分页逻辑")
        );
        assert_eq!(
            concise_feedback(&"字".repeat(200)).unwrap().chars().count(),
            121
        );
    }
    #[test]
    fn replies_are_one_shot_and_waiting_stops_on_cancel() {
        use super::*;
        let slot = Pending::default();
        let token = Cancel::default();
        let ui = interaction(
            slot.clone(),
            Arc::new(Mutex::new(Activity::new())),
            token.clone(),
        );
        let ask = move || {
            ui(Notice::Ask(Question {
                title: "approval".into(),
                detail: String::new(),
                technical: false,
                purpose: None,
                choices: vec!["once".into()],
                secret: false,
                text: false,
            }))
        };
        let wait = || {
            for _ in 0..200 {
                if let Some(q) = slot.lock().unwrap().as_ref() {
                    return q.id;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("request missing")
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(&ask);
            let id = wait();
            respond(&slot, id, Answer::Choice(0));
            assert_eq!(first.join().unwrap().unwrap(), Answer::Choice(0));
            let second = scope.spawn(&ask);
            assert_ne!(wait(), id);
            respond(&slot, id, Answer::Choice(0));
            token.cancel();
            assert!(second.join().unwrap().is_err());
            assert!(slot.lock().unwrap().is_none());
        });
    }
    #[test]
    fn agent_retry_and_unconfirmed_switch_never_enter_builtin_provider() {
        use super::Restart::{Retry, SwitchToBuiltin};
        for bound in [false, true] {
            for confirmed in [false, true] {
                assert_eq!(Retry.route(false, bound, confirmed), Some(false));
                assert_eq!(
                    SwitchToBuiltin.route(false, bound, confirmed),
                    (bound && confirmed).then_some(true)
                );
                assert_eq!(Retry.route(true, bound, confirmed), Some(true));
                assert_eq!(SwitchToBuiltin.route(true, bound, confirmed), None);
            }
        }
    }
    #[test]
    fn progress_counts_unique_paths_in_current_round() {
        let mut a = Activity::new();
        a.record(ConflictActivity::Round(1, 2, "merge"));
        for name in ["first", "first", "second"] {
            a.record(ConflictActivity::File(FileProgress::Solved(
                name.into(),
                "ok".into(),
            )));
        }
        assert_eq!(a.resolved.len(), 2);
        a.record(ConflictActivity::Skipped("second".into(), "manual".into()));
        assert_eq!((a.resolved.len(), a.skipped.len()), (1, 1));
        a.record(ConflictActivity::Round(2, 1, "rebase"));
        assert!(
            a.resolved.is_empty()
                && a.skipped.is_empty()
                && a.feedback.is_empty()
                && a.file.is_empty()
        );
        assert_eq!((a.files, a.round), (1, 2));
        assert_eq!(clock(121), "02:01");
    }
}

use super::*;
use anyhow::Result;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trigger {
    User,
    Background,
    Watcher,
}

impl Trigger {
    fn silent(self, error: &anyhow::Error) -> bool {
        self != Self::User && error.is::<repo_session::MissingGit>()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenMode {
    Normal,
    Only,
    Restore,
}

fn spawn_work<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> impl Future<Output = Result<T>> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(work());
    });
    async move {
        rx.recv()
            .await
            .unwrap_or_else(|_| Err(anyhow::anyhow!(i18n::ui().background_task_interrupted)))
    }
}

pub(super) fn worker<T: Send + 'static>(
    cx: &mut Context<Desktop>,
    work: impl FnOnce() -> Result<T> + Send + 'static,
    done: impl FnOnce(&mut Desktop, Result<T>, &mut Context<Desktop>) + 'static,
) {
    let pending = spawn_work(work);
    cx.spawn(async move |this, cx| {
        let result = pending.await;
        let _ = this.update(cx, move |s, cx| {
            done(s, result, cx);
            cx.notify();
        });
    })
    .detach();
}
pub(super) fn next(t: &mut Cancel) -> Cancel {
    t.cancel();
    *t = Cancel::default();
    t.clone()
}
impl Desktop {
    /// A credential form needs a live window for focus. Drop stale completions
    /// rather than opening a prompt on a different repository.
    pub(super) fn repo_window_worker<T: Send + 'static>(
        &self,
        w: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let epoch = self.epoch.repo;
        let pending = spawn_work(work);
        cx.spawn_in(w, async move |this, cx| {
            let result = pending.await;
            let _ = this.update_in(cx, |s, w, cx| {
                if epoch == s.epoch.repo {
                    done(s, result, w, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub fn probe_tools(&self, cx: &mut Context<Self>) {
        let exe = self.prefs.git.clone();
        worker(
            cx,
            move || Ok(Repository::tools(&exe)),
            |s, text, _| {
                if let Some(f) = &mut s.form
                    && f.id == "settings"
                    && let Ok(info) = text
                {
                    f.prompt = i18n::fmt!(detected_tools, info);
                }
            },
        );
    }
    pub fn info(&mut self, text: impl Into<String>) {
        self.note = text.into();
        self.error = false;
    }
    pub fn fail(&mut self, text: impl ToString) {
        self.note = text.to_string();
        self.error = true;
    }
    fn stop(&mut self) {
        self.cancel_ai();
        self.stop_key_test();
        self.ai = Default::default();
        self.undo.cancel();
        self.recovery = Default::default();
        self.schedule = None;
        self.author_line = None;
        self.history_labels = Default::default();
        self.branch_trees = Default::default();
        self.external = None;
        self.workflow = None;
        self.modules = Default::default();
        self.identity = None;
        if let Some(t) = self.sync.task.take() {
            t.cancel()
        }
        self.sync = Default::default();
        self.log_token.cancel();
        self.status_token.cancel();
        self.status_current = false;
        self.status_folder = None;
        self.refs_token.cancel();
        self.details_token.cancel();
        self.diff_token.cancel();
        self.watch = None;
        self.context = None;
        self.organizer = None;
        self.files_selected = Default::default();
        self.browser.reset();
        self.nav = Default::default();
        self.scope = Default::default();
        self.reset_inputs = true;
        self.epoch.repo += 1;
        self.epoch.history += 1;
        self.epoch.status += 1;
        self.epoch.refs += 1;
        self.epoch.details += 1;
        self.epoch.diff += 1;
        self.reading = false;
    }
    pub fn home(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.tab_history.retain(&self.prefs.tabs);
        self.stop();
        self.repo = None;
        self.preview_latest_stash = false;
        self.page = Page::Home;
        self.prefs.last = None;
        self.status = Default::default();
        self.timeline = Timeline::default();
        self.reset_preview(cx);
        self.info(i18n::ui().ready);
        self.save_session();
        cx.notify();
    }
    pub fn close_tab(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let next = self.prefs.close(path);
        self.tab_history.retain(&self.prefs.tabs);
        if self.repo.as_ref().is_some_and(|g| g.path() == path) {
            self.home(cx);
            if let Some(next) = next {
                self.restore_tab(next, cx);
            }
        } else {
            self.save_session();
            cx.notify();
        }
    }
    pub fn save_session(&mut self) {
        if let Err(e) = self.prefs.save_session() {
            self.fail(e);
        }
    }
    pub fn bookmark(&mut self, path: &Path, cx: &mut Context<Self>) {
        let added = self.prefs.toggle_bookmark(path);
        self.info(if added {
            i18n::ui().bookmarked
        } else {
            i18n::ui().bookmark_removed_files_remain_on_disk
        });
        self.save_session();
        cx.notify();
    }
    pub fn only_tab(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.repo.as_ref().is_some_and(|g| g.path() == path) {
            self.prefs.tabs.retain(|p| p == path);
            self.tab_history.retain(&[]);
            self.save_session();
        } else {
            self.open_tab(path.to_owned(), None, OpenMode::Only, cx)
        }
    }
    pub fn open(&mut self, path: PathBuf, create: Option<String>, cx: &mut Context<Self>) {
        self.open_tab(path, create, OpenMode::Normal, cx);
    }
    pub(super) fn restore_tab(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_tab(path, None, OpenMode::Restore, cx);
    }
    fn open_tab(
        &mut self,
        path: PathBuf,
        create: Option<String>,
        mode: OpenMode,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let trigger = if mode == OpenMode::Restore {
            Trigger::Background
        } else {
            Trigger::User
        };
        self.busy = true;
        self.info(i18n::ui().opening_repository);
        let transfer = create
            .as_ref()
            .filter(|v| !v.is_empty())
            .map(|_| self.start_transfer(cx));
        self.menu = None;
        let exe = self.prefs.git.clone();
        worker(
            cx,
            move || {
                let g = if let Some(url) = create {
                    if let Some(t) = transfer {
                        Repository::clone_remote(&path, &exe, &url, &t)?
                    } else {
                        Repository::create(&path, &exe, None)?
                    }
                } else {
                    Repository::open(&path, &exe)?
                };
                let watch = g.watch();
                Ok((g, watch))
            },
            move |s, r, cx| {
                s.busy = false;
                s.sync.task = None;
                let (repo, watch) = match r {
                    Ok(v) => v,
                    Err(e) if trigger.silent(&e) => {
                        // Keep the last workspace and tabs available for a later retry.
                        s.info(i18n::ui().ready);
                        return;
                    }
                    Err(e) => {
                        s.fail(format!("{e:#}"));
                        return;
                    }
                };
                if mode != OpenMode::Only
                    && let Some(old) = &s.repo
                    && old.path() != repo.path()
                {
                    s.tab_history.remember(old);
                }
                s.stop();
                timings::mark("repository_open");
                let root = repo.path().to_owned();
                if mode == OpenMode::Only {
                    s.prefs.tabs.clear();
                    s.tab_history.retain(&[]);
                }
                let unchanged = mode == OpenMode::Restore
                    && s.prefs.last.as_ref() == Some(&root)
                    && s.prefs.recent.first() == Some(&root)
                    && s.prefs.tabs.contains(&root);
                s.prefs.remember(&root);
                s.tab_history.retain(&s.prefs.tabs);
                s.info(i18n::ui().ready);
                if !unchanged && let Err(e) = s.prefs.save_session() {
                    s.fail(e)
                }
                s.amend = None;
                s.page = if std::mem::take(&mut s.start_in_files)
                    || (s.start_commit.is_none()
                        && !s.preview_latest_stash
                        && s.prefs.display_for(Some(&root)).files)
                {
                    Page::Files
                } else {
                    Page::History
                };
                s.history_view = s.prefs.views.get(&root).copied().unwrap_or_default();
                s.repo = Some(repo);
                s.check_recovery_on_open(cx);
                s.apply_display(cx);
                s.schedule_auto(cx);
                s.branch_filter = if s.history_view.current {
                    "HEAD".to_string()
                } else {
                    String::new()
                };
                s.search.clear();
                s.sidebar_scroll = UniformListScrollHandle::new();
                s.file_scroll = Default::default();
                s.status = Default::default();
                s.refs = Refs::default();
                s.timeline = Timeline::default();
                s.timeline_scroll = UniformListScrollHandle::new();
                s.reset_preview(cx);
                match watch {
                    Ok(w) => s.listen(w, cx),
                    Err(e) => s.fail(i18n::fmt!(watcher_unavailable, e)),
                }
                s.read_changes(true, trigger, cx);
            },
        );
        cx.notify()
    }
    fn listen(&mut self, w: Watch, cx: &mut Context<Self>) {
        let rx = w.events.clone();
        self.watch = Some(w);
        let generation = self.epoch.repo;
        cx.spawn(async move |this, cx| {
            while rx.recv().await.is_ok() {
                // Wait for a quiet interval without starting a Git process for
                // each file in a batch. Continuous imports still get a progress read.
                for _ in 0..refresh::WATCH_BURST {
                    cx.background_executor()
                        .timer(refresh::WATCH_INTERVAL)
                        .await;
                    if rx.try_recv().is_err() {
                        break;
                    }
                }
                // A preview or tool probe can finish without an explicit refresh.
                while this
                    .read_with(cx, |s, _| s.busy && s.epoch.repo == generation)
                    .unwrap_or(false)
                {
                    cx.background_executor().timer(refresh::WRITE_POLL).await;
                }
                if !this
                    .update(cx, |s, cx| {
                        if s.epoch.repo != generation {
                            return false;
                        }
                        // A post-write read may already have consumed this burst.
                        if s.watch.as_ref().is_some_and(Watch::pending) {
                            s.read_changes(false, Trigger::Watcher, cx)
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub fn refresh(&mut self, full: bool, cx: &mut Context<Self>) {
        self.read_changes(full, Trigger::User, cx)
    }
    pub(super) fn background_refresh(&mut self, full: bool, cx: &mut Context<Self>) {
        self.read_changes(full, Trigger::Background, cx)
    }
    fn read_changes(&mut self, mut full: bool, trigger: Trigger, cx: &mut Context<Self>) {
        let Some(g) = self.repo.clone() else { return };
        let from_watcher = trigger == Trigger::Watcher;
        let folder = self.watch.as_ref().and_then(|watch| {
            let _ = watch.events.try_recv();
            full |= watch.refs.try_recv().is_ok();
            watch.take_folder()
        });
        // Cancelling an outstanding read can discard a different folder's updates.
        let scoped = folder.filter(|dir| {
            from_watcher
                && !full
                && (self.status_current || self.status_folder.as_ref() == Some(dir))
        });
        self.status_folder = scoped.clone();
        if from_watcher && timings::enabled() {
            timings::mark(if scoped.is_some() {
                "folder_request"
            } else {
                "full_request"
            });
        }
        // Build large lists against the incoming snapshot off the UI thread.
        // A view change while reading invalidates the precomputed rows.
        let prepared = (self.page == Page::Files).then(|| {
            (
                self.browser.generation,
                self.browser.view.clone(),
                self.browser.checked.clone(),
            )
        });
        let previous = self.status.clone();
        self.status_current = false;
        self.epoch.status += 1;
        let epoch = self.epoch.status;
        let token = next(&mut self.status_token);
        worker(
            cx,
            move || {
                let finish = |status: Status, partial| {
                    let message = g.resolution_message(&status);
                    let rows = prepared
                        .filter(|_| status.changed_paths >= refresh::ASYNC_ROWS)
                        .map(|(generation, view, original)| {
                            let mut checks = original.clone();
                            checks.reconcile(&status);
                            let list = view.build_with_checks(&status, &checks);
                            (generation, original, checks, list)
                        });
                    (status, partial, g.active_pull(), message, rows)
                };
                if let Some(dir) = scoped
                    && let Ok(Some(status)) = g.folder_status(&previous, &dir, &token)
                {
                    return Ok(finish(status, true));
                }
                g.status(&token).map(|s| finish(s, false))
            },
            move |s, r, cx| {
                if s.epoch.status != epoch {
                    return;
                }
                s.status_folder = None;
                if s.updating_index {
                    s.busy = false;
                    s.updating_index = false;
                }
                // Folder-only notifications coalesce into a full status read
                // after the quiet period. Avoid scanning the entire index twice.
                // Even a failed status read must allow module errors and retry.
                if !matches!(&r, Ok((_, true, ..))) {
                    s.refresh_submodules(cx);
                }
                match r {
                    Ok((result, partial, pull, message, rows)) => {
                        s.ai.pending = message;
                        let reset_checks = s.ai.pull.is_some() && pull.is_none();
                        if reset_checks {
                            s.browser.checked.clear();
                        }
                        s.ai.pull = pull;
                        s.status_current = true;
                        if partial {
                            timings::mark("folder_status");
                            // Reconcile after a quiet period, including notifications missed by the OS.
                            cx.spawn(async move |this, cx| {
                                cx.background_executor()
                                    .timer(refresh::RECONCILE_AFTER)
                                    .await;
                                let _ = this.update(cx, |s, cx| {
                                    if s.epoch.status == epoch && !s.busy {
                                        s.background_refresh(false, cx)
                                    }
                                });
                            })
                            .detach();
                        }
                        let had_conflicts = s.status.conflicts > 0;
                        let recover = s.status.branch.is_empty()
                            && (result.operation.is_some()
                                || result.conflicts > 0
                                || s.ai.pull.is_some())
                            && !s.preview_latest_stash;
                        if recover {
                            timings::mark("conflict_recovery_ready")
                        }
                        let check_undo = full || s.status.head != result.head;
                        s.status = Arc::new(result);
                        s.recheck_message();
                        if check_undo {
                            s.check_undo(cx);
                        }
                        // A checkbox click can change the selection without
                        // changing the list generation while the worker runs.
                        let prepared = rows.filter(|(generation, original, _, _)| {
                            *generation == s.browser.generation
                                && s.browser.checked.same_snapshot(original)
                        });
                        let ready = if let Some((_, _, checks, list)) = prepared {
                            s.browser.checked = checks;
                            Some(list)
                        } else {
                            s.browser.checked.reconcile(&s.status);
                            None
                        };
                        if recover && s.page == Page::History {
                            s.cancel_history();
                            s.page = Page::Files;
                            s.reset_preview(cx);
                        }
                        let reset_filter = had_conflicts
                            && s.status.conflicts == 0
                            && s.browser.view.filter == workspace::Filter::Conflicted;
                        if reset_filter {
                            s.browser.view.filter = workspace::Filter::Pending;
                        }
                        timings::status(s.status.staged.len(), s.status.unstaged.len());
                        if s.page == Page::Files {
                            s.load_author(cx);
                            if let Some(list) = ready
                                && !reset_filter
                                && !reset_checks
                            {
                                s.browser.generation += 1;
                                s.install_list(list, true, cx);
                            } else {
                                s.rebuild_files(true, cx);
                            }
                        }
                    }
                    Err(e) if trigger.silent(&e) => {}
                    Err(e) => s.fail(e),
                }
            },
        );
        if full {
            self.epoch.refs += 1;
            let g = self.repo.clone().unwrap();
            g.clear_previews();
            // This consumes the inactive tab's entry exactly once. Subsequent
            // refreshes, including F5 and post-write reads, have no fallback.
            self.tab_history.restore(&g);
            if matches!(self.page, Page::History | Page::Search)
                && let Some(i) = self.timeline.selected
                && self
                    .selected
                    .as_ref()
                    .is_some_and(|f| f.side == Side::Commit)
            {
                // Metadata (attributes, replacement refs, shallow boundaries)
                // can change an already displayed patch even for the same SHA.
                self.load_commit_from(i, self.compare_base.clone(), trigger, cx);
            }
            let epoch = self.epoch.refs;
            let token = next(&mut self.refs_token);
            worker(
                cx,
                move || g.refs(&token),
                move |s, res, cx| {
                    if s.epoch.refs == epoch {
                        match res {
                            Ok(r) => {
                                if let Some(entry) = &s.stash {
                                    if let Some(updated) =
                                        r.stashes.iter().find(|e| e.oid == entry.oid)
                                    {
                                        s.stash = Some(updated.clone());
                                    } else {
                                        s.enter_files(cx);
                                    }
                                }
                                s.refs = r;
                                s.branch_trees.rebuild("branches", &s.refs.branches);
                                s.branch_trees.rebuild("remotes", &s.refs.remotes);
                                if std::mem::take(&mut s.preview_latest_stash) {
                                    if let Some(entry) = s.refs.stashes.first().cloned() {
                                        s.view_stash(entry, cx)
                                    } else {
                                        s.info(i18n::ui().no_stashes_in_this_repository);
                                        s.load_history(false, cx);
                                    }
                                }
                            }
                            Err(e) if trigger.silent(&e) => {}
                            Err(e) => {
                                if std::mem::take(&mut s.preview_latest_stash) {
                                    s.load_history(false, cx);
                                }
                                s.fail(e);
                            }
                        }
                    }
                },
            );
            // File and stash views do not need a timeline or a second diff. Entering
            // history/search explicitly loads the requested filter from the start.
            if matches!(self.page, Page::History | Page::Search) && !self.preview_latest_stash {
                if let Some((key, base)) = self.start_commit.take() {
                    self.navigate(&key, base, cx)
                } else {
                    self.load_history_from(false, trigger, cx)
                }
            }
        }
        cx.notify()
    }
    pub fn find(&mut self, cx: &mut Context<Self>) {
        self.nav.reset_location();
        self.nav.follow_from = None;
        if self.scope != history::SearchScope::Message {
            self.nav.criteria = Default::default()
        }
        self.search = self.scope.query(self.query.read(cx).value().as_ref());
        self.preview_latest_stash = false;
        self.start_search(cx)
    }
    pub fn start_search(&mut self, cx: &mut Context<Self>) {
        self.page = Page::Search;
        self.timeline = Timeline::default();
        self.timeline_scroll = UniformListScrollHandle::new();
        self.reset_preview(cx);
        self.load_history(false, cx)
    }
    pub fn history_for(&mut self, filter: String, cx: &mut Context<Self>) {
        self.preview_latest_stash = false;
        self.page = Page::History;
        self.nav.reset_location();
        self.nav.follow_from = None;
        self.nav.criteria = Default::default();
        if filter == "HEAD" || filter.is_empty() {
            self.history_view.current = filter == "HEAD";
            self.persist_view();
        }
        self.branch_filter = filter;
        self.search.clear();
        self.timeline = Timeline::default();
        self.timeline_scroll = UniformListScrollHandle::new();
        self.reset_preview(cx);
        self.load_history(false, cx)
    }
    pub(super) fn load_author(&mut self, cx: &mut Context<Self>) {
        if self.author_line.is_some() {
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.epoch.author += 1;
        let epoch = (self.epoch.repo, self.epoch.author);
        self.author_line = Some(i18n::ui().reading_commit_identity.into());
        worker(
            cx,
            move || repo.identity(None),
            move |s, result, _| {
                if epoch != (s.epoch.repo, s.epoch.author) {
                    return;
                }
                s.author_line = Some(match result {
                    Ok(id) if !id.name.is_empty() && !id.email.is_empty() => {
                        format!("{} <{}>", id.name, id.email)
                    }
                    _ => i18n::ui().set_git_name_and_email.into(),
                })
            },
        );
    }
    pub fn enter_files(&mut self, cx: &mut Context<Self>) {
        self.load_author(cx);
        self.preview_latest_stash = false;
        self.cancel_history();
        self.page = Page::Files;
        self.files_selected = Default::default();
        self.reset_preview(cx);
        self.rebuild_files(true, cx)
    }
    pub fn persist_view(&mut self) {
        if let Some(g) = &self.repo {
            self.prefs
                .views
                .insert(g.path().to_owned(), self.history_view);
            if let Err(e) = self.prefs.save_session() {
                self.fail(e)
            }
        }
    }
    pub fn uncommitted_row(&self) -> usize {
        usize::from(
            self.page == Page::History
                && self.nav.anchor.is_none()
                && (!self.status.unstaged.is_empty() || !self.status.staged.is_empty())
                && (self.branch_filter.is_empty()
                    || self.branch_filter == "HEAD"
                    || self.branch_filter.strip_prefix("refs/heads/")
                        == Some(self.status.branch.as_str())),
        )
    }
    pub fn load_history(&mut self, append: bool, cx: &mut Context<Self>) {
        self.load_history_from(append, Trigger::User, cx)
    }
    fn load_history_from(&mut self, append: bool, trigger: Trigger, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if append && (self.reading || !self.timeline.more) {
            return;
        }
        self.epoch.history += 1;
        let epoch = self.epoch.history;
        let token = next(&mut self.log_token);
        self.reading = true;
        self.nav.paused = false;
        let mut q = self.history_query();
        q.limit = if append {
            history::MORE
        } else {
            self.timeline
                .rows
                .len()
                .clamp(history::FIRST_PAGE, git_model::limits::HISTORY_PAGE)
        };
        q.skip = if append { self.timeline.rows.len() } else { 0 };
        let filtered = !q.search.is_empty()
            || q.path.is_some()
            || !q.author.is_empty()
            || !q.since.is_empty()
            || !q.until.is_empty();
        let mut timeline = if append {
            self.timeline.next_page()
        } else {
            Timeline::default()
        };
        let anchor = self.timeline.selected().map(|c| c.id.clone());
        let previous = self.timeline.rows.len();
        worker(
            cx,
            move || {
                let page = if append {
                    repo.history(&q, &token)?
                } else {
                    repo.history_window(&q, previous, anchor.as_deref(), &token)?
                };
                timeline.append(page, filtered);
                Ok(timeline)
            },
            move |s, r, cx| {
                if s.epoch.history != epoch {
                    return;
                }
                s.reading = false;
                match r {
                    Ok(mut timeline) => {
                        if append {
                            s.timeline.extend_page(timeline);
                            cx.notify();
                            return;
                        }
                        let old = s.timeline.selected().map(|c| c.id.clone());
                        let old_idx = s.timeline.selected;
                        let kept = old
                            .as_ref()
                            .and_then(|key| timeline.rows.iter().position(|(c, _)| &c.id == key));
                        if let (Some(before), Some(after)) = (old_idx, kept)
                            && before != after
                        {
                            let handle = &s.timeline_scroll.0.borrow().base_handle;
                            let mut offset = handle.offset();
                            if timings::enabled()
                                && let Some(oid) = old
                            {
                                s.nav.check_position = Some((
                                    oid,
                                    offset.y + px(before as f32 * navigation::HISTORY_ROW),
                                ));
                            }
                            offset.y -=
                                px((after as f32 - before as f32) * navigation::HISTORY_ROW);
                            handle.set_offset(offset);
                        }
                        timeline.selected =
                            kept.or_else(|| (!timeline.rows.is_empty()).then_some(0));
                        s.timeline = timeline;
                        timings::mark("history_layout_ready");
                        s.nav.trace = timings::enabled();
                        if matches!(s.page, Page::History | Page::Search) && kept.is_none() {
                            s.timeline_scroll = UniformListScrollHandle::new();
                            if let Some(i) = s.timeline.selected {
                                let base = s.nav.after_jump.take();
                                s.load_commit_from(i, base, trigger, cx)
                            } else {
                                s.reset_preview(cx)
                            }
                        }
                    }
                    Err(e) if trigger.silent(&e) => {}
                    Err(e) => {
                        if append {
                            s.timeline.more = false;
                        }
                        s.fail(e)
                    }
                }
            },
        );
        cx.notify()
    }
    pub fn reset_preview(&mut self, cx: &mut Context<Self>) {
        self.stash = None;
        self.expand_conflict_draft = false;
        self.compare_base = None;
        self.epoch.details += 1;
        self.details_token.cancel();
        self.details = Default::default();
        self.detail_files.reset();
        self.preview(None, cx)
    }
    pub fn select_commit(&mut self, i: usize, cx: &mut Context<Self>) {
        if self.timeline.selected == Some(i)
            && self.compare_base.is_none()
            && self.blame.is_none()
            && !self.details.files.is_empty()
            && !self.raw.is_empty()
        {
            return;
        }
        self.load_commit(i, None, cx)
    }
    pub fn load_commit(&mut self, i: usize, base: Option<String>, cx: &mut Context<Self>) {
        self.load_commit_from(i, base, Trigger::User, cx)
    }
    fn load_commit_from(
        &mut self,
        i: usize,
        base: Option<String>,
        trigger: Trigger,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let Some((commit, _)) = self.timeline.rows.get(i) else {
            return;
        };
        let id = commit.id.clone();
        let source = self
            .nav
            .source
            .take()
            .filter(|(oid, _)| *oid == id)
            .map(|(_, path)| path);
        let matched_path = source
            .or_else(|| commit.matched_path.clone())
            .or_else(|| self.history_query().path);
        let retained_path = if self.timeline.selected == Some(i) && self.compare_base == base {
            self.selected
                .as_ref()
                .filter(|f| f.side == Side::Commit)
                .map(|f| f.path.clone())
        } else {
            None
        };
        self.timeline.selected = Some(i);
        self.reset_preview(cx);
        let base = base.filter(|key| key != &id);
        self.compare_base = base.clone();
        self.file_scroll[Side::Commit as usize] = UniformListScrollHandle::new();
        let token = next(&mut self.details_token);
        let epoch = self.epoch.details;
        worker(
            cx,
            move || {
                if let Some(base) = base {
                    repo.compare(&base, &id, &token)
                } else {
                    repo.details(&id, &token)
                }
            },
            move |s, r, cx| {
                if s.epoch.details != epoch || s.page == Page::Files {
                    return;
                }
                match r {
                    Ok(details) => {
                        let selected = retained_path.or(matched_path);
                        timings::mark(if s.compare_base.is_some() {
                            "comparison_ready"
                        } else {
                            "commit_details_ready"
                        });
                        s.details = details;
                        s.refresh_detail_files(selected, false, cx)
                    }
                    Err(e) if trigger.silent(&e) => {}
                    Err(e) => s.fail(e),
                }
            },
        );
        cx.notify();
    }
    pub fn preview(&mut self, file: Option<Change>, cx: &mut Context<Self>) {
        self.preview_from(file, Trigger::User, cx)
    }
    pub(super) fn preview_automatic(&mut self, file: Option<Change>, cx: &mut Context<Self>) {
        self.preview_from(file, Trigger::Background, cx)
    }
    fn preview_from(&mut self, file: Option<Change>, trigger: Trigger, cx: &mut Context<Self>) {
        self.blame = None;
        self.epoch.diff += 1;
        let epoch = self.epoch.diff;
        let token = next(&mut self.diff_token);
        // Keep a same-path preview visible until its replacement is ready.
        // Status metadata alone cannot prove that a partial diff is unchanged.
        let retain = trigger == Trigger::Background
            && self.page == Page::Files
            && self
                .selected
                .as_ref()
                .zip(file.as_ref())
                .is_some_and(|(old, new)| {
                    old.path == new.path && old.code != 'U' && new.code != 'U'
                })
            && !self.raw.is_empty();
        let previous =
            (retain && self.selected == file && self.summary.is_empty()).then(|| self.raw.clone());
        self.refreshing_diff = retain;
        self.selected = file.clone();
        if !retain {
            timings::mark("diff_model_cleared");
            self.conflict_preview = None;
            self.diff_layout = None;
            self.raw = "".into();
            self.summary.clear();
            self.patch_info = Default::default();
            self.hunk_page = 0;
            self.diff.update(cx, |d, cx| {
                d.set_selected_lines(None, cx);
                d.set_files(Vec::new(), cx)
            });
        }
        let (Some(f), Some(g)) = (file, self.repo.clone()) else {
            return;
        };
        let id = self
            .stash
            .as_ref()
            .map(|entry| entry.revision_for(&f).to_owned())
            .or_else(|| self.timeline.selected().map(|c| c.id.clone()))
            .unwrap_or_default();
        let sides = (f.code == 'U' && f.side == Side::Worktree)
            .then(|| {
                self.status
                    .unmerged
                    .iter()
                    .find(|entry| entry.path == f.path && entry.mergeable())
                    .cloned()
            })
            .flatten();
        if !retain {
            self.summary = i18n::ui().loading_diff.into();
        }
        let base = self.compare_base.clone();
        worker(
            cx,
            move || {
                let raw = if let Some(base) = base {
                    g.compare_file(&f, &base, &id, &token)?
                } else {
                    g.diff(&f, &id, &token)?
                };
                if token.cancelled() || previous.as_deref() == Some(raw.as_str()) {
                    return Ok(None);
                }
                let mut info = workspace::PatchInfo::inspect(&raw);
                let pointer = workflows::lfs_pointer_summary(&raw);
                if pointer.is_some() {
                    info.binary = true;
                }
                let moved = f
                    .old_path
                    .as_ref()
                    .map(|old| i18n::fmt!(renamed_file, old, f.path));
                if token.cancelled() {
                    return Ok(None);
                }
                let parsed = if !info.too_long && !info.binary {
                    DiffFile::parse(&raw).unwrap_or_default()
                } else {
                    vec![]
                };
                // A missing stage or unsupported file must not block the
                // existing working-tree preview or manual resolution.
                let comparison = sides
                    .filter(|_| !info.binary && !info.too_long && !info.starts.is_empty())
                    .and_then(|entry| conflicts::compare(&g, &entry, &token));
                Ok(Some((raw, parsed, info, moved, pointer, comparison)))
            },
            move |s, res, cx| {
                if s.epoch.diff != epoch {
                    return;
                }
                s.refreshing_diff = false;
                if retain && res.is_err() {
                    s.preview(None, cx);
                    if let Err(e) = res
                        && !trigger.silent(&e)
                    {
                        s.fail(e);
                    }
                    return;
                }
                match res {
                    Ok(None) => timings::mark("diff_model_retained"),
                    Ok(Some((raw, files, info, moved, pointer, comparison))) => {
                        if retain {
                            s.diff_layout = None;
                            s.hunk_page = 0;
                            s.diff.update(cx, |d, cx| d.set_selected_lines(None, cx));
                        }
                        s.conflict_preview =
                            comparison.map(|files| conflicts::Preview::new(files, cx));
                        s.summary = if let Some(description) = pointer {
                            description
                        } else if info.binary {
                            i18n::ui().binary_diff_hint.into()
                        } else if info.too_long {
                            i18n::fmt!(diff_line_limit, workspace::PatchInfo::MAX_LINES)
                        } else if info.starts.is_empty()
                            && let Some(description) = moved
                        {
                            description
                        } else if !files.is_empty() {
                            String::new()
                        } else if raw.is_empty() {
                            i18n::ui().no_text_diff_to_display.into()
                        } else if raw.len() < refresh::RAW_PREVIEW_BYTES {
                            raw.clone()
                        } else {
                            i18n::ui().unsupported_diff_hint.into()
                        };
                        s.patch_info = info;
                        s.raw = raw.into();
                        s.diff.update(cx, |state, cx| state.set_files(files, cx));
                        timings::mark("diff_model_ready");
                        s.diagnostics.diff_ready = timings::enabled();
                    }
                    Err(e) if trigger.silent(&e) => s.summary.clear(),
                    Err(e) => s.summary = e.to_string(),
                }
            },
        );
        cx.notify()
    }
    pub fn show_blame(&mut self, cx: &mut Context<Self>) {
        let (Some(repo), Some(file)) = (self.repo.clone(), self.selected.clone()) else {
            return;
        };
        let revision = if let Some(entry) = &self.stash {
            entry.revision_for(&file).to_owned()
        } else if file.side == Side::Commit {
            self.timeline
                .selected()
                .map(|c| c.id.clone())
                .unwrap_or_default()
        } else {
            "HEAD".into()
        };
        self.epoch.diff += 1;
        let epoch = self.epoch.diff;
        let token = next(&mut self.diff_token);
        self.blame = Some(vec![]);
        self.blame_scroll = Default::default();
        self.summary = i18n::ui().loading_line_history.into();
        worker(
            cx,
            move || repo.blame(&revision, &file.path, &token),
            move |s, r, _| {
                if epoch != s.epoch.diff {
                    return;
                }
                match r {
                    Ok(lines) => {
                        s.summary = if lines.is_empty() {
                            i18n::ui().no_history_for_this_file.into()
                        } else {
                            String::new()
                        };
                        timings::mark("blame_ready");
                        s.blame = Some(lines)
                    }
                    Err(e) => s.summary = e.to_string(),
                }
            },
        );
        cx.notify()
    }
    pub fn run(&mut self, action: Op, cx: &mut Context<Self>) {
        self.run_with_message(action, None, cx)
    }
    pub(super) fn run_with_message(
        &mut self,
        action: Op,
        edit: Option<(Arc<Status>, repo_session::PendingMessage, String)>,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        let index_write = matches!(
            action,
            Op::Stage(..)
                | Op::Unstage(..)
                | Op::StageAll
                | Op::UnstageAll
                | Op::Patch { .. }
                | Op::Lines { .. }
        );
        if self.refreshing_diff
            && matches!(
                action,
                Op::Patch { .. } | Op::Lines { .. } | Op::Discard { .. }
            )
        {
            return;
        }
        self.busy = true;
        self.updating_index = index_write;
        if index_write {
            timings::mark("index_write_started");
            self.epoch.status += 1;
            self.status_token.cancel();
            self.status_current = false;
        }
        if !index_write {
            self.info(i18n::ui().running_git_operation);
        }
        let changes_history = !index_write
            && !matches!(
                action,
                Op::Discard { .. } | Op::IgnoreFile(_) | Op::Ignore { .. } | Op::Resolve { .. }
            );
        let after_filter = match &action {
            Op::RenameBranch { from, to } if self.branch_filter == format!("refs/heads/{from}") => {
                Some(format!("refs/heads/{to}"))
            }
            Op::DeleteTag { name, .. } if self.branch_filter == format!("refs/tags/{name}") => {
                Some(String::new())
            }
            Op::DeleteBranch(name) if self.branch_filter == format!("refs/heads/{name}") => {
                Some(String::new())
            }
            Op::Track { local, .. } => Some(format!("refs/heads/{local}")),
            _ => None,
        };
        let restores = matches!(action, Op::ApplyStash(_) | Op::PopStash(_));
        let can_conflict = matches!(
            action,
            Op::Merge(_)
                | Op::Rebase(_)
                | Op::CherryPick(_)
                | Op::Revert(_)
                | Op::Continue(_)
                | Op::Skip(_)
        );
        let is_commit = matches!(action, Op::Commit { .. });
        let undo = match &action {
            Op::Undo(plan) => Some(plan.clone()),
            _ => None,
        };
        worker(
            cx,
            move || match edit {
                Some((expected, message, edited)) => {
                    repo.continue_with_message(&expected, &message, &edited)
                }
                None => repo.execute(&action),
            },
            move |s, res, cx| {
                // Hold the write lock until the post-write status is installed.
                s.busy = index_write;
                let recovery = can_conflict && res.is_err();
                match res {
                    Ok(out) => {
                        if let Some(filter) = after_filter {
                            s.branch_filter = filter
                        }
                        if !index_write || s.error || !out.is_empty() {
                            s.info(if out.is_empty() {
                                i18n::ui().done.to_owned()
                            } else {
                                out
                            });
                        }
                        if is_commit {
                            s.cancel_ai();
                            s.amend = None;
                            s.undo.inserted = None;
                            if let Some(g) = &s.repo {
                                s.drafts.remove(g.path());
                            }
                        }
                        if let Some(plan) = undo {
                            s.after_undo(plan, cx);
                        }
                    }
                    Err(e) => s.fail(format!("{e:#}")),
                }
                if restores || recovery {
                    s.enter_files(cx)
                }
                s.refresh(changes_history, cx);
            },
        );
        if !index_write {
            cx.notify()
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        self.stop()
    }
}

#[cfg(test)]
mod tests {
    use super::Trigger;

    #[test]
    fn only_background_missing_git_is_silent() {
        let missing = anyhow::Error::new(repo_session::MissingGit).context("读取仓库");
        assert!(!Trigger::User.silent(&missing));
        for source in [Trigger::Watcher, Trigger::Background] {
            assert!(source.silent(&missing));
            for message in ["权限不足", "仓库不存在", "网络超时", "未找到 Git"] {
                assert!(!source.silent(&anyhow::anyhow!(message)));
            }
        }
    }
}

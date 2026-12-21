use super::*;
use workspace::{Check, FileRow, FileView, PendingList};

pub struct Browser {
    pub input: Entity<InputState>,
    pub view: FileView,
    pub list: PendingList,
    pub checked: workspace::CheckedFiles,
    pub pending: bool,
    pub trace_frame: bool,
    pub(super) generation: u64,
}

impl Browser {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n::ui().filter_files_or_paths));
        cx.subscribe(&input, |s, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && s.page == Page::Files
                && !input.read(cx).is_composing()
            {
                let text = input.read(cx).value().trim().to_owned();
                if text != s.browser.view.needle {
                    s.browser.view.needle = text;
                    s.change_view(cx);
                }
            }
        })
        .detach();
        Self {
            input,
            view: Default::default(),
            list: Default::default(),
            checked: Default::default(),
            pending: false,
            trace_frame: false,
            generation: 0,
        }
    }
    pub fn is_list(&self) -> bool {
        self.view.layout == workspace::FileLayout::List
    }
    pub fn reset(&mut self) {
        self.view = Default::default();
        self.generation += 1;
        self.list = Default::default();
        self.checked.clear();
        self.pending = false;
        self.trace_frame = false;
    }
}
impl Desktop {
    pub fn change_view(&mut self, cx: &mut Context<Self>) {
        self.file_scroll[Side::Index as usize] = Default::default();
        self.file_scroll[Side::Worktree as usize] = Default::default();
        self.rebuild_files(false, cx);
    }
    pub fn rebuild_files(&mut self, refresh: bool, cx: &mut Context<Self>) {
        self.browser.generation += 1;
        let epoch = self.browser.generation;
        let force = refresh || self.browser.pending;
        if self.status.changed_paths < refresh::ASYNC_ROWS {
            self.install_list(
                self.browser
                    .view
                    .build_with_checks(&self.status, &self.browser.checked),
                force,
                cx,
            );
            return;
        }
        // The row indices and the backing files must belong to the same snapshot.
        timings::mark("file_rows_cleared");
        self.browser.list = Default::default();
        self.browser.pending = true;
        let snapshot = self.status.clone();
        let view = self.browser.view.clone();
        let checked = self.browser.checked.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            if !refresh {
                executor.timer(refresh::FILTER_DELAY).await;
                if !this
                    .read_with(cx, |s, _| {
                        s.browser.generation == epoch && s.page == Page::Files
                    })
                    .unwrap_or(false)
                {
                    return;
                }
            }
            let list = executor
                .spawn(async move { view.build_with_checks(&snapshot, &checked) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.browser.generation == epoch && s.page == Page::Files {
                    s.install_list(list, force, cx)
                }
            });
        })
        .detach();
        cx.notify()
    }

    pub(super) fn install_list(
        &mut self,
        list: PendingList,
        refresh: bool,
        cx: &mut Context<Self>,
    ) {
        self.browser.pending = false;
        self.files_selected.retain(&self.status, &list);
        let row = self
            .selected
            .as_ref()
            .and_then(|old| {
                let find = |mut rows: std::ops::Range<usize>| {
                    rows.find(|&i| {
                        list.file(&self.status, i)
                            .is_some_and(|f| f.path == old.path)
                    })
                };
                find(list.pane(old.side)).or_else(|| {
                    // Prefer a surviving highlight in this pane to following a
                    // staged path into the other pane after a partial batch.
                    if !list.split || self.files_selected.count() > 0 {
                        return None;
                    }
                    let other = if old.side == Side::Worktree {
                        Side::Index
                    } else {
                        Side::Worktree
                    };
                    find(list.pane(other))
                })
            })
            .or_else(|| {
                (self.files_selected.count() > 0)
                    .then(|| {
                        (0..list.rows.len()).find(|&i| {
                            list.file(&self.status, i)
                                .is_some_and(|f| self.files_selected.includes(f))
                        })
                    })
                    .flatten()
            })
            .or_else(|| {
                (0..list.rows.len()).find(|&i| {
                    list.file(&self.status, i)
                        .is_some_and(|f| f.side == Side::Worktree)
                })
            })
            .or_else(|| {
                list.rows
                    .iter()
                    .position(|r| matches!(r, FileRow::File { .. }))
            });
        let candidate = row.and_then(|i| list.entry(i)).map(|entry| {
            let f = entry.primary(&self.status);
            self.selected
                .as_ref()
                .filter(|old| old.path == f.path)
                .and_then(|old| entry.change(&self.status, old.side))
                .unwrap_or(f)
                .clone()
        });
        self.keys_state.file_row = row;
        self.browser.list = list;
        if refresh || self.selected != candidate {
            self.preview_automatic(candidate, cx);
        }
        timings::mark("file_rows_ready");
        self.browser.trace_frame = timings::enabled();
        cx.notify()
    }
    pub fn toggle_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        let folded = &mut self.browser.view.collapsed;
        if !folded.remove(path) {
            folded.insert(path.into());
        }
        self.rebuild_files(false, cx);
    }
    pub fn stage_folder(&mut self, side: Side, path: &str, cx: &mut Context<Self>) {
        if let Some(i) = self
            .browser
            .list
            .rows
            .iter()
            .position(|row| matches!(row,FileRow::Folder{path:p,..} if p==path))
        {
            self.apply_scope(Some(i), side, cx)
        }
    }
    pub fn list_mode(&self) -> bool {
        self.page == Page::Files && self.browser.is_list()
    }

    pub fn file_action_label(&self, f: &Change) -> &'static str {
        if f.side == Side::Index {
            i18n::ui().unstage_file
        } else if !self.list_mode() {
            i18n::ui().stage_file
        } else if self.browser.checked.contains(f) {
            i18n::ui().uncheck
        } else {
            i18n::ui().check_file
        }
    }

    pub fn toggle_list_file(&mut self, file: &Change, cx: &mut Context<Self>) {
        if !self.list_mode() || self.busy || self.browser.pending {
            return;
        }
        let removed = self.browser.checked.contains(file);
        self.browser.checked.toggle(file);
        self.checks_changed(removed, cx)
    }

    fn checks_changed(&mut self, removed: bool, cx: &mut Context<Self>) {
        // Only pinned, non-matching rows can disappear on an uncheck.
        if removed && self.browser.list.visible.files > self.browser.list.matched.files {
            self.rebuild_files(false, cx);
        } else {
            cx.notify()
        }
    }

    pub fn all_checks(&mut self, check: bool, cx: &mut Context<Self>) {
        if !self.list_mode() || self.busy || self.browser.pending {
            return;
        }
        if check {
            self.browser
                .checked
                .select_all(&self.status, &self.browser.list);
        } else {
            self.browser.checked.clear();
        }
        self.checks_changed(!check, cx)
    }

    pub fn stage_checked(&mut self, cx: &mut Context<Self>) {
        if !self.list_mode()
            || self.busy
            || self.browser.pending
            || self.browser.checked.count() == 0
        {
            return;
        }
        let files = self.browser.checked.batch(&self.status);
        self.update_index(Side::Worktree, files, cx)
    }

    pub fn batch_files(&mut self, side: Side, cx: &mut Context<Self>) {
        if side == Side::Worktree && self.list_mode() {
            self.all_checks(true, cx);
            return;
        }
        if self.page != Page::Files {
            self.run(
                if side == Side::Index {
                    Op::UnstageAll
                } else {
                    Op::StageAll
                },
                cx,
            );
        } else {
            self.apply_scope(None, side, cx);
        }
    }
    fn apply_scope(&mut self, folder: Option<usize>, side: Side, cx: &mut Context<Self>) {
        if self.page != Page::Files || self.browser.pending || self.busy {
            return;
        }
        let files = self.browser.list.batch(&self.status, folder, side);
        self.update_index(side, files, cx)
    }
    fn update_index(&mut self, side: Side, files: Vec<Change>, cx: &mut Context<Self>) {
        if files.is_empty() {
            self.info(i18n::ui().no_applicable_files);
            cx.notify();
            return;
        }
        self.run(
            if side == Side::Index {
                Op::Unstage(files)
            } else {
                Op::Stage(files)
            },
            cx,
        )
    }
    /// Re-resolve the target against the rendered snapshot. Never let a stale
    /// row number from a previous sort, filter or repository write another file.
    pub(super) fn toggle_check(
        &mut self,
        row: Option<usize>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Files
            || self.browser.pending
            || self.busy
            || self.browser.generation != generation
        {
            return;
        }
        let view = &self.browser.list;
        if self.browser.is_list() {
            if let Some(f) = row.and_then(|i| view.file(&self.status, i)).cloned() {
                self.toggle_list_file(&f, cx)
            }
            return;
        }
        let state = match row {
            Some(i) => match view.rows.get(i) {
                Some(FileRow::Folder { counts, .. }) => counts.check(),
                Some(FileRow::File { .. }) => {
                    if let Some(f) = view.file(&self.status, i).filter(|f| f.code != 'U') {
                        self.stage_file(f.clone(), cx);
                    }
                    return;
                }
                None => return,
            },
            None => view.matched.check(),
        };
        if state != Check::Blocked {
            self.apply_scope(
                row,
                if state == Check::All {
                    Side::Index
                } else {
                    Side::Worktree
                },
                cx,
            )
        }
    }
    pub(super) fn apply_selected(&mut self, side: Side, cx: &mut Context<Self>) {
        if self.busy || self.browser.pending || self.page != Page::Files {
            return;
        }
        let selected = |f: &Change| {
            f.code != 'U'
                && if self.files_selected.count() > 0 {
                    self.files_selected.includes(f)
                } else {
                    self.selected.as_ref() == Some(f)
                }
        };
        let files: Vec<_> = self
            .browser
            .list
            .visible()
            .filter_map(|e| e.change(&self.status, side))
            .filter(|f| selected(f))
            .cloned()
            .collect();
        if side == Side::Worktree && self.list_mode() {
            self.toggle_list_batch(&files, cx);
        } else {
            self.update_index(side, files, cx)
        }
    }

    pub(super) fn toggle_list_batch(&mut self, files: &[Change], cx: &mut Context<Self>) {
        let removed = self.browser.checked.toggle_batch(files);
        self.checks_changed(removed, cx);
    }
    pub fn select_file(&mut self, row: usize, ctrl: bool, shift: bool, cx: &mut Context<Self>) {
        let list = &self.browser.list;
        if self.browser.pending || list.entry(row).is_none() {
            return;
        }
        let selection = self
            .files_selected
            .click(&self.status, list, row, ctrl, shift);
        self.keys_state.file_row = selection.as_ref().and_then(|f| {
            if list.file(&self.status, row) == Some(f) {
                Some(row)
            } else {
                (0..list.rows.len()).find(|&i| list.file(&self.status, i) == Some(f))
            }
        });
        self.preview(selection, cx);
        cx.notify()
    }
    pub fn move_file(&mut self, key: &str, shift: bool, w: &Window, cx: &mut Context<Self>) {
        let view = &self.browser.list;
        let Some(index) = self
            .keys_state
            .file_row
            .filter(|&i| view.entry(i).is_some())
        else {
            return;
        };
        let side = if view.split && index < view.visible.staged {
            Side::Index
        } else {
            Side::Worktree
        };
        let pane = view.pane(side);
        let height =
            (f32::from(w.viewport_size().height) - 332.) / if view.split { 2. } else { 1. };
        let step = (height / crate::layout::FILE_ROW).floor().max(1.) as usize;
        if let Some(local) =
            crate::keyboard::file_target(key, index - pane.start, pane.len(), step, |i| {
                view.entry(i + pane.start).is_some()
            })
        {
            let row = local + pane.start;
            if shift && self.files_selected.count() == 0 {
                self.files_selected
                    .click(&self.status, view, index, false, false);
            }
            self.file_scroll[side as usize].scroll_to_item(local, ScrollStrategy::Nearest);
            self.select_file(row, false, shift, cx);
        }
    }
}

use super::*;
use workspace::{FileView, Listing};

pub struct Browser {
    pub input: Entity<InputState>,
    pub view: FileView,
    pub lists: [Listing; 2],
    pub pending: bool,
    pub trace_frame: bool,
    generation: u64,
}

impl Browser {
    pub fn new(window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("筛选文件或路径"));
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
            lists: Default::default(),
            pending: false,
            trace_frame: false,
            generation: 0,
        }
    }
    pub fn reset(&mut self) {
        self.view = Default::default();
        self.generation += 1;
        self.lists = Default::default();
        self.pending = false;
        self.trace_frame = false;
    }
}
impl Desktop {
    pub fn change_view(&mut self, cx: &mut Context<Self>) {
        self.file_scroll[0] = Default::default();
        self.file_scroll[1] = Default::default();
        self.rebuild_files(false, cx);
    }
    pub fn rebuild_files(&mut self, refresh: bool, cx: &mut Context<Self>) {
        self.browser.generation += 1;
        let epoch = self.browser.generation;
        let force = refresh || self.browser.pending;
        if self.status.changed_paths < 2000 {
            self.install_lists(self.browser.view.build(&self.status), force, cx);
            return;
        }
        // The row indices and the backing files must belong to the same snapshot.
        self.browser.lists = Default::default();
        self.browser.pending = true;
        let snapshot = self.status.clone();
        let view = self.browser.view.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            if !refresh {
                executor.timer(Duration::from_millis(32)).await;
                if !this
                    .read_with(cx, |s, _| {
                        s.browser.generation == epoch && s.page == Page::Files
                    })
                    .unwrap_or(false)
                {
                    return;
                }
            }
            let lists = executor.spawn(async move { view.build(&snapshot) }).await;
            let _ = this.update(cx, |s, cx| {
                if s.browser.generation == epoch && s.page == Page::Files {
                    s.install_lists(lists, force, cx)
                }
            });
        })
        .detach();
        cx.notify()
    }
    fn install_lists(&mut self, lists: [Listing; 2], refresh: bool, cx: &mut Context<Self>) {
        self.browser.pending = false;
        self.browser.lists = lists;
        self.files_selected
            .retain(&self.status, &self.browser.lists);
        let visible = || {
            self.browser.lists[1]
                .visible(&self.status.unstaged)
                .chain(self.browser.lists[0].visible(&self.status.staged))
        };
        let candidate = self
            .selected
            .as_ref()
            .and_then(|prev| {
                visible().find(|f| workspace::file_key(f) == workspace::file_key(prev))
            })
            .or_else(|| {
                self.selected
                    .as_ref()
                    .and_then(|prev| visible().find(|f| f.path == prev.path))
            })
            .or_else(|| {
                if self.files_selected.count(Side::Index)
                    + self.files_selected.count(Side::Worktree)
                    > 0
                {
                    visible().find(|f| self.files_selected.includes(f))
                } else {
                    None
                }
            })
            .or_else(|| visible().next())
            .cloned();
        if refresh || self.selected != candidate {
            self.preview(candidate, cx);
        }
        timings::mark("file_rows_ready");
        self.browser.trace_frame = timings::enabled();
        cx.notify()
    }
    pub fn toggle_folder(&mut self, side: Side, path: &str, cx: &mut Context<Self>) {
        let folded = &mut self.browser.view.collapsed[side as usize];
        if !folded.remove(path) {
            folded.insert(path.into());
        }
        self.rebuild_files(false, cx);
    }
    pub fn stage_folder(&mut self, side: Side, path: &str, cx: &mut Context<Self>) {
        if self.page != Page::Files
            || self.browser.pending
            || self.browser.view.layout != workspace::FileLayout::Tree
        {
            return;
        }
        let staged = side == Side::Index;
        let items = if staged {
            &self.status.staged
        } else {
            &self.status.unstaged
        };
        let files = self.browser.lists[side as usize].visible_in(items, path);
        if files.is_empty() {
            self.info("目录内没有可见文件，请先展开目录或调整筛选条件");
        } else {
            self.run(
                if staged {
                    Op::Unstage(files)
                } else {
                    Op::Stage(files)
                },
                cx,
            )
        }
    }
    pub fn batch_files(&mut self, side: Side, cx: &mut Context<Self>) {
        let index = side == Side::Index;
        if self.page == Page::Files && self.browser.pending {
            self.info("正在筛选，稍后再试");
            return;
        }
        if self.page != Page::Files || !self.browser.view.narrow(side) {
            self.run(if index { Op::UnstageAll } else { Op::StageAll }, cx);
            return;
        }
        let files = if index {
            &self.status.staged
        } else {
            &self.status.unstaged
        };
        let visible: Vec<_> = self.browser.lists[side as usize]
            .visible(files)
            .cloned()
            .collect();
        if visible.is_empty() || self.browser.pending {
            self.info("没有可操作的可见文件");
            return;
        }
        self.run(
            if index {
                Op::Unstage(visible)
            } else {
                Op::Stage(visible)
            },
            cx,
        );
    }
    pub fn select_file(
        &mut self,
        side: Side,
        row: usize,
        ctrl: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) {
        let items = if side == Side::Index {
            &self.status.staged
        } else {
            &self.status.unstaged
        };
        let view = &self.browser.lists[side as usize];
        if view.file(items, row).is_none() {
            return;
        }
        self.keys_state.file_row = Some(row);
        let selection = self.files_selected.click(items, view, row, ctrl, shift);
        self.preview(selection, cx);
        cx.notify()
    }
    pub fn move_file(&mut self, key: &str, shift: bool, w: &Window, cx: &mut Context<Self>) {
        let Some(current) = self.selected.as_ref() else {
            return;
        };
        let side = current.side;
        if side == Side::Commit || self.browser.pending {
            return;
        }
        let items = if side == Side::Index {
            &self.status.staged
        } else {
            &self.status.unstaged
        };
        let view = &self.browser.lists[side as usize];
        let Some(index) = self
            .keys_state
            .file_row
            .filter(|&i| i < view.rows.len() && view.file(items, i) == Some(current))
            .or_else(|| (0..view.rows.len()).find(|&i| view.file(items, i) == Some(current)))
        else {
            return;
        };
        let step = ((f32::from(w.viewport_size().height) - 360.) / 2. / crate::layout::FILE_ROW)
            .floor()
            .max(1.) as usize;
        let next = crate::keyboard::file_target(key, index, view.rows.len(), step, |i| {
            view.file(items, i).is_some()
        });
        if let Some(row) = next {
            self.keys_state.file_row = Some(row);
            if shift && self.files_selected.count(side) == 0 {
                self.files_selected.click(items, view, index, false, false);
            }
            self.file_scroll[side as usize].scroll_to_item(row, ScrollStrategy::Nearest);
            self.select_file(side, row, false, shift, cx);
        }
    }
}

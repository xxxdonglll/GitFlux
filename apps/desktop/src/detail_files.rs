//! History and comparison file lists. Only publish a projection for its own details snapshot.
use super::*;
use workspace::{FileView, Listing, Order};
pub(super) struct Files {
    pub input: Entity<InputState>,
    pub list: Listing,
    pub pending: bool,
    pub order: Order,
    generation: u64,
    pending_path: Option<String>,
}
impl Files {
    pub fn new(w: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let input =
            cx.new(|cx| InputState::new(w, cx).placeholder(i18n::ui().filter_files_or_paths));
        cx.subscribe(&input, |s, t, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change)
                && !t.read(cx).is_composing()
                && matches!(s.page, Page::History | Page::Search)
            {
                s.refresh_detail_files(s.selected.as_ref().map(|f| f.path.clone()), true, cx)
            }
        })
        .detach();
        Self {
            input,
            list: Default::default(),
            pending: false,
            order: Order::Status,
            generation: 0,
            pending_path: None,
        }
    }
    pub fn reset(&mut self) {
        self.generation += 1;
        self.pending_path = None;
        self.list = Default::default();
        self.pending = false;
    }
}
impl Desktop {
    pub(super) fn refresh_detail_files(
        &mut self,
        selected: Option<String>,
        filtering: bool,
        cx: &mut Context<Self>,
    ) {
        // Several changes may coalesce while the old preview is already cleared.
        let selected = selected.or_else(|| self.detail_files.pending_path.take());
        self.detail_files.reset();
        let generation = self.detail_files.generation;
        let needle = self.detail_files.input.read(cx).value().trim().to_owned();
        let order = self.detail_files.order;
        let details = self.details.clone();
        let background = details.files.len() >= 1500;
        if background {
            self.detail_files.pending_path = selected.clone();
        }
        let build = move || {
            let list = FileView::commit_files(&details.files, &needle, order);
            let row = selected
                .as_deref()
                .and_then(|path| {
                    list.visible(&details.files)
                        .position(|f| f.path == path || f.old_path.as_deref() == Some(path))
                })
                .unwrap_or_default();
            (list, row)
        };
        if !background {
            self.install_detail_files(build(), cx);
        } else {
            self.detail_files.pending = true;
            self.preview(None, cx);
            let exec = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                if filtering {
                    exec.timer(Duration::from_millis(25)).await;
                }
                if !this
                    .read_with(cx, |s, _| s.detail_files.generation == generation)
                    .unwrap_or(false)
                {
                    return;
                }
                let list = exec.spawn(async move { build() }).await;
                let _ = this.update(cx, |s, cx| {
                    if s.detail_files.generation == generation
                        && matches!(s.page, Page::History | Page::Search)
                    {
                        s.install_detail_files(list, cx)
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }
    fn install_detail_files(&mut self, (list, i): (Listing, usize), cx: &mut Context<Self>) {
        self.detail_files.pending_path = None;
        let next = list.file(&self.details.files, i).cloned();
        self.detail_files.list = list;
        self.detail_files.pending = false;
        if next.is_some() {
            self.file_scroll[Side::Commit as usize].scroll_to_item(i, ScrollStrategy::Nearest);
        }
        if self.selected != next {
            self.preview_automatic(next, cx);
        }
        cx.notify()
    }
    pub(super) fn detail_bar(&self, cx: &mut Context<Self>) -> Div {
        let n = self.detail_files.list.count;
        let total = self.details.files.len();
        let order = self.detail_files.order;
        row()
            .h(px(40.))
            .w_full()
            .flex_shrink_0()
            .bg(rgb(palette().panel))
            .px(px(9.))
            .gap(px(6.))
            .child(
                button("detail-order", order.label(), false)
                    .h(px(26.))
                    .text_size(px(12.))
                    .px(px(5.))
                    .child(icon("arrow-down-up", 13., palette().muted))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let i = Order::ALL
                            .iter()
                            .position(|&o| o == order)
                            .unwrap_or_default();
                        s.detail_files.order = Order::ALL[(i + 1) % Order::ALL.len()];
                        s.refresh_detail_files(
                            s.selected.as_ref().map(|f| f.path.clone()),
                            false,
                            cx,
                        );
                    })),
            )
            .child(
                ellipsis(if n == total {
                    i18n::fmt!(files, n)
                } else {
                    format!("({n}/{total})")
                })
                .text_size(px(12.)),
            )
            .child(flex().child(Input::new(&self.detail_files.input).small().cleanable(true)))
    }
}

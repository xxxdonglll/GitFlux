use super::*;
use git_model::StashEntry;

impl Desktop {
    pub fn view_stash(&mut self, entry: StashEntry, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.cancel_history();
        self.reset_preview(cx);
        self.preview_latest_stash = false;
        self.page = Page::Stash;
        self.stash = Some(entry.clone());
        self.file_scroll[Side::Commit as usize] = Default::default();
        self.files_selected = Default::default();
        let epoch = self.epoch.details;
        let token = engine::next(&mut self.details_token);
        self.info("正在读取贮藏…");
        engine::worker(
            cx,
            move || repo.stash_details(&entry, &token),
            move |s, result, cx| {
                if epoch != s.epoch.details || s.page != Page::Stash {
                    return;
                }
                match result {
                    Ok(details) => {
                        let first = details.files.first().cloned();
                        s.info(format!("贮藏中有 {} 个文件", details.files.len()));
                        timings::mark("stash_files_ready");
                        s.details = details;
                        s.preview(first, cx);
                    }
                    Err(e) => s.fail(e),
                }
            },
        );
        cx.notify()
    }
    pub fn confirm_stash(&mut self, entry: StashEntry, command: &str) {
        let target = format!(
            "{}  ·  {}\n{}",
            entry.selector(),
            &entry.oid[..8],
            entry.label
        );
        let branch = &self.status.branch;
        match command {
            "apply" => self.ask("应用贮藏",format!("{target}\n\n将改动应用到 {branch} 的工作区，保留这条贮藏？"), Op::ApplyStash(entry)),
            "pop" => self.ask("弹出贮藏",format!("{target}\n\n将改动应用到 {branch} 的工作区并在成功后删除贮藏？如有冲突将保留原贮藏。"), Op::PopStash(entry)),
            "drop" => self.ask("删除贮藏",format!("{target}\n\n只删除这一条贮藏，工作区保持不变。删除后无法通过 GitFlux 恢复，确认删除？"),Op::DropStash(entry)),
            _ => {}
        }
    }
    pub fn stash_view(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let Some(entry) = &self.stash else {
            return flex().child(empty("请选择一条贮藏"));
        };
        let mut tools = row()
            .h(px(48.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(8.))
            .bg(rgb(palette().panel))
            .child(icon("archive", 17., palette().link))
            .child(
                ellipsis(entry.label.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_1(),
            );
        for (id, label) in [("apply", "应用…"), ("pop", "弹出…"), ("drop", "删除…")] {
            let target = entry.clone();
            tools = tools.child(
                button(id, label, id == "apply")
                    .when(id == "drop", |b| b.text_color(rgb(palette().danger)))
                    .when(self.busy, |b| b.opacity(0.45))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s.busy {
                            s.confirm_stash(target.clone(), id);
                            cx.notify()
                        }
                    })),
            );
        }
        let meta = col()
            .w(px(self.list_width))
            .h_full()
            .flex_shrink_0()
            .child(
                row()
                    .px(px(12.))
                    .h(px(37.))
                    .bg(rgb(palette().panel))
                    .flex_shrink_0()
                    .child(
                        ellipsis(format!("{}  ·  {}", entry.selector(), &entry.oid[..8]))
                            .flex_1()
                            .text_color(rgb(palette().muted)),
                    )
                    .child(format!("{} 个文件", self.details.files.len())),
            )
            .child(divider())
            .child(self.file_list(Side::Commit, cx));
        col().flex_1().h_full().child(tools).child(divider()).child(
            row()
                .flex_1()
                .min_h_0()
                .items_start()
                .child(meta)
                .child(self.splitter(3, cx))
                .child(self.diff_panel(w, cx)),
        )
    }
}

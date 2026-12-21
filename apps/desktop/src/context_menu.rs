use super::*;
mod files;
mod picker;
use files::{FileMenu, FilePathAction};
use picker::Picker;
pub(crate) use picker::PickerKind;

#[derive(Clone)]
pub enum Target {
    Repository(PathBuf),
    Picker(Picker),
    Filter,
    Commit(String),
    Stash(git_model::StashEntry),
    Branch(String),
    Tag(String),
    Remote(String),
    File(Change),
    Folder(String),
    Hunk(Change, Arc<str>, usize),
}
pub struct Popup {
    pub pos: Point<Pixels>,
    pub target: Target,
    files: Option<FileMenu>,
    file_path: FilePathAction,
}
impl Desktop {
    pub fn popup(&mut self, target: Target, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.busy || self.form.is_some() {
            return;
        }
        self.menu = None;
        self.keys_state.clear_menu();
        let files = if self.page == Page::Files && !self.browser.pending {
            FileMenu::new(
                &target,
                &self.status,
                &self.browser.list,
                &self.files_selected,
                &self.browser.checked,
                self.browser.generation,
            )
        } else {
            None
        };
        self.context = Some(Popup {
            pos,
            file_path: self.file_path_action(&target),
            target,
            files,
        });
        cx.stop_propagation();
        cx.notify()
    }
    pub fn ask(&mut self, title: &str, prompt: String, action: Op) {
        self.confirm_action(title, prompt, FormAction::Git(action));
    }
    fn confirm_action(&mut self, title: &str, prompt: String, action: FormAction) {
        self.keys_state.confirm = false;
        self.form = Some(Form {
            id: "confirm",
            title: title.to_owned(),
            prompt,
            action: Some(action),
            fields: vec![],
        })
    }
    fn name_form(
        &mut self,
        title: &str,
        prompt: String,
        value: &str,
        action: Op,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("请输入名称")
                .default_value(value.to_owned())
        });
        input.update(cx, |s, c| s.focus(w, c));
        self.form = Some(Form {
            id: "name",
            title: title.to_owned(),
            prompt,
            action: Some(FormAction::Git(action)),
            fields: vec![input],
        });
    }
    pub fn recover_branch(&mut self, target: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.name_form(
            "从备份新建分支",
            format!("保留当前分支和工作区，在 {target} 创建恢复分支。"),
            &format!("recovered-{}", &target[..8]),
            Op::BranchAt {
                name: String::new(),
                revision: target.into(),
            },
            w,
            cx,
        )
    }
    pub fn rename(&mut self, name: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.name_form(
            "重命名分支",
            format!("将 {name} 重命名为"),
            name,
            Op::RenameBranch {
                from: name.into(),
                to: String::new(),
            },
            w,
            cx,
        )
    }
    pub fn discard(&mut self, file: Change, original: Arc<str>, hunk: Option<usize>) {
        if file.side != Side::Worktree || file.code != 'M' || !original.contains("\n@@ ") {
            self.fail("请在未暂存文件中选择有文本修改的已跟踪文件。");
            return;
        }
        let part = hunk
            .map(|i| format!("第 {} 个未暂存区块", i + 1))
            .unwrap_or_else(|| "全部未暂存修改".to_owned());
        self.ask("丢弃更改",format!("确认丢弃 {} 的{part}？\n保留已暂存内容。此操作会改写工作区文件，无法通过 GitFlux 撤销。",file.path),Op::Discard{file,original,hunk});
    }
    pub(super) fn context_entries(&self, p: &Popup) -> Vec<(&'static str, SharedString)> {
        let actions: &[(&'static str, &'static str)] = match &p.target {
            Target::Picker(_) => &[],
            Target::Repository(path) => &[
                ("home", "本地仓库与书签"),
                ("open", "添加仓库…"),
                (
                    "bookmark",
                    if self.prefs.bookmarks.contains(path) {
                        "删除书签"
                    } else {
                        "将此仓库存入书签"
                    },
                ),
                ("copy-dir", "复制仓库路径"),
                ("close", "关闭仓库"),
                ("only", "关闭其他仓库"),
                ("close-all", "关闭所有仓库"),
            ],
            Target::Filter => &workspace::Filter::ALL.map(|v| ("filter", v.label())),
            Target::Stash(_) => &[
                ("view", "查看贮藏"),
                ("apply", "应用贮藏…"),
                ("pop", "弹出贮藏…"),
                ("drop", "删除贮藏…"),
            ],
            Target::Commit(_) => &[
                ("sha", "复制 SHA 到剪贴板"),
                ("subject", "复制提交说明"),
                ("pin", "设为比较基准"),
                ("compare-pin", "与基准提交比较"),
                ("at", "新的分支…"),
                ("tag", "标签…"),
                ("pick", "遴选"),
                ("revert", "回滚提交…"),
            ],
            Target::Branch(branch) if branch == &self.status.branch => &[
                ("about-branch", "查看分支信息"),
                ("name", "复制分支名称"),
                ("rename", "重命名…"),
                ("undo-local", "撤销最后一次未推送提交…"),
                ("organize", "整理本地提交…"),
                ("untrack", "取消跟踪上游…"),
            ],
            Target::Branch(_) => &[
                ("about-branch", "查看分支信息"),
                ("checkout", "检出…"),
                ("merge", "合并至当前分支…"),
                ("rebase", "将当前分支变基到此处…"),
                ("rename", "重命名…"),
                ("name", "复制分支名称"),
                ("delete", "删除已合并分支…"),
            ],
            Target::Tag(_) => &[
                ("name", "复制标签名称"),
                ("branch-tag", "从标签创建分支…"),
                ("delete-tag", "删除本地标签…"),
            ],
            Target::Remote(_) => &[
                ("track", "检出并跟踪远程分支…"),
                ("upstream", "设为当前分支的上游…"),
                ("name", "复制分支名称"),
            ],
            Target::File(f) if f.code == 'U' => &[
                ("ours", "采用阶段 2…"),
                ("theirs", "采用阶段 3…"),
                ("edit", "在外部编辑器打开"),
                ("mark", "标记为已解决…"),
            ],
            Target::Folder(_) => &[
                ("batch", "暂存目录内匹配文件"),
                ("unbatch", "取消目录内匹配文件的暂存"),
                ("ignore-tree", "忽略此目录…"),
                ("path", "复制目录路径"),
            ],
            Target::File(f) if f.side == Side::Index => &[
                ("unstage", "取消暂存文件"),
                ("history", "选定项目的变更历史…"),
            ],
            Target::File(f) if f.side == Side::Commit => &[
                ("history", "选定项目的变更历史…"),
                ("blame", "按行审阅选定项目…"),
            ],
            Target::File(f) if f.code == '?' => &[
                ("stage", "暂存文件"),
                ("ignore", "忽略此文件…"),
                ("ignore-dir", "忽略所在目录…"),
                ("ignore-ext", "忽略相同扩展名…"),
                ("ignore-glob", "按文件名通配符忽略…"),
            ],
            Target::File(_) => &[
                ("stage", "暂存文件"),
                ("history", "选定项目的变更历史…"),
                ("blame", "按行审阅选定项目…"),
            ],
            Target::Hunk(..) => &[("discard", "丢弃区块…")],
        };
        let mut actions = actions
            .iter()
            .map(|&(cmd, label)| (cmd, label.into()))
            .collect::<Vec<_>>();
        if let Some(files) = &p.files {
            files.add_entries(&mut actions);
        }
        if let Some(entry) = p.file_path.entry() {
            actions.push(entry);
        }
        actions
    }
    pub(super) fn context_available(&self, target: &Target, cmd: &str) -> bool {
        let available = match (target, cmd) {
            (Target::File(f), "edit") => self
                .status
                .unmerged
                .iter()
                .any(|c| c.path == f.path && c.editable()),
            (Target::File(f), "ignore-dir") => f.path.contains('/'),
            (Target::File(f), "ignore-ext") => {
                git_model::IgnoreRule::Extension.line(&f.path).is_ok()
            }
            _ => true,
        };
        available && self.action_available(cmd)
    }
    pub fn context_menu(&self, p: &Popup, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        if let Target::Picker(picker) = &p.target {
            return picker.menu(p.pos, w, cx);
        }
        let actions = self.context_entries(p);
        let size = w.viewport_size();
        let mut menu = col()
            .id("context-menu")
            .absolute()
            .occlude()
            .left(p.pos.x.min(size.width - px(228.)).max(px(0.)))
            .top(
                p.pos
                    .y
                    .min(size.height - px(actions.len() as f32 * 30. + 14.))
                    .max(px(0.)),
            )
            .w(px(226.))
            .p(px(4.))
            .rounded(px(9.))
            .bg(rgb(palette().panel))
            .border_1()
            .border_color(rgb(palette().border))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.context = None;
                cx.notify()
            }));
        for (i, (cmd, label)) in actions.into_iter().enumerate() {
            let checked = matches!(p.target, Target::Filter)
                && self.browser.view.filter.label() == label.as_ref();
            if !self.context_available(&p.target, cmd) {
                menu = menu.child(
                    row()
                        .w_full()
                        .h(px(30.))
                        .px(px(12.))
                        .opacity(0.42)
                        .child(label),
                );
                continue;
            }

            menu = menu.child(
                row()
                    .id(("context-entry", i))
                    .rounded(px(5.))
                    .when(checked, |r| {
                        r.bg(rgb(palette().tint)).text_color(rgb(palette().link))
                    })
                    .when(self.keys_state.cursor == Some(i), |r| {
                        r.bg(rgb(palette().menu_selection))
                    })
                    .w_full()
                    .h(px(30.))
                    .px(px(12.))
                    .cursor_pointer()
                    .hover(|r| r.bg(rgb(palette().tint)))
                    .child(label)
                    .on_click(cx.listener(move |s, _, w, cx| s.activate_context(i, w, cx))),
            )
        }
        menu
    }
    pub(super) fn activate_context(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.context.as_ref() else {
            return;
        };
        if let Target::Picker(picker) = &p.target {
            if let Some(choice) = picker.items.get(i).cloned() {
                self.context = None;
                self.keys_state.clear_menu();
                choice.select(self, cx);
                cx.notify();
            }
            return;
        }
        let Some(&(cmd, _)) = self.context_entries(p).get(i) else {
            return;
        };
        if !self.context_available(&p.target, cmd) {
            return;
        }
        let Some(Popup {
            target: t,
            files,
            file_path,
            ..
        }) = self.context.take()
        else {
            return;
        };
        let s = self;
        s.keys_state.clear_menu();
        cx.notify();
        if s.busy {
            return;
        }
        if let Some(files) = files {
            if s.page != Page::Files
                || s.browser.pending
                || s.browser.generation != files.generation
            {
                s.fail("文件列表已变化，请重新选择");
                return;
            }
            if files.activate(cmd, s, cx) {
                return;
            }
        }
        match (&t, cmd) {
            (Target::Repository(_), "home") => s.home(cx),
            (Target::Repository(_), "open") => s.trigger("open", w, cx),
            (Target::Repository(path), "bookmark") => s.bookmark(path, cx),
            (Target::Repository(path), "copy-dir") => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()))
            }
            (Target::Repository(path), "close") => s.close_tab(path, cx),
            (Target::Repository(path), "only") => s.only_tab(path, cx),
            (Target::Repository(_), "close-all") => {
                s.prefs.tabs.clear();
                s.home(cx);
            }
            (Target::Filter, _) => {
                s.browser.view.filter = workspace::Filter::ALL[i];
                s.change_view(cx);
            }
            (Target::Stash(entry), "view") => s.view_stash(entry.clone(), cx),
            (Target::Stash(entry), action) => s.confirm_stash(entry.clone(), action),
            (Target::Commit(oid), "sha") => {
                cx.write_to_clipboard(ClipboardItem::new_string(oid.clone()))
            }
            (Target::Commit(oid), "pin") => {
                s.nav.pinned = Some(oid.clone());
                s.info(format!(
                    "已固定 {}，选择另一条提交后点击「与基准比较」",
                    &oid[..8]
                ));
            }
            (Target::Commit(oid), "compare-pin") => {
                if let Some(i) = s.timeline.rows.iter().position(|(c, _)| c.id == *oid) {
                    s.load_commit(i, s.nav.pinned.clone(), cx)
                }
            }
            (Target::Commit(oid), "subject") => {
                if let Some((c, _)) = s.timeline.rows.iter().find(|(c, _)| c.id == *oid) {
                    cx.write_to_clipboard(ClipboardItem::new_string(c.subject.clone()))
                }
            }
            (Target::Commit(oid), "at") => s.name_form(
                "新的分支",
                format!("在 {} 创建分支，保留当前检出。", &oid[..8]),
                "",
                Op::BranchAt {
                    name: String::new(),
                    revision: oid.clone(),
                },
                w,
                cx,
            ),
            (Target::Commit(oid), "tag") => s.name_form(
                "标签",
                format!("在 {} 创建轻量标签。", &oid[..8]),
                "",
                Op::TagAt {
                    name: String::new(),
                    revision: oid.clone(),
                },
                w,
                cx,
            ),
            (Target::Commit(oid), "pick") => s.ask(
                "遴选",
                format!("将提交 {oid} 应用到当前分支？"),
                Op::CherryPick(oid.clone()),
            ),
            (Target::Commit(oid), "revert") => s.ask(
                "回滚提交",
                format!("创建一个新提交来撤销 {oid}？"),
                Op::Revert(oid.clone()),
            ),
            (Target::File(f), key @ ("edit" | "mark" | "ours" | "theirs")) => {
                s.conflict_action(&f.path, key, cx)
            }
            (Target::Tag(b), "branch-tag") => {
                if let Some(id) = s.refs.tag_targets.get(b).cloned() {
                    s.name_form(
                        "从标签创建分支",
                        format!("从标签 {b} 创建分支"),
                        "",
                        Op::BranchAt {
                            name: String::new(),
                            revision: id,
                        },
                        w,
                        cx,
                    );
                }
            }
            (Target::Tag(b), "delete-tag") => {
                if let Some(expected) = s.refs.tag_targets.get(b).cloned() {
                    s.ask(
                        "删除本地标签",
                        format!("删除本地标签 {b}？远端标签保持不变。"),
                        Op::DeleteTag {
                            name: b.clone(),
                            expected,
                        },
                    );
                }
            }
            (Target::Branch(b), "about-branch") => {
                if let Some(info) = s.refs.branch_info.get(b) {
                    let value = |v: &str| {
                        if v.is_empty() {
                            "无".to_string()
                        } else {
                            v.to_owned()
                        }
                    };
                    s.form = Some(Form {
                        id: "about",
                        title: b.clone(),
                        prompt: format!(
                            "提交  {}\n上游  {}\n工作树  {}",
                            info.tip,
                            value(&info.upstream),
                            value(&info.worktree)
                        ),
                        fields: vec![],
                        action: None,
                    });
                }
            }
            (Target::Branch(b), "undo-local") if b == &s.status.branch => s.preview_undo(cx),
            (Target::Branch(b), "organize") if b == &s.status.branch => s.begin_history_edit(cx),
            (Target::Branch(b), "untrack") => {
                let expected = s.status.upstream.clone();
                if b != &s.status.branch || expected.is_empty() {
                    s.fail("当前分支没有上游或已切换")
                } else {
                    s.ask(
                        "取消跟踪",
                        format!("解除 {b} 与 {expected} 的跟踪关系？保留两个分支。"),
                        Op::UnsetUpstream {
                            branch: b.clone(),
                            expected,
                        },
                    );
                }
            }
            (Target::Remote(remote), "upstream") => {
                let branch = s.status.branch.clone();
                if !s.refs.branch_info.contains_key(&branch) || remote.ends_with("/HEAD") {
                    s.fail("请选择本地分支和具体的远端分支")
                } else {
                    s.ask(
                        "设置上游",
                        format!("将 {branch} 的上游设为 {remote}？后续拉取和推送目标会改变。"),
                        Op::SetUpstream {
                            branch,
                            remote_ref: remote.clone(),
                        },
                    );
                }
            }
            (Target::Tag(b) | Target::Branch(b) | Target::Remote(b), "name") => {
                cx.write_to_clipboard(ClipboardItem::new_string(b.clone()))
            }
            (Target::Branch(b), "checkout") => {
                s.ask("检出", format!("切换到 {b}？"), Op::Switch(b.clone()))
            }
            (Target::Branch(b), "merge") => s.ask(
                "合并",
                format!("将 {b} 合并到 {}？", s.status.branch),
                Op::Merge(b.clone()),
            ),
            (Target::Branch(b), "rebase") => s.preview_rebase(format!("refs/heads/{b}"), cx),
            (Target::Branch(b), "rename") => s.rename(b, w, cx),
            (Target::Branch(b), "delete") => s.ask(
                "删除分支",
                format!("删除已合并的本地分支 {b}？"),
                Op::DeleteBranch(b.clone()),
            ),
            (Target::Remote(b), "track") => s.name_form(
                "检出远端分支",
                format!("跟踪 {b}，输入新本地分支名称"),
                b.split_once('/').map_or(b.as_str(), |(_, name)| name),
                Op::Track {
                    remote_ref: b.clone(),
                    local: String::new(),
                },
                w,
                cx,
            ),
            (Target::Folder(path), "path") => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))
            }
            (Target::Folder(path), "batch") => s.stage_folder(Side::Worktree, path, cx),
            (Target::Folder(path), "unbatch") => s.stage_folder(Side::Index, path, cx),
            (Target::File(f), "stage") => s.stage_file(f.clone(), cx),
            (Target::Folder(dir), "ignore-tree") => {
                let prefix = format!("{dir}/");
                if let Some(f) = s
                    .status
                    .unstaged
                    .iter()
                    .find(|f| f.code == '?' && f.path.starts_with(&prefix))
                {
                    s.review_ignore(
                        &f.path.clone(),
                        git_model::IgnoreRule::Directory(dir.clone()),
                    )
                } else {
                    s.fail("此目录没有未跟踪文件。忽略规则不影响已跟踪文件。");
                }
            }
            (Target::File(f), "ignore") => s.review_ignore(&f.path, git_model::IgnoreRule::Exact),
            (Target::File(f), "ignore-dir") => {
                if let Some((dir, _)) = f.path.rsplit_once('/') {
                    s.review_ignore(&f.path, git_model::IgnoreRule::Directory(dir.into()))
                }
            }
            (Target::File(f), "ignore-ext") => {
                s.review_ignore(&f.path, git_model::IgnoreRule::Extension)
            }
            (Target::File(f), "ignore-glob") => s.edit_ignore(&f.path, w, cx),
            (Target::File(f), "unstage") => s.run(Op::Unstage(vec![f.clone()]), cx),
            (Target::File(f), "path") => {
                cx.write_to_clipboard(ClipboardItem::new_string(f.path.clone()))
            }
            (Target::File(_), "reveal-file") => {
                if let FilePathAction::Reveal { path, .. } = &file_path
                    && file_path == s.file_path_action(&t)
                {
                    cx.reveal_path(path);
                } else {
                    s.fail("文件或选区已变化，请重新选择");
                }
            }
            (Target::File(f), "history") => s.file_history(&f.path, w, cx),
            (Target::File(f), "blame") => {
                s.selected = Some(f.clone());
                s.show_blame(cx)
            }
            (Target::Hunk(f, raw, i), "discard") => s.discard(f.clone(), raw.clone(), Some(*i)),
            _ => {}
        }
    }
}

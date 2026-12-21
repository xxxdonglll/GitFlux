use super::*;
use git_model::{Integration, SyncRequest as Request};

impl Desktop {
    pub fn trigger(&mut self, id: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        self.keys_state.clear_menu();
        cx.notify();
        if self.busy || self.form.is_some() || self.organizer.is_some() {
            return;
        }
        if !self.command_enabled(id) {
            return;
        }
        let path = self
            .repo
            .as_ref()
            .map(|g| g.path().to_path_buf())
            .unwrap_or_default();
        let title = self.commands.get(id).map_or("GitFlux", |c| c.label);
        let rev = self
            .timeline
            .selected()
            .map(|c| c.id.clone())
            .unwrap_or_default();
        let mut prompt = String::new();
        let mut action = None;
        let mut fields: Vec<(&str, String)> = vec![];
        let mut default_ref = self.branch_filter.clone();
        if default_ref.starts_with("refs/heads/") {
            default_ref = default_ref[11..].to_string()
        }
        match id {
            "undo-local" => {
                self.preview_undo(cx);
                return;
            }
            "organize" => {
                self.begin_history_edit(cx);
                return;
            }
            "criteria" => {
                let f = &self.nav.criteria;
                prompt="按提交说明、作者、路径和本地提交日期共同筛选。条件可留空，日期格式为 YYYY-MM-DD。".into();
                fields = vec![
                    (
                        "提交说明",
                        if self.scope == history::SearchScope::Message {
                            self.query.read(cx).value().to_string()
                        } else {
                            String::new()
                        },
                    ),
                    ("作者或邮箱", f.author.clone()),
                    ("仓库内的文件或目录", f.path.clone()),
                    ("开始日期（含）", f.since.clone()),
                    ("结束日期（含）", f.until.clone()),
                ];
            }
            "jump" => {
                prompt =
                    "输入完整或至少 4 位的唯一提交 SHA。列表外的提交会展开其祖先，可返回原列表。"
                        .into();
                fields.push(("提交 SHA", String::new()));
            }
            "rename" => {
                let b = self.status.branch.clone();
                self.rename(&b, w, cx);
                return;
            }
            "copy-path" => {
                if let Some(f) = &self.selected {
                    cx.write_to_clipboard(ClipboardItem::new_string(f.path.clone()));
                    self.info("已复制文件路径")
                } else {
                    self.fail("请先选择文件")
                }
                return;
            }
            "blame" => {
                if self.selected.is_some() {
                    self.show_blame(cx)
                } else {
                    self.fail("请先选择已提交的文件")
                }
                return;
            }
            "discard" => {
                if self.page == Page::Files && self.browser.pending {
                    self.info("正在整理文件，请稍后再试");
                    return;
                }
                if self.page != Page::Files {
                    self.trigger("commit", w, cx);
                    self.info("请检查未暂存文件的差异，再点击「丢弃」。");
                    return;
                }
                if let Some(f) = self.selected.clone()
                    && self.blame.is_none()
                {
                    self.discard(f, self.raw.clone(), None)
                } else {
                    self.fail("请先在文件状态中选择未暂存的文本修改。")
                }
                return;
            }
            "quit" => cx.quit(),
            "open" => {
                self.pick(None, w, cx);
                return;
            }
            "close" => {
                self.close_tab(&path, cx);
                return;
            }
            "create" | "clone" => {
                if id == "clone" {
                    fields.push(("远端 URL 或本地仓库路径", String::new()))
                }
                fields.push(("目标完整路径（新目录或空目录）", String::new()));
                prompt = "仅操作你信任的仓库。请选择空目录或填写完整路径。HTTPS 登录使用系统 Git 凭据服务，SSH 使用本机密钥。请勿在地址中输入密码或令牌。".into();
            }
            "explorer" => {
                if let Err(e) = native::reveal(&path) {
                    self.fail(e)
                }
                return;
            }
            "terminal" => {
                if let Err(e) = native::terminal(&path) {
                    self.fail(e)
                }
                return;
            }
            "settings" => return self.open_options(w, cx),
            "repo-user" | "global-user" => return self.open_identity(id, w, cx),
            "edit-current" | "diff-external" | "merge-external" => {
                if let Some(file) = self.selected.clone() {
                    self.request_external(id, file, cx);
                } else {
                    self.fail("请先选择文件")
                }
                return;
            }
            "about" => {
                prompt = format!(
                    "GitFlux  {}   ·   Rust / GPUI\nGit 桌面客户端\n\nGit 路径   {}",
                    env!("CARGO_PKG_VERSION"),
                    self.prefs.git.display()
                )
            }
            "commit" => {
                self.focus.focus(w, cx);
                self.enter_files(cx);
                return;
            }
            "refresh" => {
                // Re-read the effective identity after an external git config edit.
                self.epoch.author += 1;
                self.author_line = None;
                // Clear the previous error before retrying. Any failed read can
                // then report its own error without a later success hiding it.
                if self.error && self.repo.is_some() {
                    self.info("就绪");
                }
                self.refresh(true, cx);
                return;
            }
            "history" => {
                self.focus.focus(w, cx);
                self.history_for(
                    if self.history_view.current {
                        "HEAD".into()
                    } else {
                        String::new()
                    },
                    cx,
                );
                return;
            }
            "all" => {
                self.history_for(String::new(), cx);
                return;
            }
            "current" => {
                self.history_for("HEAD".into(), cx);
                return;
            }
            "search" => {
                self.find(cx);
                self.query.update(cx, |s, c| s.focus(w, c));
                return;
            }
            "copy" => {
                if let Some(entry) = &self.stash {
                    cx.write_to_clipboard(ClipboardItem::new_string(entry.oid.clone()));
                    self.info("已复制贮藏编号");
                } else if !rev.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(rev));
                    self.info("已复制提交编号")
                }
                return;
            }
            "stageall" => {
                self.batch_files(Side::Worktree, cx);
                return;
            }
            "unstageall" => {
                self.batch_files(Side::Index, cx);
                return;
            }
            "tag" | "branch" | "switch" | "merge" | "rebase" | "deletebranch" => {
                prompt = match id {
                    "tag" => "为当前提交 HEAD 创建轻量标签。",
                    "branch" => "从当前提交 HEAD 创建并切换到新分支。",
                    "switch" => "切换至指定本地分支，保留兼容的工作区改动。",
                    "merge" => "将指定分支合并到当前分支。",
                    "deletebranch" => "只删除已合并的本地分支。",
                    _ => "输入目标分支，下一步预览提交并确认变基。",
                }
                .into();
                fields.push((
                    if id == "tag" {
                        "标签名称"
                    } else {
                        "分支名称"
                    },
                    if matches!(id, "tag" | "branch") {
                        String::new()
                    } else {
                        default_ref
                    },
                ));
            }
            "stash" => {
                prompt = "保存本地改动及未跟踪文件，并清理工作区。".into();
                fields.push(("贮藏说明（可选）", String::new()))
            }
            "applystash" => {
                if self.refs.stashes.is_empty() {
                    self.fail("没有可应用的贮藏");
                    return;
                }
                self.confirm_stash(self.refs.stashes[0].clone(), "apply");
                return;
            }
            "remote" => {
                fields.push(("远端名称", "origin".into()));
                fields.push(("仓库 URL", String::new()));
                prompt = "添加远程仓库。请勿将凭据写入地址。".into()
            }
            "pick" | "revert" => {
                if rev.is_empty() || !matches!(self.page, Page::History | Page::Search) {
                    self.fail("请先在历史记录中选择提交");
                    return;
                }
                prompt = format!("确认对当前分支执行「{title}」？\n{rev}");
                action = Some(if id == "pick" {
                    Op::CherryPick(rev)
                } else {
                    Op::Revert(rev)
                });
            }
            "continue" | "abort" | "skip" => {
                let Some(op) = self.status.operation.clone() else {
                    self.fail("当前没有需要处理的操作");
                    return;
                };
                let name = refs::operation_name(&op);
                match id {
                    "skip" if op == "merge" => {
                        self.fail("合并不能跳过");
                        return;
                    }
                    "skip" => {
                        prompt =
                            format!("跳过本次{name}的当前提交？当前步骤的冲突解决进度将丢失。");
                        action = Some(Op::Skip(op));
                    }
                    "continue" if self.status.conflicts > 0 => {
                        self.fail("请先解决所有冲突");
                        return;
                    }
                    "continue" => {
                        prompt = format!("使用当前暂存区继续{name}？");
                        action = Some(Op::Continue(op));
                    }
                    _ => {
                        prompt = format!("中止{name}并撤回当前冲突解决进度？");
                        action = Some(Op::Abort(op));
                    }
                }
            }
            "verify-push" => {
                self.verify_push(cx);
                return;
            }
            "push" | "pull" | "push-lease" if !self.status.upstream.is_empty() => {
                let branch = self.status.branch.clone();
                let upstream = self.status.upstream.clone();
                self.request_sync(
                    if id == "pull" {
                        Request::Pull { branch, upstream }
                    } else {
                        Request::Push {
                            branch,
                            upstream,
                            lease: id == "push-lease",
                        }
                    },
                    cx,
                );
                return;
            }
            "pull" | "push-lease" => {
                self.fail("请先设置上游分支并获取远端");
                return;
            }
            "fetch" | "fetch-tags" | "remote-edit" | "remote-remove" | "push-tag" | "push" => {
                if self.refs.remote_names.is_empty() {
                    self.fail("请先添加远端");
                    return;
                }
                let name = remotes::preferred(&self.refs.remote_names, &self.status.upstream);
                fields.push(("远端名称", name));
                prompt = match id {
                    "push" => {
                        if !self.refs.branch_info.contains_key(&self.status.branch) {
                            self.fail("请先检出已提交的本地分支");
                            return;
                        }
                        fields.push(("目标分支", self.status.branch.clone()));
                        "首次推送并建立上游跟踪。请选择远端和目标分支。"
                    }
                    "push-tag" => {
                        let tag = self
                            .branch_filter
                            .strip_prefix("refs/tags/")
                            .unwrap_or_default();
                        fields.push(("本地标签名", tag.to_owned()));
                        "请选择远端并输入要推送的本地标签。"
                    }
                    "remote-edit" => {
                        fields.push(("新的仓库 URL 或本地路径", String::new()));
                        "请指定远端和新地址。确认时将显示原地址。请勿输入密码或令牌。"
                    }
                    "remote-remove" => "请选择要移除的远端。下一步核对地址及影响范围。",
                    "fetch-tags" => "获取选定远端的分支与全部标签。",
                    _ => "仅获取选定远端的分支。需要标签时请使用「获取分支与标签」。",
                }
                .into();
            }
            "modules" => return self.inspect_assets(git_model::Workflow::Submodules, cx),
            "lfs" => return self.inspect_assets(git_model::Workflow::Lfs, cx),
            _ => {
                let Some(panel) = self.commands.open_panel(id) else {
                    return;
                };
                self.active_panel = Some(panel);
            }
        }
        let inputs = fields
            .into_iter()
            .map(|(ph, val)| cx.new(|cx| InputState::new(w, cx).placeholder(ph).default_value(val)))
            .collect::<Vec<_>>();
        if let Some(first) = inputs.first() {
            first.update(cx, |s, c| s.focus(w, c))
        }
        self.form = Some(Form {
            id,
            title: title.into(),
            prompt,
            fields: inputs,
            action: action.map(FormAction::Git),
        });
    }
    fn pick(&mut self, input: Option<Entity<InputState>>, w: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                if input.is_some() {
                    "选择目录"
                } else {
                    "打开可信的 Git 仓库"
                }
                .into(),
            ),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(p) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |s, w, cx| {
                    if let Some(field) = input {
                        field.update(cx, |t, c| {
                            t.set_value(p.to_string_lossy().to_string(), w, c)
                        })
                    } else {
                        s.open(p, None, cx)
                    }
                });
            }
        })
        .detach();
    }
    pub(super) fn accept(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .form
            .as_ref()
            .is_some_and(|f| f.fields.iter().any(|field| field.read(cx).is_composing()))
        {
            return;
        }
        self.keys_state.confirm = false;
        self.active_panel = None;
        let Some(f) = self.form.take() else { return };
        self.focus.focus(w, cx);
        cx.notify();
        match f.id {
            "settings" => return self.save_options(f, cx),
            "ai-candidate" => return self.adopt_message(w, cx),
            "pull-keep" => return self.keep_backup(cx),
            "workflow" => return self.update_assets(cx),
            "external" => return self.launch_external(cx),
            _ => {}
        }
        let mut vals = f
            .fields
            .iter()
            .map(|field| field.read(cx).value().trim().to_owned());
        let v = vals.next().unwrap_or_default();
        let second = vals.next().unwrap_or_default();
        match f.id {
            "repo-user" | "global-user" => {
                return self.save_identity(
                    repo_session::Identity {
                        name: v,
                        email: second,
                    },
                    cx,
                );
            }
            "sync-confirm" => {
                self.submit_sync(cx);
                return;
            }
            "sync-verify" => {
                self.verify_push(cx);
                return;
            }
            "pull-rebase" => return self.integrate_pull(Integration::Rebase, w, cx),
            "sync-diverged" => {
                self.form = Some(f);
                return;
            }
            "fetch" | "fetch-tags" | "remote-edit" | "remote-remove" | "push-tag" | "push" => {
                if v.is_empty()
                    || (matches!(f.id, "push" | "remote-edit" | "push-tag") && second.is_empty())
                {
                    self.form = Some(Form {
                        prompt: "请填写远端名称及必要的目标信息。".into(),
                        ..f
                    });
                    return;
                }
                let request = match f.id {
                    "remote-edit" => Request::SetUrl {
                        remote: v,
                        url: second,
                    },
                    "remote-remove" => Request::Remove { remote: v },
                    "push-tag" => Request::PushTag {
                        remote: v,
                        tag: second,
                    },
                    "push" => Request::Publish {
                        remote: v,
                        branch: self.status.branch.clone(),
                        destination: second,
                    },
                    _ => Request::Fetch {
                        remote: v,
                        tags: f.id == "fetch-tags",
                    },
                };
                self.request_sync(request, cx);
                return;
            }
            _ => {}
        }
        if f.id == "criteria" {
            let criteria = history::Criteria {
                author: second,
                path: vals.next().unwrap_or_default().replace('\\', "/"),
                since: vals.next().unwrap_or_default(),
                until: vals.next().unwrap_or_default(),
            };
            if let Err(message) = criteria.validate() {
                self.form = Some(Form {
                    prompt: message.into(),
                    ..f
                });
                return;
            }
            self.scope = history::SearchScope::Message;
            self.query.update(cx, |q, c| q.set_value(v, w, c));
            self.nav.criteria = criteria;
            self.find(cx);
            return;
        }
        if f.id == "jump" {
            self.jump(&v, w, cx);
            return;
        }
        if f.id == "ignore-pattern" {
            if let Some(FormAction::Git(Op::IgnoreFile(path))) = &f.action {
                let rule = git_model::IgnoreRule::Pattern(v);
                if let Err(err) = rule.line(path) {
                    self.form = Some(Form {
                        prompt: format!("{err}\n当前文件 {path}"),
                        ..f
                    });
                } else {
                    self.review_ignore(path, rule)
                }
            }
            return;
        }
        if f.id == "name" {
            if v.is_empty() {
                self.fail("请输入名称");
                return;
            }
            let Some(FormAction::Git(action)) = f.action else {
                return;
            };
            let op = match action {
                Op::BranchAt { revision, .. } => Op::BranchAt { name: v, revision },
                Op::TagAt { revision, .. } => Op::TagAt { name: v, revision },
                Op::RenameBranch { from, .. } => Op::RenameBranch { from, to: v },
                Op::Track { remote_ref, .. } => Op::Track {
                    remote_ref,
                    local: v,
                },
                _ => return,
            };
            self.run(op, cx);
            return;
        }
        if let Some(FormAction::Worktree(plan)) = f.action {
            return self.execute_worktree(plan, cx);
        }
        if let Some(FormAction::Git(op)) = f.action {
            if matches!(op, Op::Rewrite { .. }) {
                self.organizer = None;
            }
            self.run(op, cx);
            return;
        }
        if v.is_empty() && !matches!(f.id, "about" | "stash") {
            self.fail("输入不能为空");
            return;
        }
        let act = match f.id {
            "create" => {
                self.open(v.into(), Some(String::new()), cx);
                return;
            }
            "clone" => {
                self.open(second.into(), Some(v), cx);
                return;
            }
            "branch" => Op::NewBranch(v),
            "tag" => Op::Tag(v),
            "switch" => Op::Switch(v),
            "deletebranch" => Op::DeleteBranch(v),
            "merge" => Op::Merge(v),
            "rebase" => {
                self.preview_rebase(v, cx);
                return;
            }
            "stash" => Op::Stash(v),
            "remote" => Op::AddRemote {
                name: v,
                url: second,
            },
            _ => return,
        };
        self.run(act, cx)
    }
    pub fn modal(&self, cx: &mut Context<Self>) -> Div {
        let form = self.form.as_ref().unwrap();
        if form.id == "settings" {
            return self.options_modal(form, cx);
        }
        let mut body = col()
            .max_h(relative(0.96))
            .w(px(504.))
            .gap(px(14.))
            .rounded(px(11.))
            .border_1()
            .border_color(rgb(palette().border))
            .bg(rgb(palette().surface))
            .shadow_lg()
            .p(px(22.))
            .child(
                row()
                    .gap(px(10.))
                    .flex_shrink_0()
                    .child(icon(
                        self.commands.get(form.id).map_or("info", |c| c.icon),
                        19.,
                        palette().link,
                    ))
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(ellipsis(form.title.clone())),
            )
            .child(divider())
            .child(
                div()
                    .text_color(rgb(palette().muted))
                    .id("modal-prompt")
                    .max_h(px(305.))
                    .overflow_y_scroll()
                    .child(if let Some(panel) = &self.active_panel {
                        panel.text(&extension_api::Snapshot {
                            branch: &self.status.branch,
                            loaded_commits: self.timeline.rows.len(),
                            staged: self.status.staged.len(),
                            unstaged: self.status.unstaged.len(),
                            branches: self.refs.branches.len(),
                            tags: self.refs.tags.len(),
                        })
                    } else {
                        form.prompt.clone()
                    }),
            );
        body = self.remote_options(body, cx);
        for (i, f) in form.fields.iter().enumerate() {
            let mut line = row().gap(px(7.)).child(flex().child(Input::new(f)));
            if matches!(form.id, "clone" | "create") && i + 1 == form.fields.len() {
                let field = f.clone();
                line =
                    line.child(button("dir", "浏览…", false).on_click(
                        cx.listener(move |s, _, w, cx| s.pick(Some(field.clone()), w, cx)),
                    ))
            }
            body = body.child(line);
        }
        let footer = row()
            .flex_shrink_0()
            .gap(px(8.))
            .justify_end()
            .when(form.id != "about", |r| {
                r.child(
                    button("cancel", "取消", false)
                        .when(
                            form.id == "sync-diverged" && self.keys_state.integration == Some(2),
                            |b| b.border_2().border_color(rgb(palette().text)),
                        )
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.cancel_sync_dialog();
                            s.form = None;
                            s.active_panel = None;
                            s.focus.focus(w, cx);
                            cx.notify()
                        })),
                )
            })
            .when(form.id == "sync-diverged", |r| {
                r.child(
                    button("merge-upstream", "合并", false)
                        .when(self.keys_state.integration == Some(0), |b| {
                            b.border_2().border_color(rgb(palette().text))
                        })
                        .on_click(
                            cx.listener(|s, _, w, cx| s.integrate_pull(Integration::Merge, w, cx)),
                        ),
                )
                .child(
                    button("rebase-upstream", "预览变基…", false)
                        .when(self.keys_state.integration == Some(1), |b| {
                            b.border_2().border_color(rgb(palette().text))
                        })
                        .on_click(cx.listener(|s, _, w, cx| s.preview_pull(w, cx))),
                )
            })
            .when(form.id != "sync-diverged", |r| {
                let label = match form.id {
                    "confirm" => match &form.action {
                        Some(FormAction::Git(Op::Undo(_))) => "确认撤销",
                        Some(FormAction::Worktree(plan)) => match plan.action() {
                            git_model::WorktreeAction::DeleteUntracked => "确认删除",
                            git_model::WorktreeAction::Discard => "确认丢弃",
                        },
                        _ => "确定",
                    },
                    "workflow" => "确认更新",
                    "ai-candidate" => "使用这份说明",
                    "pull-keep" => "保留为贮藏",
                    "external" => "启动工具",
                    "repo-user" => "保存到仓库",
                    "global-user" => "保存到全局",
                    "sync-verify" => "核实远端",
                    "pull-rebase" => "备份并变基",
                    "sync-confirm" => self
                        .sync
                        .plan
                        .as_ref()
                        .map_or("确认", |p| remotes::action_name(p.op())),
                    "ignore-pattern" | "rebase" | "push" | "fetch" | "fetch-tags"
                    | "remote-edit" | "remote-remove" | "push-tag" => "下一步",
                    _ => "确定",
                };
                r.child(
                    button("accept", label, true)
                        .when(self.keys_state.confirm, |b| {
                            b.border_2().border_color(rgb(palette().text))
                        })
                        .on_click(cx.listener(|s, _, w, cx| s.accept(w, cx))),
                )
            });
        row()
            .absolute()
            .inset_0()
            .top(px(layout::TITLE))
            .occlude()
            .justify_center()
            .bg(rgba(palette().scrim))
            .child(body.child(divider()).child(footer))
    }
    pub fn action_available(&self, id: &str) -> bool {
        let status = &self.status;
        match id {
            "edit-current" => self.selected.as_ref().is_some_and(|f| {
                status
                    .unmerged
                    .iter()
                    .find(|c| c.path == f.path)
                    .is_none_or(|c| c.editable())
            }),
            "merge-external" => self.selected.as_ref().is_some_and(|f| {
                f.code == 'U'
                    && status
                        .unmerged
                        .iter()
                        .any(|c| c.path == f.path && c.mergeable())
            }),
            "diff-external" => self.selected.as_ref().is_some_and(|f| f.code != 'U'),
            "verify-push" => self.sync.last_push.is_some(),
            "push-lease" => !status.upstream.is_empty() && status.head.is_some(),
            "undo-local" => self.can_undo(),
            "organize" => {
                status.operation.is_none()
                    && status.conflicts == 0
                    && status.behind == 0
                    && status.ahead >= 2
                    && !status.upstream.is_empty()
                    && self.refs.branch_info.contains_key(&status.branch)
            }
            "compare-pin" => self
                .nav
                .pinned
                .as_ref()
                .is_some_and(|base| self.timeline.selected().is_some_and(|c| c.id != *base)),
            "untrack" => !status.upstream.is_empty(),
            "skip" => matches!(
                status.operation.as_deref(),
                Some("cherry-pick" | "rebase" | "revert")
            ),
            "abort" => status.operation.is_some(),
            "continue" => status.operation.is_some() && status.conflicts == 0,
            _ => true,
        }
    }
    pub fn command_enabled(&self, id: &str) -> bool {
        !self.busy
            && self.action_available(id)
            && (self.repo.is_some() || !self.commands.get(id).is_some_and(|c| c.needs_repo))
    }
    pub fn command_link(
        &self,
        id: &'static str,
        view: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.command_link_with_hover(id, view, palette().tint, cx)
    }
    pub(super) fn command_link_with_hover(
        &self,
        id: &'static str,
        view: Stateful<Div>,
        hover: u32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !self.command_enabled(id) {
            return view.opacity(0.42);
        }
        view.cursor_pointer()
            .hover(move |v| v.bg(rgb(hover)))
            .on_click(cx.listener(move |s, _, w, cx| s.trigger(id, w, cx)))
    }
    pub fn keys(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if self.composing(w, cx) {
            return;
        }
        if self.form.as_ref().is_some_and(|f| f.id == "settings")
            && self.options.tab == ::settings::Page::Display
            && self.focus.is_focused(w)
            && k.modifiers == Modifiers::default()
            && matches!(k.key.as_str(), "left" | "right")
        {
            self.cycle_theme(k.key == "left", cx);
            cx.stop_propagation();
            return;
        }
        if self.overlay_key(e, w, cx) {
            cx.stop_propagation();
            return;
        }
        if k.key == "escape" && self.sync.task.is_some() {
            self.cancel_transfer(cx);
            return;
        }
        if k.key == "escape" {
            if self.reading
                && self.context.is_none()
                && self.form.is_none()
                && self.menu.is_none()
                && self.organizer.is_none()
            {
                self.cancel_history();
                self.nav.paused = true;
                self.info("历史读取已取消，可按 F5 重试");
            }
            self.cancel_theme_preview(cx);
            self.context = None;
            self.organizer = None;
            self.form = None;
            self.active_panel = None;
            self.menu = None;
            self.focus.focus(w, cx);
            cx.notify();
            return;
        }
        if self.form.is_none()
            && self.organizer.is_none()
            && !self.busy
            && self.focus.is_focused(w)
            && matches!(self.page, Page::History | Page::Search)
            && !k.modifiers.control
            && !k.modifiers.alt
            && matches!(
                k.key.as_str(),
                "down" | "up" | "pageup" | "pagedown" | "home" | "end"
            )
        {
            let step = ((self.history_height - layout::LOG_FILTERS - layout::LOG_COLUMNS)
                / navigation::HISTORY_ROW)
                .floor()
                .max(1.) as usize;
            let i = self.timeline.selected.unwrap_or(0);
            let end = self.timeline.rows.len().saturating_sub(1);
            let next = match k.key.as_str() {
                "home" => 0,
                "end" => end,
                "pageup" => i.saturating_sub(step),
                "pagedown" => (i + step).min(end),
                "down" => (i + 1).min(end),
                _ => i.saturating_sub(1),
            };
            if next != i {
                self.timeline_scroll
                    .scroll_to_item(next + self.uncommitted_row(), ScrollStrategy::Nearest);
                self.select_commit(next, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.form.is_none()
            && self.organizer.is_none()
            && !self.busy
            && self.focus.is_focused(w)
            && self.list_key(e, w, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.form.is_some() || self.organizer.is_some() || self.busy || e.is_held {
            return;
        }
        let m = k.modifiers;
        if m.alt
            && !m.control
            && !m.shift
            && let Some(menu) = views::menu_key(&k.key)
        {
            self.menu = if self.menu == Some(menu) {
                None
            } else {
                Some(menu)
            };
            self.context = None;
            self.keys_state.clear_menu();
            self.focus.focus(w, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if m.control && k.key == "tab" && !self.prefs.tabs.is_empty() {
            let tabs = &self.prefs.tabs;
            let current = tabs
                .iter()
                .position(|p| Some(p) == self.prefs.last.as_ref());
            let i = if m.shift {
                (current.unwrap_or(0) + tabs.len() - 1) % tabs.len()
            } else {
                current.map_or(0, |i| (i + 1) % tabs.len())
            };
            if Some(i) != current {
                self.open(tabs[i].clone(), None, cx);
            }
            cx.stop_propagation();
            return;
        }
        if !m.control && !m.alt && !k.key.starts_with('f') {
            return;
        }
        let key = format!(
            "{}{}{}{}",
            if m.control { "ctrl-" } else { "" },
            if m.alt { "alt-" } else { "" },
            if m.shift { "shift-" } else { "" },
            k.key
        );
        if let Some(cmd) = self.commands.for_key(&key) {
            self.trigger(cmd, w, cx);
            cx.stop_propagation();
        }
    }
}

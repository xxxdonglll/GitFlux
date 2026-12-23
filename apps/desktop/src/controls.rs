use super::*;
use git_model::{Integration, SyncRequest as Request};

pub(super) fn status_allows(status: &Status, id: &str) -> bool {
    match id {
        "push-lease" => !status.upstream.is_empty() && status.head.is_some(),
        "skip" => matches!(
            status.operation.as_deref(),
            Some("cherry-pick" | "rebase" | "revert")
        ),
        "abort" => status.operation.is_some(),
        "continue" => status.operation.is_some() && status.conflicts == 0,
        _ => true,
    }
}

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
        let title = self
            .commands
            .get(id)
            .map_or("GitFlux", |c| i18n::localize(c.label));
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
                prompt = i18n::ui().filter_by_message_author_path_and_local.into();
                fields = vec![
                    (
                        i18n::ui().commit_message,
                        if self.scope == history::SearchScope::Message {
                            self.query.read(cx).value().to_string()
                        } else {
                            String::new()
                        },
                    ),
                    (i18n::ui().author_or_email, f.author.clone()),
                    (i18n::ui().file_or_folder_in_repository, f.path.clone()),
                    (i18n::ui().start_date_inclusive, f.since.clone()),
                    (i18n::ui().end_date_inclusive, f.until.clone()),
                ];
            }
            "jump" => {
                if self.page != Page::History {
                    self.trigger("history", w, cx);
                }
                self.jump_input.update(cx, |input, cx| input.focus(w, cx));
                return;
            }
            "rename" => {
                let b = self.status.branch.clone();
                self.rename(&b, w, cx);
                return;
            }
            "copy-path" => {
                if let Some(f) = &self.selected {
                    cx.write_to_clipboard(ClipboardItem::new_string(f.path.clone()));
                    self.info(i18n::ui().file_path_copied)
                } else {
                    self.fail(i18n::ui().select_a_file_first)
                }
                return;
            }
            "blame" => {
                if self.selected.is_some() {
                    self.show_blame(cx)
                } else {
                    self.fail(i18n::ui().select_a_committed_file)
                }
                return;
            }
            "discard" => {
                if self.page == Page::Files && self.browser.pending {
                    self.info(i18n::ui().preparing_files_try_again_shortly);
                    return;
                }
                if self.page != Page::Files {
                    self.trigger("commit", w, cx);
                    self.info(i18n::ui().review_diff_before_discard);
                    return;
                }
                if let Some(f) = self.selected.clone()
                    && self.blame.is_none()
                {
                    self.discard(f, self.raw.clone(), None)
                } else {
                    self.fail(i18n::ui().select_an_unstaged_text_change_in_file)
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
                    fields.push((
                        i18n::ui().remote_url_or_local_repository_path,
                        String::new(),
                    ))
                }
                fields.push((i18n::ui().full_path_to_a_new_or_empty, String::new()));
                prompt = i18n::ui().clone_trust_notice.into();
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
                    self.fail(i18n::ui().select_a_file_first)
                }
                return;
            }
            "about" => {
                prompt = i18n::fmt!(
                    gitflux_rust_gpui_git_desktop_client,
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
                    self.info(i18n::ui().ready);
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
                    self.info(i18n::ui().stash_id_copied);
                } else if !rev.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(rev));
                    self.info(i18n::ui().commit_id_copied)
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
                    "tag" => i18n::ui().create_a_lightweight_tag_at_head,
                    "branch" => i18n::ui().new_branch_hint,
                    "switch" => i18n::ui().switch_to_a_local_branch_and_keep,
                    "merge" => i18n::ui().merge_branch_hint,
                    "deletebranch" => i18n::ui().delete_only_a_merged_local_branch,
                    _ => i18n::ui().rebase_target_hint,
                }
                .into();
                fields.push((
                    if id == "tag" {
                        i18n::ui().tag_name
                    } else {
                        i18n::ui().branch_name
                    },
                    if matches!(id, "tag" | "branch") {
                        String::new()
                    } else {
                        default_ref
                    },
                ));
            }
            "stash" => {
                prompt = i18n::ui().stash_scope_hint.into();
                fields.push((i18n::ui().stash_message_optional, String::new()))
            }
            "applystash" => {
                if self.refs.stashes.is_empty() {
                    self.fail(i18n::ui().no_stash_to_apply);
                    return;
                }
                self.confirm_stash(self.refs.stashes[0].clone(), "apply");
                return;
            }
            "remote" => {
                fields.push((i18n::ui().remote_name, "origin".into()));
                fields.push((i18n::ui().repository_url, String::new()));
                prompt = i18n::ui().add_remote_hint.into()
            }
            "pick" | "revert" => {
                if rev.is_empty() || !matches!(self.page, Page::History | Page::Search) {
                    self.fail(i18n::ui().select_a_commit_in_history_first);
                    return;
                }
                prompt = i18n::fmt!(run_on_the_current_branch, title, rev);
                action = Some(if id == "pick" {
                    Op::CherryPick(rev)
                } else {
                    Op::Revert(rev)
                });
            }
            "continue" | "abort" | "skip" => {
                let Some(op) = self.status.operation.clone() else {
                    self.fail(i18n::ui().no_operation_in_progress);
                    return;
                };
                let name = refs::operation_name(&op);
                match id {
                    "skip" if op == "merge" => {
                        self.fail(i18n::ui().cannot_skip_a_merge);
                        return;
                    }
                    "skip" => {
                        prompt = i18n::fmt!(skip_commit_warning, name);
                        action = Some(Op::Skip(op));
                    }
                    "continue" if self.status.conflicts > 0 => {
                        self.fail(i18n::ui().resolve_all_conflicts_first);
                        return;
                    }
                    "continue" => {
                        if let Some(message) = self.ai.pending.clone() {
                            let editor = new_draft(w, cx);
                            editor.update(cx, |d, c| d.set_value(message.text().to_owned(), w, c));
                            editor.read(cx).focus_handle(cx).focus(w, cx);
                            self.keys_state.confirm = false;
                            self.form = Some(Form {
                                id: "review-resolution",
                                title: i18n::fmt!(continue_title, name),
                                prompt: i18n::ui().review_message_hint.into(),
                                fields: vec![],
                                action: Some(FormAction::Continue {
                                    expected: self.status.clone(),
                                    message,
                                    editor,
                                }),
                            });
                            return;
                        }
                        prompt = i18n::fmt!(continue_with_the_current_index, name);
                        action = Some(Op::Continue(op));
                    }
                    _ => {
                        prompt = i18n::fmt!(abort_operation_warning, name);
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
                    w,
                    cx,
                );
                return;
            }
            "pull" | "push-lease" => {
                self.fail(i18n::ui().set_an_upstream_and_fetch_first);
                return;
            }
            "fetch" | "fetch-tags" | "remote-edit" | "remote-remove" | "push-tag" | "push"
            | "git-credentials" => {
                if self.refs.remote_names.is_empty() {
                    self.fail(i18n::ui().add_a_remote_first);
                    return;
                }
                let name = remotes::preferred(&self.refs.remote_names, &self.status.upstream);
                if id == "git-credentials" && self.refs.remote_names.len() == 1 {
                    return self.open_credentials(name, w, cx);
                }
                fields.push((i18n::ui().remote_name, name));
                prompt = match id {
                    "git-credentials" => i18n::ui().git_credential_remote,
                    "push" => {
                        if !self.refs.branch_info.contains_key(&self.status.branch) {
                            self.fail(i18n::ui().check_out_a_local_branch_with_commits);
                            return;
                        }
                        fields.push((i18n::ui().target_branch, self.status.branch.clone()));
                        i18n::ui().push_for_the_first_time_and_set
                    }
                    "push-tag" => {
                        let tag = self
                            .branch_filter
                            .strip_prefix("refs/tags/")
                            .unwrap_or_default();
                        fields.push((i18n::ui().local_tag, tag.to_owned()));
                        i18n::ui().choose_a_remote_and_enter_a_local
                    }
                    "remote-edit" => {
                        fields.push((i18n::ui().new_repository_url_or_local_path, String::new()));
                        i18n::ui().enter_the_remote_and_new_url_review
                    }
                    "remote-remove" => i18n::ui().remove_remote_hint,
                    "fetch-tags" => i18n::ui().fetch_tags_hint,
                    _ => i18n::ui().fetch_only_branches_to_include_tags_choose,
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
            id: if id == "about" { "about-gitflux" } else { id },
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
                    i18n::ui().choose_folder
                } else {
                    i18n::ui().open_trusted_git_repository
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
            .is_some_and(|f| matches!(f.id, "ai-conflict" | "pull-recovery"))
        {
            return;
        }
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
            "git-credentials" => return self.accept_credentials(f, w, cx),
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
                self.submit_sync(w, cx);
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
                        prompt: i18n::ui().missing_remote_options.into(),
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
                self.request_sync(request, w, cx);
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
        if f.id == "ignore-pattern" {
            if let Some(FormAction::Git(Op::IgnoreFile(path))) = &f.action {
                let rule = git_model::IgnoreRule::Pattern(v);
                if let Err(err) = rule.line(path) {
                    self.form = Some(Form {
                        prompt: i18n::fmt!(current_file, err, path),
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
                self.fail(i18n::ui().enter_a_name);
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
        if let Some(FormAction::Continue {
            expected,
            message,
            editor,
        }) = &f.action
        {
            let text = editor.read(cx).value().to_string();
            if text.trim().is_empty() || editor.read(cx).is_composing() {
                self.form = Some(Form {
                    prompt: i18n::ui().finish_this_commit_message_first.into(),
                    ..f
                });
                return;
            }
            if let Some(op) = &expected.operation {
                self.run_with_message(
                    Op::Continue(op.clone()),
                    Some((expected.clone(), message.clone(), text)),
                    cx,
                );
            }
            return;
        }
        if let Some(FormAction::CleanupPreview(records)) = f.action {
            return self.clean_preview(records, true, cx);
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
        if v.is_empty() && !matches!(f.id, "about" | "about-gitflux" | "stash") {
            self.fail(i18n::ui().enter_a_value);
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
    pub fn modal(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let form = self.form.as_ref().unwrap();
        if form.id == "pull-recovery" {
            return self.recovery_modal(cx);
        }
        if form.id == "ai-conflict" {
            return self.conflict_modal(w, cx);
        }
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
                    })
                    .when(form.id == "ai-candidate", |d| {
                        d.child(self.candidate_report(cx))
                    }),
            );
        if let Some(FormAction::Continue { editor, .. }) = &form.action {
            body = body.child(Textarea::new(editor).h(px(150.)));
        }
        body = self.remote_options(body, cx);
        for (i, f) in form.fields.iter().enumerate() {
            let mut line = row()
                .gap(px(7.))
                .when(
                    matches!(form.action, Some(FormAction::Credentials(_))),
                    |line| {
                        let label = if i == 0 {
                            i18n::ui().git_credential_username
                        } else {
                            i18n::ui().git_credential_password
                        };
                        line.gap(px(10.)).child(
                            div()
                                .w(px(155.))
                                .text_color(rgb(palette().muted))
                                .child(label),
                        )
                    },
                )
                .child(flex().child(Input::new(f)));
            if matches!(form.id, "clone" | "create") && i + 1 == form.fields.len() {
                let field = f.clone();
                line =
                    line.child(button("dir", i18n::ui().browse, false).on_click(
                        cx.listener(move |s, _, w, cx| s.pick(Some(field.clone()), w, cx)),
                    ))
            }
            body = body.child(line);
        }
        let footer = row()
            .flex_shrink_0()
            .gap(px(8.))
            .justify_end()
            .when(form.id == "about-gitflux", |r| {
                r.child(Self::github_button(cx))
            })
            .when(!matches!(form.id, "about" | "about-gitflux"), |r| {
                r.child(
                    button("cancel", i18n::ui().cancel, false)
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
                    button("merge-upstream", i18n::ui().merge, false)
                        .when(self.keys_state.integration == Some(0), |b| {
                            b.border_2().border_color(rgb(palette().text))
                        })
                        .on_click(
                            cx.listener(|s, _, w, cx| s.integrate_pull(Integration::Merge, w, cx)),
                        ),
                )
                .child(
                    button("rebase-upstream", i18n::ui().preview_rebase, false)
                        .when(self.keys_state.integration == Some(1), |b| {
                            b.border_2().border_color(rgb(palette().text))
                        })
                        .on_click(cx.listener(|s, _, w, cx| s.preview_pull(w, cx))),
                )
            })
            .when(form.id != "sync-diverged", |r| {
                let label = match form.id {
                    "confirm" => match &form.action {
                        Some(FormAction::CleanupPreview(_)) => i18n::ui().agent_cleanup_retry,
                        Some(FormAction::Git(Op::Undo(_))) => i18n::ui().confirm_undo,
                        Some(FormAction::Git(Op::DeleteBackups { .. })) => {
                            i18n::ui().confirm_deletion
                        }
                        Some(FormAction::Worktree(plan)) => match plan.action() {
                            git_model::WorktreeAction::DeleteUntracked => {
                                i18n::ui().confirm_deletion
                            }
                            git_model::WorktreeAction::Discard => i18n::ui().confirm_discard,
                        },
                        _ => i18n::ui().ok,
                    },
                    "review-resolution" => i18n::ui().confirm_and_continue,
                    "workflow" => i18n::ui().confirm_update,
                    "ai-candidate" => i18n::ui().use_message,
                    "pull-keep" => i18n::ui().keep_stash_confirm,
                    "external" => i18n::ui().launch_tool,
                    "repo-user" => i18n::ui().save_to_repository,
                    "global-user" => i18n::ui().save_globally,
                    "git-credentials" => form.credential_button(),
                    "sync-verify" => i18n::ui().verify_remote,
                    "pull-rebase" => i18n::ui().back_up_and_rebase,
                    "sync-confirm" => self
                        .sync
                        .plan
                        .as_ref()
                        .map_or(i18n::ui().confirm, |(p, _)| remotes::action_name(p.op())),
                    "ignore-pattern" | "rebase" | "push" | "fetch" | "fetch-tags"
                    | "remote-edit" | "remote-remove" | "push-tag" => i18n::ui().next,
                    _ => i18n::ui().ok,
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
            "git-credentials" => !self.refs.remote_names.is_empty(),
            "verify-push" => self.sync.last_push.is_some(),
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
            _ => status_allows(status, id),
        }
    }
    // Index writes keep their execution lock, but do not dim unrelated controls.
    pub(super) fn global_busy(&self) -> bool {
        self.busy && !self.updating_index
    }
    pub fn command_enabled(&self, id: &str) -> bool {
        !self.global_busy()
            && self.action_available(id)
            && (self.repo.is_some() || !self.commands.get(id).is_some_and(|c| c.needs_repo))
    }
    pub fn command_link(
        &self,
        id: &'static str,
        view: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !self.command_enabled(id) {
            return view.opacity(0.42);
        }
        view.cursor_pointer()
            .hover(|v| v.bg(rgb(palette().tint)))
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
            if self.form.as_ref().is_some_and(|f| f.id == "pull-recovery") {
                self.close_recovery(w, cx);
                return;
            }
            if self.close_conflict(w, cx) {
                return;
            }
            if self.reading
                && self.context.is_none()
                && self.form.is_none()
                && self.menu.is_none()
                && self.organizer.is_none()
            {
                self.cancel_history();
                self.nav.paused = true;
                self.info(i18n::ui().history_loading_canceled_press_f5_to_retry);
            }
            self.cancel_settings_preview(w, cx);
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
            && let Some(menu) = self.menu_key(&k.key)
        {
            self.toggle_menu(menu);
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

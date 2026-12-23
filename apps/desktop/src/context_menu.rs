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
    Ai(assistant::Purpose),
    Commit(String),
    Submodules,
    Submodule(String, bool),
    Stash(git_model::StashEntry),
    Backup(String),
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
                .placeholder(i18n::ui().enter_a_name)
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
            i18n::ui().new_branch_from_backup,
            i18n::fmt!(create_a_recovery_branch_at_and_keep, target),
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
            i18n::ui().rename_branch,
            i18n::fmt!(rename_to, name),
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
            self.fail(i18n::ui().select_an_unstaged_tracked_file_with_text);
            return;
        }
        let part = hunk
            .map(|i| i18n::fmt!(unstaged_hunk, i + 1))
            .unwrap_or_else(|| i18n::ui().all_unstaged_changes.to_owned());
        self.ask(
            i18n::ui().discard_changes,
            i18n::fmt!(discard_warning, part, file.path),
            Op::Discard {
                file,
                original,
                hunk,
            },
        );
    }
    pub(super) fn context_entries(&self, p: &Popup) -> Vec<(&'static str, SharedString)> {
        let actions: &[(&'static str, &'static str)] = match &p.target {
            Target::Picker(_) => &[],
            Target::Ai(purpose) => return self.ai_choices(*purpose),
            Target::Repository(path) => &[
                ("home", i18n::ui().local_repositories_and_bookmarks),
                ("open", i18n::ui().add_repository),
                (
                    "bookmark",
                    if self.prefs.bookmarks.contains(path) {
                        i18n::ui().remove_bookmark
                    } else {
                        i18n::ui().bookmark_repository
                    },
                ),
                ("copy-dir", i18n::ui().copy_repository_path),
                ("close", i18n::ui().close_repository),
                ("only", i18n::ui().close_other_repositories),
                ("close-all", i18n::ui().close_all_repositories),
            ],
            Target::Filter => &workspace::Filter::ALL.map(|v| ("filter", v.label())),
            Target::Submodules => &[
                ("modules-refresh", i18n::ui().refresh),
                ("modules-all", i18n::ui().module_update_all),
            ],
            Target::Submodule(_, initialized) => &[
                ("module-open", i18n::ui().module_open),
                (
                    "module-update",
                    if *initialized {
                        i18n::ui().module_update_one
                    } else {
                        i18n::ui().module_init
                    },
                ),
                ("modules-refresh", i18n::ui().refresh),
                ("modules-all", i18n::ui().module_update_all),
            ],
            Target::Backup(_) => &[
                ("delete-backup", i18n::ui().delete_history_backup),
                ("clear-backups", i18n::ui().clear_history_backups),
            ],
            Target::Stash(_) => &[
                ("view", i18n::ui().view_stash),
                ("apply", i18n::ui().apply_stash),
                ("pop", i18n::ui().pop_stash),
                ("drop", i18n::ui().drop_stash),
            ],
            Target::Commit(_) => &[
                ("sha", i18n::ui().copy_sha),
                ("subject", i18n::ui().copy_commit_message),
                ("pin", i18n::ui().set_comparison_base),
                ("compare-pin", i18n::ui().compare_with_base),
                ("at", i18n::ui().new_branch),
                ("tag", i18n::ui().tag),
                ("pick", i18n::ui().cherry_pick),
                ("revert", i18n::ui().revert_commit),
            ],
            Target::Branch(branch) if branch == &self.status.branch => &[
                ("about-branch", i18n::ui().branch_details),
                ("name", i18n::ui().copy_branch_name),
                ("rename", i18n::ui().rename),
                ("undo-local", i18n::ui().undo_last_unpushed_commit),
                ("organize", i18n::ui().organize_local_commits),
                ("untrack", i18n::ui().unset_upstream),
            ],
            Target::Branch(_) => &[
                ("about-branch", i18n::ui().branch_details),
                ("checkout", i18n::ui().check_out),
                ("merge", i18n::ui().merge_into_current_branch),
                ("rebase", i18n::ui().rebase_current_branch_here),
                ("rename", i18n::ui().rename),
                ("name", i18n::ui().copy_branch_name),
                ("delete", i18n::ui().delete_merged_branch),
            ],
            Target::Tag(_) => &[
                ("name", i18n::ui().copy_tag_name),
                ("branch-tag", i18n::ui().create_branch_from_tag),
                ("delete-tag", i18n::ui().delete_local_tag),
            ],
            Target::Remote(_) => &[
                ("track", i18n::ui().check_out_and_track_remote_branch),
                ("upstream", i18n::ui().set_as_upstream),
                ("name", i18n::ui().copy_branch_name),
            ],
            Target::File(f) if f.code == 'U' => &[
                ("ours", i18n::ui().use_stage_2),
                ("theirs", i18n::ui().use_stage_3),
                ("edit", i18n::ui().open_in_external_editor),
                ("mark", i18n::ui().mark_as_resolved),
            ],
            Target::Folder(_) => &[
                ("batch", i18n::ui().stage_matching_files_in_folder),
                ("unbatch", i18n::ui().unstage_matching_files_in_folder),
                ("ignore-tree", i18n::ui().ignore_folder),
                ("path", i18n::ui().copy_folder_path),
            ],
            Target::File(f) if f.side == Side::Index => &[
                ("unstage", i18n::ui().unstage_file),
                ("history", i18n::ui().show_history_for_selection),
            ],
            Target::File(f) if f.side == Side::Commit => &[
                ("history", i18n::ui().show_history_for_selection),
                ("blame", i18n::ui().blame_selected_file),
            ],
            Target::File(f) if f.code == '?' => &[
                ("stage", i18n::ui().stage_file),
                ("ignore", i18n::ui().ignore_file),
                ("ignore-dir", i18n::ui().ignore_containing_folder),
                ("ignore-ext", i18n::ui().ignore_extension),
                ("ignore-glob", i18n::ui().ignore_filename_pattern),
            ],
            Target::File(_) => &[
                ("stage", i18n::ui().stage_file),
                ("history", i18n::ui().show_history_for_selection),
                ("blame", i18n::ui().blame_selected_file),
            ],
            Target::Hunk(..) => &[("discard", i18n::ui().discard_hunk)],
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
            (Target::Backup(id), _) => self.refs.backups.contains(id),
            (Target::Submodule(_, initialized), "module-open") => *initialized,
            (Target::Submodule(path, _), "module-update") => self.modules.can_update(path),
            (Target::Submodules | Target::Submodule(..), "modules-all") => {
                self.modules.can_update_all()
            }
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
        let ai_menu = matches!(p.target, Target::Ai(_));
        let width = px(if ai_menu {
            136.
        } else {
            i18n::ui().context_width
        });
        let size = w.viewport_size();
        let mut menu = col()
            .id("context-menu")
            .absolute()
            .occlude()
            .left(p.pos.x.min(size.width - width - px(2.)).max(px(0.)))
            .top(
                p.pos
                    .y
                    .min(size.height - px(actions.len() as f32 * 30. + 14.))
                    .max(px(0.)),
            )
            .w(width)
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
            let checked = match p.target {
                Target::Filter => self.browser.view.filter.label() == label.as_ref(),
                Target::Ai(purpose) => self
                    .ai_service(purpose)
                    .is_some_and(|s| s.label() == label.as_ref()),
                _ => false,
            };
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
                    .when(ai_menu && checked, |r| {
                        r.child(flex()).child(icon("check", 14., palette().link))
                    })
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
                s.fail(i18n::ui().file_list_changed_select_again);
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
            (Target::Ai(purpose), _) => s.select_ai(*purpose, i),
            (Target::Filter, _) => {
                s.browser.view.filter = workspace::Filter::ALL[i];
                s.change_view(cx);
            }
            (Target::Submodules | Target::Submodule(..), "modules-refresh") => {
                s.refresh_submodules(cx)
            }
            (Target::Submodules | Target::Submodule(..), "modules-all") => {
                s.inspect_assets(git_model::Workflow::Submodules, cx)
            }
            (Target::Submodule(path, _), "module-open") => s.open_submodule(path.clone(), cx),
            (Target::Submodule(path, _), "module-update") => s.inspect_submodule(path.clone(), cx),
            (Target::Backup(id), "delete-backup") => s.confirm_delete_backup(id.clone(), cx),
            (Target::Backup(_), "clear-backups") => s.confirm_clear_backups(),
            (Target::Stash(entry), "view") => s.view_stash(entry.clone(), cx),
            (Target::Stash(entry), action) => s.confirm_stash(entry.clone(), action),
            (Target::Commit(oid), "sha") => {
                cx.write_to_clipboard(ClipboardItem::new_string(oid.clone()))
            }
            (Target::Commit(oid), "pin") => {
                s.nav.pinned = Some(oid.clone());
                s.info(i18n::fmt!(compare_base_selected, &oid[..8]));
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
                i18n::ui().branch_dialog,
                i18n::fmt!(create_a_branch_at_without_switching, &oid[..8]),
                "",
                Op::BranchAt {
                    name: String::new(),
                    revision: oid.clone(),
                },
                w,
                cx,
            ),
            (Target::Commit(oid), "tag") => s.name_form(
                i18n::ui().tag_dialog,
                i18n::fmt!(create_a_lightweight_tag_at, &oid[..8]),
                "",
                Op::TagAt {
                    name: String::new(),
                    revision: oid.clone(),
                },
                w,
                cx,
            ),
            (Target::Commit(oid), "pick") => s.ask(
                i18n::ui().cherry_pick,
                i18n::fmt!(apply_commit_to_this_branch, oid),
                Op::CherryPick(oid.clone()),
            ),
            (Target::Commit(oid), "revert") => s.ask(
                i18n::ui().revert_title,
                i18n::fmt!(create_a_commit_to_revert, oid),
                Op::Revert(oid.clone()),
            ),
            (Target::File(f), key @ ("edit" | "mark" | "ours" | "theirs")) => {
                s.conflict_action(&f.path, key, cx)
            }
            (Target::Tag(b), "branch-tag") => {
                if let Some(id) = s.refs.tag_targets.get(b).cloned() {
                    s.name_form(
                        i18n::ui().branch_from_tag_title,
                        i18n::fmt!(create_a_branch_from_tag, b),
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
                        i18n::ui().delete_tag_title,
                        i18n::fmt!(delete_local_tag_remote_tags_will_be, b),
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
                            i18n::ui().none.to_string()
                        } else {
                            v.to_owned()
                        }
                    };
                    s.form = Some(Form {
                        id: "about",
                        title: b.clone(),
                        prompt: i18n::fmt!(
                            commit_upstream_worktree,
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
                    s.fail(i18n::ui().branch_changed_or_has_no_upstream)
                } else {
                    s.ask(
                        i18n::ui().unset_upstream_title,
                        i18n::fmt!(stop_tracking_from_both_branches_will_be, b, expected),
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
                    s.fail(i18n::ui().choose_a_local_branch_and_a_remote)
                } else {
                    s.ask(
                        i18n::ui().set_upstream,
                        i18n::fmt!(set_as_upstream_for_this_changes_pull, branch, remote),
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
            (Target::Branch(b), "checkout") => s.ask(
                i18n::ui().checkout_title,
                i18n::fmt!(switch_to, b),
                Op::Switch(b.clone()),
            ),
            (Target::Branch(b), "merge") => s.ask(
                i18n::ui().merge,
                i18n::fmt!(merge_into, b, s.status.branch),
                Op::Merge(b.clone()),
            ),
            (Target::Branch(b), "rebase") => s.preview_rebase(format!("refs/heads/{b}"), cx),
            (Target::Branch(b), "rename") => s.rename(b, w, cx),
            (Target::Branch(b), "delete") => s.ask(
                i18n::ui().delete_branch,
                i18n::fmt!(delete_merged_local_branch, b),
                Op::DeleteBranch(b.clone()),
            ),
            (Target::Remote(b), "track") => s.name_form(
                i18n::ui().check_out_remote_branch,
                i18n::fmt!(enter_a_local_branch_name_to_track, b),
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
                    s.fail(i18n::ui().no_untracked_in_folder);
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
                    s.fail(i18n::ui().file_or_selection_changed_select_again);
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

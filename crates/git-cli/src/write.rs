use super::{Cancel, Git, validate_ref, validate_url};
use anyhow::{Context, Result, bail, ensure};
use git_model::{Action, Change, Side};

/// Preserve the original bytes and context. Display-only transformations must not reach this API.
pub fn hunk_patch(source: &str, indices: &[usize]) -> Result<String> {
    let mut hunks = source
        .match_indices("\n@@ ")
        .map(|(pos, _)| pos + 1)
        .collect::<Vec<_>>();
    ensure!(
        !indices.is_empty() && indices.iter().all(|i| *i < hunks.len()),
        i18n::ui().select_a_valid_hunk
    );
    let header = &source[..hunks[0]];
    ensure!(
        !header.lines().any(|l| [
            "old mode ",
            "deleted file ",
            "new file ",
            "rename ",
            "copy "
        ]
        .iter()
        .any(|p| l.starts_with(p))),
        i18n::ui().stage_whole_file
    );
    let mut out = header.to_owned();
    hunks.push(source.len());
    for (i, range) in hunks.windows(2).enumerate() {
        if indices.contains(&i) {
            out.push_str(&source[range[0]..range[1]])
        }
    }
    Ok(out)
}

impl Git {
    pub fn file_diff(&self, file: &Change, revision: &str, token: &Cancel) -> Result<String> {
        self.diff_from(file, None, revision, token)
    }
    pub fn diff_from(
        &self,
        file: &Change,
        base: Option<&str>,
        revision: &str,
        token: &Cancel,
    ) -> Result<String> {
        // A large working file can trigger expensive LFS filters or an
        // unbounded no-index diff. Summarize it before starting Git.
        if file.side == Side::Worktree
            && file.code != 'D'
            && let Ok(meta) = self.dir().join(&file.path).symlink_metadata()
            && meta.is_file()
            && meta.len() > crate::limits::TEXT_PREVIEW as u64
        {
            let ext = std::path::Path::new(&file.path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or(i18n::ui().no_extension);
            return Ok(i18n::fmt!(large_file_summary, ext, meta.len()));
        }
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            if file.old_path.is_some() && file.code == 'R' {
                "--find-renames"
            } else {
                "--no-renames"
            },
            "--no-relative",
            "--full-index",
            "--unified=3",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ];
        match file.side {
            Side::Commit => {
                ensure!(
                    revision.len() >= 7 && revision.bytes().all(|c| c.is_ascii_hexdigit()),
                    i18n::ui().invalid_commit
                );
                if let Some(before) = base {
                    ensure!(
                        matches!(before.len(), 40 | 64)
                            && before.bytes().all(|b| b.is_ascii_hexdigit()),
                        i18n::ui().invalid_comparison_commit
                    );
                    args.extend([before, revision]);
                } else {
                    args[0] = "show";
                    args.extend([
                        "--format=",
                        "--diff-merges=first-parent",
                        "--root",
                        revision,
                    ]);
                }
            }
            Side::Index => args.push("--cached"),
            Side::Worktree if file.code == '?' => {
                let path = self.dir().join(&file.path);
                let meta = path.symlink_metadata()?;
                if !meta.is_file() || meta.len() > crate::limits::TEXT_PREVIEW as u64 {
                    return Ok(i18n::fmt!(cannot_preview_file_bytes, meta.len()));
                }
                args.extend(["--no-index", "--", "/dev/null", &file.path]);
            }
            Side::Worktree if file.code == 'U' => args.push("--ours"),
            Side::Worktree => {}
        }
        if !args.contains(&"--no-index") {
            args.extend(["--", &file.path]);
            if file.code == 'R'
                && let Some(old) = &file.old_path
            {
                args.push(old);
            }
        }
        let data = self.query(&args, token, crate::limits::TEXT_PREVIEW)?;
        Ok(String::from_utf8(data)
            .unwrap_or_else(|_| i18n::ui().non_utf_8_file_use_an_external.into()))
    }
    /// Restore just the named paths from the index. As for staging, run() sets
    /// GIT_LITERAL_PATHSPECS and the NUL-separated input bypasses argv limits.
    pub fn restore_worktree(&self, files: &[Change]) -> Result<String> {
        ensure!(
            !files.is_empty()
                && files
                    .iter()
                    .all(|f| git_model::WorktreeAction::Discard.accepts(f)
                        && !f.path.is_empty()
                        && !f.path.contains('\0')),
            i18n::ui().select_unstaged_changes_in_a_tracked_file
        );
        let paths: Vec<_> = files
            .iter()
            .flat_map(|f| f.path.bytes().chain([0]))
            .collect();
        self.write(
            &[
                "restore",
                "--worktree",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            Some(&paths),
        )
    }
    fn paths(&self, files: &[Change], stage: bool) -> Result<String> {
        ensure!(!files.is_empty(), i18n::ui().no_file_selected);
        let mut input = Vec::new();
        for f in files {
            for path in std::iter::once(&f.path).chain(f.old_path.iter()) {
                ensure!(
                    !path.is_empty() && !path.contains('\0'),
                    i18n::ui().invalid_filename
                );
                input.extend_from_slice(path.as_bytes());
                input.push(0);
            }
        }
        let paths = ["--pathspec-from-file=-", "--pathspec-file-nul"];
        if stage {
            self.write(&["add", "-A", paths[0], paths[1]], Some(&input))
        } else {
            self.unstage_paths(&paths, Some(&input))
        }
    }
    fn unstage_paths(&self, paths: &[&str], input: Option<&[u8]>) -> Result<String> {
        // The post-write status already checks the worktree. Probe help once
        // per executable/session, before writing, so older Git needs no retry.
        let supported = self.reset_no_refresh.get_or_init(|| {
            self.command(true, "reset")
                .args(["reset", "-h"])
                .stdin(std::process::Stdio::null())
                .output()
                .is_ok_and(|help| {
                    [&help.stdout, &help.stderr].iter().any(|out| {
                        let text = String::from_utf8_lossy(out);
                        text.contains("--no-refresh") || text.contains("--[no-]refresh")
                    })
                })
        });
        let mut args = vec!["reset", "-q"];
        if *supported {
            args.push("--no-refresh");
        }
        args.extend_from_slice(paths);
        self.write(&args, input)
    }
    pub fn apply(&self, action: &Action) -> Result<String> {
        use Action::*;
        let pair = |op: &str, name: &str| {
            validate_ref(name)?;
            self.write(&[op, name], None)
        };
        match action {
            RenameBranch { from, to } => {
                validate_ref(from)?;
                validate_ref(to)?;
                self.write(&["branch", "-m", "--", from, to], None)
            }
            Track { remote_ref, local } => {
                validate_ref(remote_ref)?;
                validate_ref(local)?;
                let full = format!("refs/remotes/{remote_ref}");
                self.text(&["check-ref-format", &full])?;
                self.write(&["switch", "--track", "-c", local, &full], None)
            }
            BranchAt { name, revision } | TagAt { name, revision } => {
                validate_ref(name)?;
                ensure!(
                    matches!(revision.len(), 40 | 64)
                        && revision.bytes().all(|c| c.is_ascii_hexdigit()),
                    i18n::ui().invalid_commit
                );
                self.write(
                    &[
                        if matches!(action, BranchAt { .. }) {
                            "branch"
                        } else {
                            "tag"
                        },
                        "--",
                        name,
                        revision,
                    ],
                    None,
                )
            }
            Discard {
                file,
                original,
                hunk,
            } => {
                ensure!(
                    file.side == Side::Worktree && file.old_path.is_none() && file.code == 'M',
                    i18n::ui().invalid_discard_target
                );
                ensure!(
                    !original.is_empty()
                        && self.file_diff(file, "", &Cancel::default())? == **original,
                    i18n::ui().diff_changed_refresh_and_select_again
                );
                let selection = if let Some(i) = hunk {
                    vec![*i]
                } else {
                    (0..original.matches("\n@@ ").count()).collect()
                };
                let patch = hunk_patch(original, &selection)?;
                // Apply the confirmed hunks to the worktree only. The index remains unchanged.
                self.write(
                    &["apply", "--reverse", "--whitespace=nowarn", "-"],
                    Some(patch.as_bytes()),
                )
            }
            Stage(f) => self.paths(f, true),
            IgnoreFile(path) => self.ignore_file(path, &git_model::IgnoreRule::Exact),
            Ignore { path, rule } => self.ignore_file(path, rule),
            Unstage(f) => self.paths(f, false),
            StageAll => self.write(&["add", "-A", "--", "."], None),
            UnstageAll => self.unstage_paths(&["--", "."], None),
            Patch { file, original, .. } | Lines { file, original, .. } => {
                ensure!(
                    file.supports_content(),
                    i18n::ui().regular_text_changes_only
                );
                let actual = self.file_diff(file, "", &Cancel::default())?;
                ensure!(
                    actual == **original,
                    i18n::ui().diff_changed_refresh_and_select_again
                );
                let content = super::selection::content_patch(&actual, file)?;
                let patch = match action {
                    Patch { hunks, .. } => hunk_patch(&content, hunks)?,
                    Lines { start, end, .. } => super::selection::line_patch(
                        &content,
                        *start,
                        *end,
                        file.side == Side::Index,
                    )?,
                    _ => unreachable!(),
                };
                let mut args = vec!["apply", "--cached", "--whitespace=nowarn"];
                if file.side == Side::Index {
                    args.push("-R")
                }
                args.push("-");
                self.write(&args, Some(patch.as_bytes()))
            }
            Commit { message, amend, .. } => {
                ensure!(
                    !message.trim().is_empty(),
                    i18n::ui().enter_a_commit_message
                );
                let mut args = vec!["commit", "-F", "-"];
                if *amend {
                    args.push("--amend")
                }
                self.write(&args, Some(message.as_bytes()))
            }
            NewBranch(branch) => {
                validate_ref(branch)?;
                self.write(&["switch", "-c", branch], None)
            }
            Switch(b) => pair("switch", b),
            Tag(tag) => pair("tag", tag),
            DeleteBranch(b) => {
                validate_ref(b)?;
                self.text(&[
                    "merge-base",
                    "--is-ancestor",
                    &format!("refs/heads/{b}"),
                    "HEAD",
                ])
                .context(i18n::ui().unmerged_branch)?;
                self.write(&["branch", "-d", "--", b], None)
            }
            Merge(b) => {
                validate_ref(b)?;
                self.write(&["merge", "--no-edit", b], None)
            }
            Rebase(plan) => self.rebase(plan),
            CherryPick(r) => pair("cherry-pick", r),
            Revert(r) => {
                validate_ref(r)?;
                self.write(&["revert", "--no-edit", r], None)
            }
            SetUpstream { branch, remote_ref } => {
                validate_ref(branch)?;
                validate_ref(remote_ref)?;
                let full = format!("refs/remotes/{remote_ref}");
                self.text(&["check-ref-format", &full])?;
                self.write(
                    &["branch", &format!("--set-upstream-to={full}"), "--", branch],
                    None,
                )
            }
            UnsetUpstream { branch, expected } => {
                validate_ref(branch)?;
                let source = format!("refs/heads/{branch}");
                self.text(&["check-ref-format", &source])?;
                let actual = self.text(&["for-each-ref", "--format=%(upstream:short)", &source])?;
                ensure!(
                    !expected.is_empty() && actual.trim_end() == expected,
                    i18n::ui().tracking_target_changed
                );
                self.write(&["branch", "--unset-upstream", "--", branch], None)
            }
            DeleteTag { name, expected } => {
                validate_ref(name)?;
                let r = format!("refs/tags/{name}");
                self.text(&["check-ref-format", &r])?;
                ensure!(
                    matches!(expected.len(), 40 | 64)
                        && expected.bytes().all(|b| b.is_ascii_hexdigit()),
                    i18n::ui().invalid_tag_target
                );
                self.write(&["update-ref", "--no-deref", "-d", &r, expected], None)
            }
            DeleteBackups {
                repository,
                expected,
            } => {
                ensure!(repository == self.dir(), i18n::ui().history_backup_changed);
                self.delete_backups(expected)
            }
            Undo(plan) => self.undo(plan),
            Rewrite { plan, edit } => self.rewrite(plan, edit),
            Resolve {
                conflict, choice, ..
            } => self.resolve(conflict, *choice),
            Continue(op) | Abort(op) | Skip(op) => {
                ensure!(
                    !matches!(action, Skip(_)) || op != "merge",
                    i18n::ui().cannot_skip_a_merge
                );
                ensure!(
                    matches!(op.as_str(), "merge" | "rebase" | "cherry-pick" | "revert"),
                    i18n::ui().no_operation_to_resume
                );
                self.write(
                    &[
                        op,
                        if matches!(action, Abort(_)) {
                            "--abort"
                        } else if matches!(action, Skip(_)) {
                            "--skip"
                        } else {
                            "--continue"
                        },
                    ],
                    None,
                )
            }
            Stash(msg) => {
                let mut args = vec!["stash", "push", "-u"];
                if !msg.trim().is_empty() {
                    args.extend(["-m", msg]);
                }
                self.write(&args, None)
            }
            ApplyStash(entry) | PopStash(entry) | DropStash(entry) => {
                let selector = entry.selector();
                let check = || -> Result<()> {
                    let stale = i18n::ui().stash_changed;
                    let oid = self
                        .text(&["rev-parse", "--verify", &selector])
                        .context(stale)?;
                    ensure!(oid.trim() == entry.oid, "{stale}");
                    Ok(())
                };
                check()?;
                if !matches!(action, DropStash(_)) {
                    // Apply by immutable object ID. Never drop on conflicts or other failures.
                    let out = self
                        .write(&["stash", "apply", &entry.oid], None)
                        .context(i18n::ui().apply_stash_incomplete)?;
                    if matches!(action, ApplyStash(_)) {
                        return Ok(out);
                    }
                    check().context(i18n::ui().stash_changed_after_apply)?;
                }
                self.write(&["stash", "drop", &selector], None).context(
                    if matches!(action, PopStash(_)) {
                        i18n::ui().applied_but_removal_failed_do_not_reapply
                    } else {
                        i18n::ui().could_not_drop_stash
                    },
                )
            }
            Fetch | Pull { .. } | Push { .. } | Publish { .. } => {
                use git_model::SyncRequest as S;
                let task = super::Transfer::default();
                let requests = match action.clone() {
                    Fetch => self
                        .text(&["remote"])?
                        .lines()
                        .map(|r| S::Fetch {
                            remote: r.to_owned(),
                            tags: false,
                        })
                        .collect::<Vec<_>>(),
                    Pull { branch, upstream } => vec![S::Pull { branch, upstream }],
                    Push { branch, upstream } => vec![S::Push {
                        branch,
                        upstream,
                        lease: false,
                    }],
                    Publish {
                        branch,
                        remote,
                        destination,
                    } => vec![S::Publish {
                        branch,
                        remote,
                        destination,
                    }],
                    _ => unreachable!(),
                };
                let mut results = vec![];
                for request in requests {
                    match self.synchronize(&self.sync_plan(request)?, &task)? {
                        super::SyncOutcome::Complete(message) => results.push(message),
                        super::SyncOutcome::Diverged(_) => {
                            bail!(i18n::ui().branches_diverged_choose_merge_or_rebase)
                        }
                    }
                }
                Ok(results.join("\n"))
            }
            AddRemote { name, url } => {
                validate_ref(name)?;
                validate_url(url)?;
                self.write(&["remote", "add", name, url], None)
            }
            RemoveRemote(r) => {
                validate_ref(r)?;
                self.write(&["remote", "remove", r], None)
            }
            SubmoduleUpdate | LfsPull => {
                let kind = if matches!(action, SubmoduleUpdate) {
                    git_model::Workflow::Submodules
                } else {
                    git_model::Workflow::Lfs
                };
                let plan = self.workflow_plan(kind, &Cancel::default())?;
                self.update_workflow(&plan, &super::Transfer::default())
            }
        }
    }
    pub(super) fn check_branch(&self, expected: &str) -> Result<()> {
        validate_ref(expected)?;
        ensure!(
            self.text(&["symbolic-ref", "HEAD"])?.trim_end() == format!("refs/heads/{expected}"),
            i18n::ui().branch_changed_refresh_and_retry
        );
        Ok(())
    }
}

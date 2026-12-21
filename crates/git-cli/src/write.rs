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
        "请选择有效的改动区块"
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
        "文件模式变化或重命名请按文件操作"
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
            && meta.len() > 2 * 1024 * 1024
        {
            let ext = std::path::Path::new(&file.path)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("无扩展名");
            return Ok(format!(
                "大文件 · {ext} · {} 字节\n已跳过内容读取和文本差异，请按整个文件操作。",
                meta.len()
            ));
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
                    "无效提交"
                );
                if let Some(before) = base {
                    ensure!(
                        matches!(before.len(), 40 | 64)
                            && before.bytes().all(|b| b.is_ascii_hexdigit()),
                        "无效的对比提交"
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
                if !meta.is_file() || meta.len() > 2 * 1024 * 1024 {
                    return Ok(format!("无法预览此文件（{} 字节）", meta.len()));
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
        let data = self.query(&args, token, 2 * 1024 * 1024)?;
        Ok(
            String::from_utf8(data)
                .unwrap_or_else(|_| "非 UTF-8 文件，请使用外部工具查看。".into()),
        )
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
            "请选择已跟踪文件的未暂存改动"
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
        ensure!(!files.is_empty(), "未选择文件");
        let mut input = Vec::new();
        for f in files {
            for path in std::iter::once(&f.path).chain(f.old_path.iter()) {
                ensure!(!path.is_empty() && !path.contains('\0'), "文件名无效");
                input.extend_from_slice(path.as_bytes());
                input.push(0);
            }
        }
        let args = if stage {
            ["add", "-A", "--pathspec-from-file=-", "--pathspec-file-nul"]
        } else {
            [
                "reset",
                "-q",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ]
        };
        self.write(&args, Some(&input))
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
                    "无效提交"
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
                    "只能丢弃已跟踪文件的未暂存文本修改"
                );
                ensure!(
                    !original.is_empty()
                        && self.file_diff(file, "", &Cancel::default())? == **original,
                    "差异已经变化，请刷新后重新选择"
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
            UnstageAll => self.write(&["reset", "-q", "--", "."], None),
            Patch { file, original, .. } | Lines { file, original, .. } => {
                ensure!(file.supports_content(), "只支持普通文本修改");
                let actual = self.file_diff(file, "", &Cancel::default())?;
                ensure!(actual == **original, "差异已经变化，请刷新后重新选择");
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
                ensure!(!message.trim().is_empty(), "请输入提交说明");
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
                .context("无法确认该分支已合并到当前分支，已停止删除")?;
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
                    "跟踪目标已改变"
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
                    "标签目标无效"
                );
                self.write(&["update-ref", "--no-deref", "-d", &r, expected], None)
            }
            Undo(plan) => self.undo(plan),
            Rewrite { plan, edit } => self.rewrite(plan, edit),
            Resolve {
                conflict, choice, ..
            } => self.resolve(conflict, *choice),
            Continue(op) | Abort(op) | Skip(op) => {
                ensure!(!matches!(action, Skip(_)) || op != "merge", "合并不能跳过");
                ensure!(
                    matches!(op.as_str(), "merge" | "rebase" | "cherry-pick" | "revert"),
                    "没有可以恢复的操作"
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
                    let stale = "贮藏列表已变化，请刷新并重新选择";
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
                        .context("应用未完成，原贮藏已保留。请先检查工作区及冲突文件")?;
                    if matches!(action, ApplyStash(_)) {
                        return Ok(out);
                    }
                    check().context("已应用，贮藏列表已变化，已停止删除。请勿重复应用")?;
                }
                self.write(&["stash", "drop", &selector], None).context(
                    if matches!(action, PopStash(_)) {
                        "已应用，但删除失败。请勿重复应用"
                    } else {
                        "删除贮藏失败"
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
                        super::SyncOutcome::Diverged(_) => bail!("分支已分叉，请选择合并或变基"),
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
            "当前分支已变化，请刷新后重新操作"
        );
        Ok(())
    }
}

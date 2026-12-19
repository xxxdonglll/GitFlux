//! Rebuild only unpublished linear history. No checkout, reset, sequencer files or shell.
use super::{Cancel, Git};
use anyhow::{Context, Result, ensure};
use git_model::{HistoryEdit, LocalCommit, LocalHistory};

fn oid(s: &str) -> Result<&str> {
    ensure!(
        matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()),
        "无效的 Git 对象编号"
    );
    Ok(s)
}
impl Git {
    pub fn local_history(&self, branch: &str, head: &str, c: &Cancel) -> Result<LocalHistory> {
        oid(head)?;
        let read = |args: &[&str]| -> Result<String> {
            Ok(String::from_utf8(self.query(args, c, 1024 * 1024)?)?
                .trim_end()
                .to_string())
        };
        let current = read(&["symbolic-ref", "HEAD"])?;
        ensure!(
            current == format!("refs/heads/{branch}"),
            "当前分支已经改变"
        );
        let upstream = read(&[
            "rev-parse",
            "--symbolic-full-name",
            "--verify",
            "@{upstream}",
        ])
        .context("无法核对未推送范围，请先设置并抓取上游分支")?;
        ensure!(
            upstream.starts_with("refs/remotes/"),
            "请选择有远端跟踪分支的本地分支"
        );
        let upstream_tip = read(&["rev-parse", "--verify", &upstream])?;
        oid(&upstream_tip)?;
        // A commit present on ANY remote-tracking branch must never enter the editable suffix.
        let bytes = self.query(
            &[
                "log",
                "--no-decorate",
                "--no-show-signature",
                "--no-notes",
                "--format=%H%x00%P%x00%T%x00%an%x00%ae%x00%aI%x00%B",
                "-z",
                head,
                "--not",
                "--remotes",
                "--",
            ],
            c,
            8 * 1024 * 1024,
        )?;
        let mut fields = std::str::from_utf8(&bytes)?.split_terminator('\0');
        let mut commits = Vec::new();
        while let Some(id) = fields.next() {
            let parents = fields.next().context("缺失父节点")?;
            if parents.split_ascii_whitespace().count() != 1 {
                break;
            }
            let mut next = || fields.next().context("本地历史记录不完整");
            let tree = next()?;
            commits.push(LocalCommit {
                id: oid(id)?.into(),
                parent: oid(parents)?.into(),
                tree: oid(tree)?.into(),
                author: next()?.into(),
                email: next()?.into(),
                authored: next()?.into(),
                message: next()?.into(),
            });
        }
        ensure!(
            !commits.is_empty(),
            "没有可整理的未推送提交。合并节点、根提交和远端已有的提交不能改写"
        );
        ensure!(
            commits[0].id == head && commits.windows(2).all(|w| w[0].parent == w[1].id),
            "无法确认线性历史"
        );
        commits.reverse();
        Ok(LocalHistory {
            branch: branch.into(),
            upstream,
            upstream_tip,
            commits,
        })
    }

    fn arrange(&self, plan: &LocalHistory, groups: &[Vec<usize>]) -> Result<String> {
        let input = &plan.commits;
        let mut indices = groups.iter().flatten().copied().collect::<Vec<_>>();
        indices.sort_unstable();
        ensure!(
            groups.iter().all(|g| !g.is_empty()) && indices.into_iter().eq(0..input.len()),
            "每个提交必须且只能出现一次"
        );
        ensure!(
            !groups.iter().enumerate().all(|(i, g)| g.as_slice() == [i]),
            "提交顺序未改变"
        );
        let sign = self.text(&[
            "config",
            "--type=bool",
            "--default=false",
            "--get",
            "commit.gpgsign",
        ])?;
        let mut onto = input[0].parent.clone();
        let mut final_tree = String::new();
        let mut original_order = true;
        let mut position = 0;
        for group in groups {
            let author = &input[group[0]];
            if group.len() == 1 && author.parent == onto {
                position += 1;
                final_tree.clone_from(&author.tree);
                onto.clone_from(&author.id);
                continue;
            }
            let mut message = String::new();
            let group_parent = onto.clone();
            for (offset, &i) in group.iter().enumerate() {
                original_order &= position == i;
                position += 1;
                let commit = &input[i];
                let tree = if original_order || commit.parent == onto {
                    commit.tree.clone()
                } else {
                    let base = format!("--merge-base={}", commit.parent);
                    let result = self
                        .write(
                            &[
                                "merge-tree",
                                "--write-tree",
                                "--no-messages",
                                &base,
                                &onto,
                                &commit.id,
                            ],
                            None,
                        )
                        .with_context(|| {
                            format!(
                                "无法重放 {}「{}」。可能存在内容冲突，分支与工作区未改变",
                                &commit.id[..8],
                                commit.subject()
                            )
                        })?;
                    oid(result.trim())?.to_owned()
                };
                if !message.is_empty() {
                    message.push_str("\n\n");
                }
                message.push_str(commit.message.trim_end_matches('\n'));
                if offset + 1 < group.len() && original_order && group[offset + 1] == i + 1 {
                    continue;
                }
                let mut args = vec!["commit-tree", &tree, "-p"];
                // Groups have one parent regardless of the number of applied patches.
                args.push(&group_parent);
                if sign.trim() == "true" {
                    args.push("-S");
                }
                let mut body = message.clone();
                body.push('\n');
                let raw = self.run_with_env(
                    &args,
                    Some(body.as_bytes()),
                    None,
                    1024 * 1024,
                    &[
                        ("GIT_AUTHOR_NAME", &author.author),
                        ("GIT_AUTHOR_EMAIL", &author.email),
                        ("GIT_AUTHOR_DATE", &author.authored),
                    ],
                )?;
                onto = oid(std::str::from_utf8(&raw)?.trim())?.into();
                final_tree = tree;
            }
        }
        ensure!(
            final_tree == input.last().context("缺少提交")?.tree,
            "重排会改变最终文件内容，已停止。请调整顺序"
        );
        Ok(onto)
    }

    pub(super) fn rewrite(&self, plan: &LocalHistory, edit: &HistoryEdit) -> Result<String> {
        let old = oid(plan.tip().context("没有可操作的提交")?)?;
        let new = match edit {
            HistoryEdit::Undo => plan.commits.last().context("找不到父提交")?.parent.clone(),
            HistoryEdit::Arrange(groups) => self.arrange(plan, groups)?,
        };
        oid(&new)?;
        ensure!(old != new, "未产生新的提交历史");
        // Replaying many commits can take long enough for an external fetch.
        // Test the oldest affected commit. Its linear descendants cannot be on a
        // remote-tracking ref if the ancestor is absent.
        let first = match edit {
            HistoryEdit::Undo => old,
            HistoryEdit::Arrange(groups) => {
                let unchanged = groups
                    .iter()
                    .enumerate()
                    .take_while(|(i, g)| g.as_slice() == [*i])
                    .count();
                &plan.commits[unchanged].id
            }
        };
        ensure!(
            self.text(&[
                "for-each-ref",
                "--count=1",
                "--format=%(refname)",
                &format!("--contains={first}"),
                "refs/remotes"
            ])?
            .trim()
            .is_empty(),
            "所选提交已出现在远端跟踪分支中，请重新抓取并预览"
        );
        let target = format!("refs/heads/{}", plan.branch);
        let backup = plan.backup();
        // update-ref implicitly locks/logs HEAD when writing its referent.
        // Verifying HEAD again in the same transaction would be a duplicate update.
        ensure!(
            self.text(&["symbolic-ref", "HEAD"])?.trim_end() == target,
            "当前分支已改变，已停止"
        );
        let txn = format!(
            "start\nverify {} {}\nupdate {backup} {old}\nupdate {target} {new} {old}\nprepare\ncommit\n",
            plan.upstream, plan.upstream_tip
        );
        self.write(
            &[
                "update-ref",
                "--no-deref",
                "-m",
                "GitFlux local history",
                "--stdin",
            ],
            Some(txn.as_bytes()),
        )
        .context("未能更新分支，请检查 Git 版本及分支是否发生变化")?;
        Ok(format!(
            "{} 已更新至 {}。原提交 {}\n可在侧栏「历史备份」中恢复为新分支。备份 {backup}",
            plan.branch,
            &new[..8],
            old
        ))
    }
}

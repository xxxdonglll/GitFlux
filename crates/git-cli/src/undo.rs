//! Undo only the selected branch tip. No checkout, index write or history replay.
use super::{Cancel, Git};
use anyhow::{Context, Result, ensure};
use git_model::UndoPlan;

fn valid_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Git {
    /// Use all locally known remote branches, even if this branch has no upstream.
    pub fn unpublished(&self, head: &str, c: &Cancel) -> Result<bool> {
        ensure!(valid_id(head), "无效的提交编号");
        let found = self.run_with_env(
            &[
                "for-each-ref",
                "--count=1",
                "--format=%(objectname)",
                &format!("--contains={head}"),
                "refs/remotes",
            ],
            None,
            Some(c),
            1024,
            &[("GIT_NO_REPLACE_OBJECTS", "1")],
        )?;
        Ok(found.is_empty())
    }

    fn check_undo_operation(&self) -> Result<()> {
        for marker in [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-apply",
            "rebase-merge",
            "sequencer",
            "BISECT_START",
        ] {
            ensure!(
                !self.git_dir().join(marker).try_exists()?,
                "请先结束当前 Git 操作"
            );
        }
        Ok(())
    }

    pub fn plan_undo(&self, c: &Cancel) -> Result<UndoPlan> {
        // A dirty worktree is allowed. Inspect just the index for unresolved stages
        // rather than stat every tracked path and count the upstream divergence.
        self.check_undo_operation()?;
        ensure!(
            self.query(&["ls-files", "--unmerged", "-z"], c, 64 * 1024 * 1024)?
                .is_empty(),
            "请先处理全部冲突"
        );
        let current = self
            .query(
                &["symbolic-ref", "--quiet", "--no-recurse", "HEAD"],
                c,
                65536,
            )
            .context("请先检出本地分支")?;
        let reference = std::str::from_utf8(&current)?.trim_end();
        let branch = reference
            .strip_prefix("refs/heads/")
            .context("请先检出本地分支")?;
        let oid = self
            .query(&["rev-parse", "--verify", reference], c, 256)
            .context("当前分支没有提交")?;
        let head = std::str::from_utf8(&oid)?.trim();
        ensure!(valid_id(head), "无效的提交编号");

        // Read physical parents, not a revision walk's apparent roots at a shallow boundary.
        let raw = self.run_with_env(
            &["cat-file", "commit", head],
            None,
            Some(c),
            8 * 1024 * 1024,
            &[("GIT_NO_REPLACE_OBJECTS", "1")],
        )?;
        let end = raw
            .windows(2)
            .position(|w| w == b"\n\n")
            .context("提交记录不完整")?;
        let mut parents = Vec::new();
        let mut encoded = false;
        for line in raw[..end].split(|&b| b == b'\n') {
            if let Some(parent) = line.strip_prefix(b"parent ") {
                let id = std::str::from_utf8(parent)?;
                ensure!(valid_id(id) && id.len() == head.len(), "无效的父提交");
                parents.push(id.to_owned());
            }
            encoded |= line.starts_with(b"encoding ");
        }
        let shallow = self.common_dir().join("shallow");
        if shallow.try_exists()? {
            ensure!(
                !std::fs::read_to_string(shallow)?.lines().any(|s| s == head),
                "无法撤销浅克隆边界的提交，请先获取完整历史"
            );
        }
        let message = if encoded {
            String::from_utf8(self.run_with_env(
                &[
                    "show",
                    "--no-patch",
                    "--no-notes",
                    "--format=%B",
                    head,
                    "--",
                ],
                None,
                Some(c),
                8 * 1024 * 1024,
                &[("GIT_NO_REPLACE_OBJECTS", "1")],
            )?)?
        } else {
            std::str::from_utf8(&raw[end + 2..])?.to_owned()
        };
        ensure!(
            self.unpublished(head, c)?,
            "该提交已在远程跟踪分支中，不能撤销"
        );
        Ok(UndoPlan {
            branch: branch.to_owned(),
            head: head.to_owned(),
            parents,
            message: message.trim_end_matches(['\r', '\n']).to_owned(),
        })
    }

    pub(super) fn undo(&self, plan: &UndoPlan) -> Result<String> {
        let old = &plan.head;
        let branch = format!("refs/heads/{}", plan.branch);
        ensure!(
            self.plan_undo(&Cancel::default())? == *plan,
            "分支或提交已改变，请重新确认"
        );
        let backup = format!("refs/gitflux/undo/{old}");
        let existing = self.text(&["for-each-ref", "--format=%(objectname) %(symref)", &backup])?;
        let verb = if existing.is_empty() {
            "create"
        } else {
            ensure!(existing.trim_end() == old, "同名历史备份不一致，撤销已停止");
            "verify"
        };
        // Delete only the branch ref for an initial commit. HEAD stays symbolic,
        // so the next commit recreates the same branch with the existing index.
        let change = match plan.parents.first() {
            Some(parent) => format!("update {branch} {parent} {old}"),
            None => format!("delete {branch} {old}"),
        };
        let txn = format!("start\n{verb} {backup} {old}\n{change}\nprepare\ncommit\n");
        ensure!(
            self.text(&["symbolic-ref", "--quiet", "--no-recurse", "HEAD"])?
                .trim_end()
                == branch,
            "当前分支已改变，撤销已停止"
        );
        self.check_undo_operation()?;
        self.write(
            &["update-ref", "--no-deref", "-m", "GitFlux undo", "--stdin"],
            Some(txn.as_bytes()),
        )
        .context("无法备份原提交或分支已变化，撤销已停止")?;
        Ok(format!(
            "已撤销 {}，可从「历史备份」恢复原提交。",
            &old[..8]
        ))
    }
}

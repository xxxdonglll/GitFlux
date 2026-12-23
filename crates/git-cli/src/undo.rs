//! Undo only the selected branch tip. No checkout, index write or history replay.
use super::{Cancel, Git};
use anyhow::{Context, Result, ensure};
use git_model::UndoPlan;

fn valid_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// GitFlux names each direct backup ref after the full object ID it protects.
pub fn history_backup_id<'a>(name: &str, target: &'a str, symref: &str) -> Option<&'a str> {
    (symref.is_empty() && name.strip_prefix("refs/gitflux/undo/")? == target && valid_id(target))
        .then_some(target)
}

impl Git {
    pub(super) fn delete_backups(&self, expected: &[String]) -> Result<String> {
        let changed = i18n::ui().history_backup_changed;
        ensure!(!expected.is_empty(), changed);
        let refs = self.text(&[
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(symref)",
            "refs/gitflux/undo/",
        ])?;
        let mut direct: std::collections::HashSet<_> = refs
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\0');
                history_backup_id(fields.next()?, fields.next()?, fields.next()?)
            })
            .collect();
        // Recheck every old value under Git's ref locks. Never include new backups
        // created while the confirmation dialog was open.
        let mut txn = String::from("start\n");
        for id in expected {
            ensure!(direct.remove(id.as_str()), changed);
            txn += &format!("delete refs/gitflux/undo/{id} {id}\n");
        }
        txn += "prepare\ncommit\n";
        self.write(
            &["update-ref", "--no-deref", "--stdin"],
            Some(txn.as_bytes()),
        )
        .context(i18n::ui().history_backup_delete_failed)?;
        Ok(i18n::fmt!(history_backups_deleted, expected.len()))
    }

    /// Use all locally known remote branches, even if this branch has no upstream.
    pub fn unpublished(&self, head: &str, c: &Cancel) -> Result<bool> {
        ensure!(valid_id(head), i18n::ui().invalid_commit_id);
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
                i18n::ui().finish_the_current_git_operation_first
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
            i18n::ui().resolve_conflicts_before_undo
        );
        let current = self
            .query(
                &["symbolic-ref", "--quiet", "--no-recurse", "HEAD"],
                c,
                65536,
            )
            .context(i18n::ui().check_out_a_local_branch_first)?;
        let reference = std::str::from_utf8(&current)?.trim_end();
        let branch = reference
            .strip_prefix("refs/heads/")
            .context(i18n::ui().check_out_a_local_branch_first)?;
        let oid = self
            .query(&["rev-parse", "--verify", reference], c, 256)
            .context(i18n::ui().branch_has_no_commits)?;
        let head = std::str::from_utf8(&oid)?.trim();
        ensure!(valid_id(head), i18n::ui().invalid_commit_id);

        // Read physical parents, not a revision walk's apparent roots at a shallow boundary.
        let raw = self.run_with_env(
            &["cat-file", "commit", head],
            None,
            Some(c),
            crate::limits::COMMIT_BODY,
            &[("GIT_NO_REPLACE_OBJECTS", "1")],
        )?;
        let end = raw
            .windows(2)
            .position(|w| w == b"\n\n")
            .context(i18n::ui().incomplete_commit_record)?;
        let mut parents = Vec::new();
        let mut encoded = false;
        for line in raw[..end].split(|&b| b == b'\n') {
            if let Some(parent) = line.strip_prefix(b"parent ") {
                let id = std::str::from_utf8(parent)?;
                ensure!(
                    valid_id(id) && id.len() == head.len(),
                    i18n::ui().invalid_parent_commit
                );
                parents.push(id.to_owned());
            }
            encoded |= line.starts_with(b"encoding ");
        }
        let shallow = self.common_dir().join("shallow");
        if shallow.try_exists()? {
            ensure!(
                !std::fs::read_to_string(shallow)?.lines().any(|s| s == head),
                i18n::ui().undo_shallow_boundary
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
                crate::limits::COMMIT_BODY,
                &[("GIT_NO_REPLACE_OBJECTS", "1")],
            )?)?
        } else {
            std::str::from_utf8(&raw[end + 2..])?.to_owned()
        };
        ensure!(self.unpublished(head, c)?, i18n::ui().undo_published_commit);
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
            i18n::ui().undo_target_changed
        );
        let backup = format!("refs/gitflux/undo/{old}");
        let existing = self.text(&["for-each-ref", "--format=%(objectname) %(symref)", &backup])?;
        let verb = if existing.is_empty() {
            "create"
        } else {
            ensure!(
                existing.trim_end() == old,
                i18n::ui().conflicting_history_backup_undo_stopped
            );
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
            i18n::ui().branch_changed_undo_stopped
        );
        self.check_undo_operation()?;
        self.write(
            &["update-ref", "--no-deref", "-m", "GitFlux undo", "--stdin"],
            Some(txn.as_bytes()),
        )
        .context(i18n::ui().undo_backup_failed)?;
        Ok(i18n::fmt!(undo_complete, &old[..8]))
    }
}

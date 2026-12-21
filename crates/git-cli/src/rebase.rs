//! Preview is a bounded read. Only the confirmed action can create a recovery ref.
use super::{Cancel, Git, validate_ref};
use anyhow::{Context, Result, ensure};
use git_model::RebasePlan;

use git_model::limits::REBASE_PREVIEW as LIMIT;

fn oid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())
}
impl Git {
    fn rebase_target(&self, target: &str, c: &Cancel) -> Result<String> {
        validate_ref(target)?;
        let raw = self
            .query(
                &[
                    "rev-parse",
                    "--verify",
                    "--end-of-options",
                    &format!("{target}^{{commit}}"),
                ],
                c,
                256,
            )
            .context(i18n::ui().rebase_target_invalid)?;
        let id = std::str::from_utf8(&raw)?.trim();
        ensure!(oid(id), i18n::ui().invalid_target_commit);
        Ok(id.into())
    }

    pub fn plan_rebase(
        &self,
        branch: String,
        head: String,
        target: &str,
        c: &Cancel,
    ) -> Result<RebasePlan> {
        ensure!(oid(&head), i18n::ui().invalid_branch_commit);
        let target_tip = self.rebase_target(target, c)?;
        let range = format!("{target_tip}..{head}");
        let log = self.query(
            &[
                "log",
                "--no-decorate",
                "--no-show-signature",
                "--no-notes",
                "--format=%H%x00%s",
                &format!("--max-count={}", LIMIT + 1),
                &range,
                "--",
            ],
            c,
            2 * 1024 * 1024,
        )?;
        let mut commits = Vec::new();
        for line in String::from_utf8_lossy(&log).lines() {
            let (id, title) = line
                .split_once('\0')
                .context(i18n::ui().cannot_read_rebase_range)?;
            ensure!(oid(id), i18n::ui().invalid_preview_commit);
            commits.push((
                id.to_owned(),
                title
                    .trim()
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(75)
                    .collect(),
            ));
        }
        let more = commits.len() > LIMIT;
        commits.truncate(LIMIT);
        Ok(RebasePlan {
            branch,
            head,
            target: target.into(),
            target_tip,
            commits,
            more,
        })
    }

    pub(super) fn rebase(&self, plan: &RebasePlan) -> Result<String> {
        self.rebase_checked(plan, None)
    }
    pub(super) fn rebase_checked(
        &self,
        plan: &RebasePlan,
        tracking: Option<&str>,
    ) -> Result<String> {
        let branch = format!("refs/heads/{}", plan.branch);
        let old = &plan.head;
        ensure!(
            oid(old)
                && self.text(&["symbolic-ref", "--quiet", "HEAD"])?.trim_end() == branch
                && self.rebase_target(&plan.target, &Cancel::default())? == plan.target_tip,
            i18n::ui().branch_or_target_changed_preview_again
        );
        let backup = format!("refs/gitflux/undo/{old}");
        let existing = self.text(&["for-each-ref", "--format=%(objectname)", &backup])?;
        let verb = if existing.is_empty() {
            "create"
        } else {
            ensure!(
                existing.trim_end() == old,
                i18n::ui().conflicting_history_backup_rebase_stopped
            );
            "verify"
        };
        // Check the tracking ref and create the backup in one transaction.
        let check = if let Some(reference) = tracking {
            ensure!(
                reference == plan.target,
                i18n::ui().upstream_target_mismatch
            );
            format!("verify {reference} {}\n", plan.target_tip)
        } else {
            String::new()
        };
        let txn = format!(
            "start\nverify {branch} {old}\n{check}{verb} {backup} {old}\nprepare\ncommit\n"
        );
        self.write(
            &["update-ref", "--no-deref", "--stdin"],
            Some(txn.as_bytes()),
        )
        .context(i18n::ui().cannot_verify_branch_or_save_backup_rebase)?;
        let mut args = Vec::new();
        if tracking.is_some() {
            args.extend(["-c", "merge.conflictStyle=diff3"]);
        }
        args.extend([
            "rebase",
            "--no-autostash",
            "--no-fork-point",
            "--no-update-refs",
            &plan.target_tip,
        ]);
        self.write(&args, None)
            .context(i18n::ui().rebase_incomplete)?;
        Ok(i18n::fmt!(rebase_backup, &old[..8]))
    }
}

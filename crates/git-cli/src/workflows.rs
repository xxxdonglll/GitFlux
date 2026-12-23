//! Preview the checked-out assets and gitlinks before starting a transfer.
use super::{Cancel, Git, Transfer, submodules::Modules};
use anyhow::{Context, Result, bail, ensure};
use git_model::Workflow;
use serde::Deserialize;

#[derive(Deserialize, PartialEq, Eq, Clone)]
struct Asset {
    name: String,
    oid: String,
    size: u64,
    checkout: bool,
    downloaded: bool,
}
#[derive(Deserialize)]
struct Inventory {
    files: Option<Vec<Asset>>,
}

#[derive(PartialEq, Eq, Clone)]
enum Contents {
    Lfs(Vec<Asset>),
    Modules(Modules),
}
#[derive(PartialEq, Eq, Clone)]
pub struct WorkflowPlan {
    head: String,
    items: Contents,
    dirty: bool,
}
impl WorkflowPlan {
    pub fn kind(&self) -> Workflow {
        match self.items {
            Contents::Lfs(_) => Workflow::Lfs,
            Contents::Modules(_) => Workflow::Submodules,
        }
    }
    pub fn count(&self) -> usize {
        match &self.items {
            Contents::Lfs(files) => files.len(),
            Contents::Modules(list) => list.entries.len(),
        }
    }
    pub fn pending(&self) -> usize {
        match &self.items {
            Contents::Lfs(files) => files
                .iter()
                .filter(|f| !f.checkout || !f.downloaded)
                .count(),
            Contents::Modules(list) => list.entries.iter().filter(|m| m.pending()).count(),
        }
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn examples(&self) -> Vec<String> {
        match &self.items {
            Contents::Lfs(files) => files
                .iter()
                .filter(|f| !f.checkout || !f.downloaded)
                .take(6)
                .map(|f| {
                    i18n::fmt!(
                        bytes_detail,
                        f.name,
                        f.size,
                        f.oid.chars().take(12).collect::<String>()
                    )
                })
                .collect(),
            Contents::Modules(list) => list
                .entries
                .iter()
                .filter(|m| list.selected.is_some() || m.pending() || m.dirty)
                .take(6)
                .map(|m| m.description())
                .collect(),
        }
    }
}

impl Git {
    pub fn workflow_plan(&self, kind: Workflow, c: &Cancel) -> Result<WorkflowPlan> {
        self.plan_for(kind, None, c)
    }
    pub fn submodule_plan(&self, path: &str, c: &Cancel) -> Result<WorkflowPlan> {
        self.plan_for(Workflow::Submodules, Some(path), c)
    }
    fn plan_for(&self, kind: Workflow, selected: Option<&str>, c: &Cancel) -> Result<WorkflowPlan> {
        let read = |args: &[&str]| self.query(args, c, 32 * 1024 * 1024);
        let head = String::from_utf8(
            read(&["rev-parse", "--verify", "HEAD"])
                .context(i18n::ui().check_out_a_branch_with_commits_first)?,
        )?;
        let mut dirty = false;
        let items = match kind {
            Workflow::Lfs => {
                let version = read(&["lfs", "version"]).context(i18n::ui().git_lfs_missing)?;
                ensure!(
                    version.starts_with(b"git-lfs/"),
                    i18n::ui().unknown_git_lfs_version_update_git_lfs
                );
                let data =
                    read(&["lfs", "ls-files", "--json"]).context(i18n::ui().lfs_list_error)?;
                let parsed: Inventory = serde_json::from_slice(&data)
                    .context(i18n::ui().incompatible_lfs_list_update_git_lfs)?;
                Contents::Lfs(parsed.files.unwrap_or_default())
            }
            Workflow::Submodules => {
                let list = self.modules(selected, c)?;
                dirty = list.blocked;
                Contents::Modules(list)
            }
        };
        Ok(WorkflowPlan { head, items, dirty })
    }
    pub fn update_workflow(&self, plan: &WorkflowPlan, t: &Transfer) -> Result<String> {
        t.begin(i18n::ui().rechecking_submodules_or_large_files)?;
        ensure!(!plan.dirty(), i18n::ui().submodule_status_changed);
        ensure!(plan.count() > 0, i18n::ui().nothing_to_process);
        let c = Cancel::default();
        let selected = match &plan.items {
            Contents::Modules(list) => list.selected.as_deref(),
            Contents::Lfs(_) => None,
        };
        ensure!(
            self.plan_for(plan.kind(), selected, &c)? == *plan,
            i18n::ui().workflow_target_changed
        );
        match &plan.items {
            Contents::Lfs(_) => {
                self.transmit(&["lfs", "pull"], t, i18n::ui().pull_git_lfs_objects)
                    .context(i18n::ui().lfs_pull_incomplete)?;
            }
            Contents::Modules(list) => list.update(self, t)?,
        }
        t.begin(i18n::ui().rechecking_repository_status)?;
        let after = self.plan_for(plan.kind(), selected, &c)?;
        ensure!(
            after.head == plan.head,
            i18n::ui().parent_commit_changed_check_again
        );
        match (&plan.items, &after.items) {
            (Contents::Lfs(old), Contents::Lfs(new)) => {
                ensure!(
                    old.len() == new.len()
                        && old
                            .iter()
                            .zip(new)
                            .all(|(a, b)| a.name == b.name && a.oid == b.oid),
                    i18n::ui().lfs_pointer_changed_check_again
                );
                ensure!(
                    after.pending() == 0,
                    i18n::fmt!(missing_lfs_objects, after.pending())
                );
                Ok(i18n::fmt!(verified_lfs_files_and_objects, after.count()))
            }
            (Contents::Modules(old), Contents::Modules(new)) => {
                ensure!(
                    old.matches_targets(new) && !after.dirty && after.pending() == 0,
                    i18n::ui().submodule_mismatch
                );
                Ok(i18n::fmt!(verified_submodules, after.count()))
            }
            _ => bail!(i18n::ui().workflow_changed_check_again),
        }
    }
}

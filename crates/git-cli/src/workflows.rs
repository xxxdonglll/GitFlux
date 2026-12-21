//! Preview the checked-out assets and gitlinks before starting a transfer.
use super::{Cancel, Git, Transfer};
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
    Modules {
        current: String,
        expected: String,
        config: Vec<u8>,
    },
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
            Contents::Modules { .. } => Workflow::Submodules,
        }
    }
    pub fn count(&self) -> usize {
        match &self.items {
            Contents::Lfs(files) => files.len(),
            Contents::Modules { current, .. } => current.lines().count(),
        }
    }
    pub fn pending(&self) -> usize {
        match &self.items {
            Contents::Lfs(files) => files
                .iter()
                .filter(|f| !f.checkout || !f.downloaded)
                .count(),
            Contents::Modules { current, .. } => {
                current.lines().filter(|s| !s.starts_with(' ')).count()
            }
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
            Contents::Modules {
                current, expected, ..
            } => current
                .lines()
                .zip(expected.lines())
                .filter(|(s, _)| !s.starts_with(' '))
                .take(6)
                .map(|(s, t)| {
                    let (id, path) = s[1..].split_once(' ').unwrap_or_default();
                    let target = t[1..].split_once(' ').unwrap_or_default().0;
                    format!(
                        "{}  {} → {}",
                        path,
                        if s.starts_with('-') {
                            i18n::ui().uninitialized
                        } else {
                            id.get(..12).unwrap_or(id)
                        },
                        target.get(..12).unwrap_or(target)
                    )
                })
                .collect(),
        }
    }
}

impl Git {
    pub fn workflow_plan(&self, kind: Workflow, c: &Cancel) -> Result<WorkflowPlan> {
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
                let config = self.dir().join(".gitmodules");
                ensure!(
                    config
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024),
                    i18n::ui().no_usable_gitmodules_in_this_repository
                );
                let config = std::fs::read(config)?;
                let state = read(&[
                    "status",
                    "--porcelain=v2",
                    "-z",
                    "--ignore-submodules=none",
                    "--untracked-files=no",
                ])?;
                for line in state.split(|b| *b == 0) {
                    if line.starts_with(b"u ") {
                        dirty = true
                    }
                    if line.starts_with(b"1 ") || line.starts_with(b"2 ") {
                        let sub = line.split(|b| *b == b' ').nth(2).unwrap_or_default();
                        if (sub.len() == 4
                            && sub[0] == b'S'
                            && (&sub[2..] != b".." || line[3] == b'D'))
                            || line.ends_with(b" .gitmodules")
                        {
                            dirty = true
                        }
                    }
                }
                let list = |cached: bool| -> Result<String> {
                    let mut args = vec!["submodule", "status", "--recursive"];
                    if cached {
                        args.push("--cached")
                    }
                    let data =
                        String::from_utf8(read(&args).context(i18n::ui().submodule_read_error)?)?;
                    ensure!(
                        data.lines().all(|s| matches!(
                            s.as_bytes().first(),
                            Some(b' ' | b'+' | b'-' | b'U')
                        )),
                        i18n::ui().unsupported_submodule_status_format
                    );
                    Ok(data)
                };
                let current = list(false)?;
                let expected = list(true)?;
                ensure!(
                    current.lines().count() == expected.lines().count(),
                    i18n::ui().submodule_list_changed_check_again
                );
                dirty |= current.lines().any(|s| s.starts_with('U'));
                Contents::Modules {
                    current,
                    expected,
                    config,
                }
            }
        };
        Ok(WorkflowPlan { head, items, dirty })
    }
    pub fn update_workflow(&self, plan: &WorkflowPlan, t: &Transfer) -> Result<String> {
        t.begin(i18n::ui().rechecking_submodules_or_large_files)?;
        ensure!(!plan.dirty(), i18n::ui().submodule_status_changed);
        ensure!(plan.count() > 0, i18n::ui().nothing_to_process);
        let c = Cancel::default();
        ensure!(
            self.workflow_plan(plan.kind(), &c)? == *plan,
            i18n::ui().workflow_target_changed
        );
        match plan.kind() {
            Workflow::Lfs => {
                self.transmit(&["lfs", "pull"], t, i18n::ui().pull_git_lfs_objects)
                    .context(i18n::ui().lfs_pull_incomplete)?;
            }
            Workflow::Submodules => {
                self.transmit(
                    &[
                        "submodule",
                        "update",
                        "--init",
                        "--recursive",
                        "--checkout",
                        "--progress",
                    ],
                    t,
                    i18n::ui().update_submodules_recursively,
                )
                .context(i18n::ui().submodule_update_incomplete)?;
            }
        }
        t.begin(i18n::ui().rechecking_repository_status)?;
        let after = self.workflow_plan(plan.kind(), &c)?;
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
            (
                Contents::Modules { config, .. },
                Contents::Modules {
                    config: updated, ..
                },
            ) => {
                ensure!(
                    config == updated && !after.dirty && after.pending() == 0,
                    i18n::ui().submodule_mismatch
                );
                Ok(i18n::fmt!(verified_submodules, after.count()))
            }
            _ => bail!(i18n::ui().workflow_changed_check_again),
        }
    }
}

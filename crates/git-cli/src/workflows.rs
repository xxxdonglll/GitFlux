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
                    format!(
                        "{} · {} 字节 · {}",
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
                            "未初始化"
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
            read(&["rev-parse", "--verify", "HEAD"]).context("请先检出已有提交的分支")?,
        )?;
        let mut dirty = false;
        let items = match kind {
            Workflow::Lfs => {
                let version = read(&["lfs", "version"])
                    .context("未检测到 Git LFS，请安装并在「选项」中重新检测")?;
                ensure!(
                    version.starts_with(b"git-lfs/"),
                    "无法识别 Git LFS 版本，请更新工具"
                );
                let data = read(&["lfs", "ls-files", "--json"])
                    .context("无法读取 LFS 清单，请检查本机 Git LFS 是否支持 ls-files --json")?;
                let parsed: Inventory =
                    serde_json::from_slice(&data).context("Git LFS 清单格式不兼容，请更新工具")?;
                Contents::Lfs(parsed.files.unwrap_or_default())
            }
            Workflow::Submodules => {
                let config = self.dir().join(".gitmodules");
                ensure!(
                    config
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() && m.len() <= 1024 * 1024),
                    "当前仓库没有可用的 .gitmodules 文件"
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
                    let data = String::from_utf8(
                        read(&args)
                            .context("无法读取子模块。请检查 .gitmodules、Git 版本及父仓库索引")?,
                    )?;
                    ensure!(
                        data.lines().all(|s| matches!(
                            s.as_bytes().first(),
                            Some(b' ' | b'+' | b'-' | b'U')
                        )),
                        "子模块状态格式不兼容"
                    );
                    Ok(data)
                };
                let current = list(false)?;
                let expected = list(true)?;
                ensure!(
                    current.lines().count() == expected.lines().count(),
                    "子模块列表已变化，请重新检查"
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
        t.begin("重新核对子模块或大文件")?;
        ensure!(
            !plan.dirty(),
            "子模块有本地修改、冲突或配置变更。请先保存并处理，再重试"
        );
        ensure!(plan.count() > 0, "没有需要处理的项目");
        let c = Cancel::default();
        ensure!(
            self.workflow_plan(plan.kind(), &c)? == *plan,
            "工作区、对象或目标提交已变化，请重新预览"
        );
        match plan.kind() {
            Workflow::Lfs => {
                self.transmit(&["lfs", "pull"], t, "拉取 Git LFS 对象")
                    .context(
                        "LFS 拉取未完成。请核对远端对象、权限和网络，保留本地修改后重新检查",
                    )?;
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
                    "递归更新子模块",
                )
                .context(
                    "子模块更新未完成。部分子仓库可能已更新，请核对访问权限、目标提交和本地修改",
                )?;
            }
        }
        t.begin("复查仓库实际状态")?;
        let after = self.workflow_plan(plan.kind(), &c)?;
        ensure!(after.head == plan.head, "父仓库的提交已改变，请重新核对");
        match (&plan.items, &after.items) {
            (Contents::Lfs(old), Contents::Lfs(new)) => {
                ensure!(
                    old.len() == new.len()
                        && old
                            .iter()
                            .zip(new)
                            .all(|(a, b)| a.name == b.name && a.oid == b.oid),
                    "LFS 指针已改变，请重新检查"
                );
                ensure!(
                    after.pending() == 0,
                    "仍有 {} 个 LFS 文件缺少对象或尚未检出。请核对过滤规则、远端对象及本地修改",
                    after.pending()
                );
                Ok(format!("已核对 {} 个 LFS 文件及对象", after.count()))
            }
            (
                Contents::Modules { config, .. },
                Contents::Modules {
                    config: updated, ..
                },
            ) => {
                ensure!(
                    config == updated && !after.dirty && after.pending() == 0,
                    "子模块仍有修改或目标提交不匹配，请重新检查"
                );
                Ok(format!(
                    "已核对 {} 个子模块的提交与父仓库引用",
                    after.count()
                ))
            }
            _ => bail!("工作流已变化，请重新检查"),
        }
    }
}

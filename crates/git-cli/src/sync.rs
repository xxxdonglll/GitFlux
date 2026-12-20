use super::{Cancel, Git, Transfer, validate_ref, validate_url};
use anyhow::{Context, Result, bail, ensure};
use git_model::{Integration, RebasePlan, SyncRequest};

/// Immutable confirmation. Callers cannot replace a validated endpoint or object.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncPlan {
    op: SyncRequest,
    remote: String,
    url: String,
    source: String,
    target: String,
    expected: Option<String>,
}
impl SyncPlan {
    pub fn op(&self) -> &SyncRequest {
        &self.op
    }
    pub fn remote(&self) -> &str {
        &self.remote
    }
    pub fn endpoint(&self) -> &str {
        &self.url
    }
    pub fn source(&self) -> &str {
        &self.source
    }
    pub fn target(&self) -> &str {
        &self.target
    }
    pub fn expected(&self) -> Option<&str> {
        self.expected.as_deref()
    }
    pub fn is_push(&self) -> bool {
        matches!(
            self.op,
            SyncRequest::Push { .. } | SyncRequest::Publish { .. } | SyncRequest::PushTag { .. }
        )
    }
}
#[derive(Clone)]
pub struct Divergence {
    plan: Box<SyncPlan>,
    fetched: String,
    ahead: usize,
    behind: usize,
    preview: Option<Box<RebasePlan>>,
    work: Option<String>,
}
impl Divergence {
    pub fn work(&self) -> Option<&str> {
        self.work.as_deref()
    }
    pub fn counts(&self) -> (usize, usize) {
        (self.ahead, self.behind)
    }
    pub fn preview(&self) -> Option<&RebasePlan> {
        self.preview.as_deref()
    }
    pub fn plan(&self) -> &SyncPlan {
        &self.plan
    }
    pub fn fetched(&self) -> &str {
        &self.fetched
    }
}
pub enum SyncOutcome {
    Complete(String),
    Diverged(Divergence),
}

impl Git {
    fn remote_address(&self, name: &str, push: bool) -> Result<String> {
        validate_ref(name)?;
        ensure!(
            self.text(&["remote"])?.lines().any(|r| r == name),
            "请选择已配置的远端名称"
        );
        let result = if push {
            self.text(&["remote", "get-url", "--push", "--all", name])?
        } else {
            self.text(&["remote", "get-url", "--all", name])?
        };
        let mut lines = result.lines();
        let url = lines.next().context("请先设置远端地址")?;
        ensure!(
            lines.next().is_none(),
            "该远端配置了多个地址，请先在 Git 中明确唯一目标"
        );
        validate_url(url)?;
        Ok(url.into())
    }
    fn sync_oid(&self, reference: &str) -> Result<String> {
        let s = self.text(&["rev-parse", "--verify", "--end-of-options", reference])?;
        let oid = s.trim_end();
        ensure!(
            matches!(oid.len(), 40 | 64) && oid.bytes().all(|x| x.is_ascii_hexdigit()),
            "无效的引用"
        );
        Ok(oid.into())
    }
    fn tracked_target(&self, branch: &str, upstream: &str) -> Result<(String, String)> {
        self.check_branch(branch)?;
        let field = |key: &str| -> Result<String> {
            let out = self
                .text(&["config", "--get-all", &format!("branch.{branch}.{key}")])
                .context("当前分支没有可用上游")?;
            ensure!(
                out.lines().count() == 1,
                "当前分支跟踪多个目标，请在 Git 中确认"
            );
            Ok(out.trim_end().into())
        };
        let remote = field("remote")?;
        let target = field("merge")?;
        let name = target
            .strip_prefix("refs/heads/")
            .context("上游不是远端分支")?;
        ensure!(
            format!("{remote}/{name}") == upstream && remote != "." && name != "HEAD",
            "跟踪目标已变化，请刷新并确认远端分支"
        );
        self.text(&["check-ref-format", &target])?;
        Ok((remote, target))
    }
    pub fn sync_plan(&self, op: SyncRequest) -> Result<SyncPlan> {
        use SyncRequest::*;
        let mut expected = None;
        let mut target = String::new();
        let mut source = String::new();
        let remote = match &op {
            Fetch { remote, .. } | Remove { remote } => remote.clone(),
            SetUrl { remote, url } => {
                validate_url(url)?;
                remote.clone()
            }
            Pull { branch, upstream }
            | Push {
                branch, upstream, ..
            } => {
                let (remote, destination) = self.tracked_target(branch, upstream)?;
                target = destination;
                source = self.sync_oid("HEAD")?;
                if matches!(op, Push { lease: true, .. }) {
                    let reference = format!("refs/remotes/{upstream}");
                    let tracked =
                        self.text(&["rev-parse", "--symbolic-full-name", "@{upstream}"])?;
                    ensure!(
                        tracked.trim_end() == reference,
                        "上游引用映射不明确，请先核对跟踪关系"
                    );
                    expected = Some(
                        self.sync_oid(&reference)
                            .context("请先获取目标分支，再确认受保护推送")?,
                    );
                }
                remote
            }
            Publish {
                branch,
                remote,
                destination,
            } => {
                self.check_branch(branch)?;
                validate_ref(destination)?;
                target = format!("refs/heads/{destination}");
                self.text(&["check-ref-format", &target])?;
                source = self.sync_oid("HEAD")?;
                remote.clone()
            }
            PushTag { remote, tag } => {
                validate_ref(tag)?;
                target = format!("refs/tags/{tag}");
                self.text(&["check-ref-format", &target])?;
                source = self.sync_oid(&target).context("本地标签不存在")?;
                remote.clone()
            }
        };
        let push = matches!(op, Push { .. } | Publish { .. } | PushTag { .. });
        let url = self.remote_address(&remote, push)?;
        if push {
            let mirror = self.text(&[
                "config",
                "--type=bool",
                "--default=false",
                "--get",
                &format!("remote.{remote}.mirror"),
            ])?;
            ensure!(mirror.trim() == "false", "不支持镜像远端，请改用普通远端");
        }
        if matches!(op, SetUrl { .. }) || expected.is_some() {
            ensure!(
                self.remote_address(&remote, !push)? == url,
                "获取和推送地址不同，请先在 Git 中核实两个端点"
            );
            if matches!(op, SetUrl { .. }) {
                ensure!(
                    self.text(&["config", "--get-all", &format!("remote.{remote}.pushurl")])
                        .is_err(),
                    "远端设置了独立推送地址，请在 Git 中一起调整"
                );
            }
        }
        Ok(SyncPlan {
            op,
            remote,
            url,
            source,
            target,
            expected,
        })
    }
    fn verify_sync(&self, p: &SyncPlan) -> Result<()> {
        ensure!(
            &self.sync_plan(p.op.clone())? == p,
            "远端地址、上游或提交已变化，操作未执行。请刷新并重新确认"
        );
        Ok(())
    }
    pub fn synchronize(&self, p: &SyncPlan, t: &Transfer) -> Result<SyncOutcome> {
        self.transfer_plan(p, t, false)
    }
    pub fn transfer_plan(
        &self,
        p: &SyncPlan,
        t: &Transfer,
        defer_fast_forward: bool,
    ) -> Result<SyncOutcome> {
        use SyncRequest::*;
        t.begin("核对远端和本地分支")?;
        self.verify_sync(p)?;
        let name = p.remote();
        let message = match &p.op {
            Fetch { tags, .. } => {
                let mode = if *tags { "--tags" } else { "--no-tags" };
                // Do not let a configured mirror or custom fetch refspec update
                // local heads, other remotes or force-update existing tags.
                let mapping = format!("+refs/heads/*:refs/remotes/{name}/*");
                self.transmit(
                    &[
                        "fetch",
                        "--progress",
                        "--no-prune",
                        "--no-recurse-submodules",
                        "--atomic",
                        "--refmap=",
                        mode,
                        "--",
                        name,
                        &mapping,
                    ],
                    t,
                    "获取远端引用",
                )?;
                format!(
                    "已获取 {name} 的{}",
                    if *tags { "分支和标签" } else { "分支" }
                )
            }
            SetUrl { url, .. } => {
                t.integrating()?;
                self.write(&["remote", "set-url", name, url], None)?;
                format!("已更新 {name} 地址")
            }
            Remove { .. } => {
                t.integrating()?;
                self.write(&["remote", "remove", name], None)?;
                format!("已移除本地远端配置 {name}")
            }
            Pull { upstream, .. } => {
                let tracking = format!("refs/remotes/{upstream}");
                let mapping = format!("+{}:{tracking}", p.target);
                self.transmit(
                    &[
                        "fetch",
                        "--progress",
                        "--no-tags",
                        "--no-prune",
                        "--no-recurse-submodules",
                        "--no-write-fetch-head",
                        "--refmap=",
                        "--",
                        name,
                        &mapping,
                    ],
                    t,
                    "获取上游分支",
                )?;
                self.verify_sync(p)?;
                let fetched = self.sync_oid(&tracking)?;
                let counts = self.text(&[
                    "rev-list",
                    "--left-right",
                    "--count",
                    &format!("{}...{fetched}", p.source),
                ])?;
                let mut n = counts.split_whitespace().map(str::parse::<usize>);
                let ahead = n.next().context("无法判断本地分支")??;
                let behind = n.next().context("无法判断远端分支")??;
                t.integrating()?;
                if behind == 0 {
                    return Ok(SyncOutcome::Complete(format!(
                        "无需拉取，本地领先 {ahead} 个提交"
                    )));
                }
                if ahead > 0 || defer_fast_forward {
                    return Ok(SyncOutcome::Diverged(Divergence {
                        plan: Box::new(p.clone()),
                        fetched,
                        ahead,
                        behind,
                        preview: None,
                        work: self.tracked_snapshot()?,
                    }));
                }
                self.write(
                    &[
                        "merge",
                        "--ff-only",
                        "--no-overwrite-ignore",
                        "--no-edit",
                        "--no-autostash",
                        &fetched,
                    ],
                    None,
                )?;
                format!("已从 {upstream} 快进 {behind} 个提交")
            }
            Push { .. } | Publish { .. } | PushTag { .. } => {
                let mut args = vec![
                    "push",
                    "--progress",
                    "--no-follow-tags",
                    "--recurse-submodules=no",
                ];
                let lease;
                if let Some(oid) = &p.expected {
                    lease = format!("--force-with-lease={}:{oid}", p.target);
                    args.push(&lease);
                }
                let source = if let Publish { branch, .. } = &p.op {
                    args.push("--set-upstream");
                    format!("refs/heads/{branch}")
                } else {
                    p.source.clone()
                };
                let spec = format!("{source}:{}", p.target);
                args.extend(["--", name, &spec]);
                self.transmit(&args, t, "推送对象")?;
                format!("已推送至 {name} · {}", p.target)
            }
        };
        Ok(SyncOutcome::Complete(message))
    }
    pub fn verify_divergence(&self, d: &Divergence) -> Result<(String, String)> {
        let SyncRequest::Pull { branch, upstream } = &d.plan.op else {
            bail!("缺少拉取预览")
        };
        self.verify_sync(&d.plan)?;
        let target = format!("refs/remotes/{upstream}");
        ensure!(
            self.sync_oid(&target)? == d.fetched,
            "上游已再次变化，请重新拉取"
        );
        Ok((branch.clone(), target))
    }
    // Bind the reviewed range to the exact endpoint and commits from fetch.
    pub fn preview_pull_rebase(&self, mut d: Divergence, c: &Cancel) -> Result<Divergence> {
        let (branch, target) = self.verify_divergence(&d)?;
        let plan = self.plan_rebase(branch, d.plan.source.clone(), &target, c)?;
        ensure!(
            plan.target_tip == d.fetched,
            "上游在预览时已变化，请重新拉取"
        );
        d.preview = Some(Box::new(plan));
        Ok(d)
    }
    pub fn integrate(&self, d: &Divergence, mode: Integration) -> Result<String> {
        let (_, tracking) = self.verify_divergence(d)?;
        match mode {
            Integration::Merge => self.write(
                &[
                    "-c",
                    "merge.conflictStyle=diff3",
                    "merge",
                    if d.ahead == 0 { "--ff-only" } else { "--no-ff" },
                    "--no-overwrite-ignore",
                    "--no-edit",
                    "--no-autostash",
                    &d.fetched,
                ],
                None,
            )?,
            Integration::Rebase => {
                let plan = d.preview().context("请先预览拉取变基范围")?;
                return self.rebase_checked(plan, Some(&tracking));
            }
        };
        Ok("已整合上游提交".into())
    }
    pub fn verify_push(&self, p: &SyncPlan, t: &Transfer) -> Result<String> {
        ensure!(p.is_push(), "仅可核实已确认的推送");
        ensure!(
            self.remote_address(&p.remote, true)? == p.url,
            "推送地址已变化，请先核对原目标"
        );
        let result = self.transmit(
            &["ls-remote", "--refs", "--", &p.url, &p.target],
            t,
            "核实远端提交",
        )?;
        let output = std::str::from_utf8(&result)?;
        let found = output
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .find(|(_, r)| *r == p.target)
            .map(|(id, _)| id);
        match found {
            Some(id) if id == p.source => {
                Ok(format!("已核实，远端 {} 指向预期提交 {id}", p.target))
            }
            Some(id)
                if matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                bail!(
                    "远端当前为 {id}，与预期 {} 不同。请获取并核对历史，未重新推送",
                    p.source
                )
            }
            _ => bail!("未发现目标引用，请检查权限和远端历史，未重新推送"),
        }
    }
}

use super::{Cancel, Divergence, Git, Repository, SyncOutcome, SyncPlan, Transfer};
use anyhow::{Result, ensure};
use git_model::{Integration, SyncRequest};
use std::path::Path;

impl Repository {
    pub fn clone_remote(path: &Path, exe: &Path, url: &str, task: &Transfer) -> Result<Self> {
        Self::wrap(Git::create_with_transfer(path, exe, Some(url), task)?)
    }
    pub fn sync_plan(&self, op: SyncRequest) -> Result<SyncPlan> {
        self.git.sync_plan(op)
    }
    pub fn auto_fetch(&self, remote: &str, endpoint: &str, task: &Transfer) -> Result<()> {
        let plan = self.sync_plan(SyncRequest::Fetch {
            remote: remote.into(),
            tags: false,
        })?;
        ensure!(
            plan.endpoint() == endpoint,
            "远端地址已变化。请先停用自动获取，核对地址后再启用"
        );
        self.synchronize(&plan, task)?;
        Ok(())
    }
    fn can_integrate(&self) -> Result<()> {
        let s = git_read::tracked_status(&self.git, &Cancel::default())?;
        ensure!(
            s.operation.is_none() && s.conflicts == 0,
            "请先处理冲突或完成当前操作"
        );
        ensure!(!self.pull_pending(), "请先完成上一次拉取的恢复");
        Ok(())
    }
    pub fn synchronize(&self, plan: &SyncPlan, task: &Transfer) -> Result<SyncOutcome> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        if matches!(plan.op(), SyncRequest::Pull { .. }) {
            self.can_integrate()?
        }
        let out = match self.git.transfer_plan(plan, task, true) {
            Ok(SyncOutcome::Diverged(d)) if d.counts().0 == 0 => self
                .integrate_guarded(&d, Integration::Merge)
                .map(SyncOutcome::Complete),
            other => other,
        };
        self.clear_previews();
        out
    }
    pub fn preview_pull_rebase(&self, d: Divergence, c: &Cancel) -> Result<Divergence> {
        self.can_integrate()?;
        self.git.preview_pull_rebase(d, c)
    }
    pub fn integrate(&self, d: &Divergence, mode: Integration) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        self.can_integrate()?;
        let result = self.integrate_guarded(d, mode);
        self.clear_previews();
        result
    }
    pub fn verify_push(&self, plan: &SyncPlan, task: &Transfer) -> Result<String> {
        self.git.verify_push(plan, task)
    }
}

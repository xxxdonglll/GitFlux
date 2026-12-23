use super::{
    Cancel, CredentialTarget, Divergence, Git, Repository, SyncOutcome, SyncPlan, Transfer,
};
use anyhow::{Result, ensure};
use git_model::{Integration, SyncRequest};
use std::path::Path;

impl Repository {
    pub fn save_sync_credentials(
        &self,
        login: super::SyncLogin,
        username: &str,
        password: &str,
    ) -> Result<super::ResumeSync> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let result = self.git.save_sync_credentials(login, username, password);
        self.clear_previews();
        result
    }

    pub fn credential_target(&self, remote: &str) -> Result<CredentialTarget> {
        self.git.credential_target(remote)
    }
    pub fn save_credentials(
        &self,
        target: &CredentialTarget,
        username: &str,
        password: &str,
    ) -> Result<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        self.git.save_credentials(target, username, password)?;
        self.clear_previews();
        Ok(())
    }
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
        ensure!(plan.endpoint() == endpoint, i18n::ui().fetch_url_changed);
        self.synchronize(&plan, task)?;
        Ok(())
    }
    fn can_integrate(&self) -> Result<()> {
        let s = git_read::tracked_status(&self.git, &Cancel::default())?;
        ensure!(
            s.operation.is_none() && s.conflicts == 0,
            i18n::ui().pending_conflict_or_operation
        );
        ensure!(
            !self.pull_pending(),
            i18n::ui().finish_previous_pull_recovery
        );
        Ok(())
    }
    pub fn synchronize(&self, plan: &SyncPlan, task: &Transfer) -> Result<SyncOutcome> {
        self.synchronize_with_draft(plan, task, "")
    }
    pub fn synchronize_with_draft(
        &self,
        plan: &SyncPlan,
        task: &Transfer,
        draft: &str,
    ) -> Result<SyncOutcome> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        if matches!(plan.op(), SyncRequest::Pull { .. }) {
            self.can_integrate()?
        }
        let mut out = match self.git.transfer_plan(plan, task, true) {
            Ok(SyncOutcome::Diverged(d)) if d.counts().0 == 0 => self
                .integrate_guarded(&d, Integration::Merge, draft, task)
                .map(SyncOutcome::Complete),
            other => other,
        };
        if plan.is_push()
            && let Ok(SyncOutcome::Complete(message)) = &mut out
        {
            self.save_push_receipt(plan, message);
        }
        self.clear_previews();
        out
    }
    pub fn preview_pull_rebase(&self, d: Divergence, c: &Cancel) -> Result<Divergence> {
        self.can_integrate()?;
        self.git.preview_pull_rebase(d, c)
    }
    pub fn integrate(&self, d: &Divergence, mode: Integration) -> Result<String> {
        self.integrate_with_draft(d, mode, "")
    }
    pub fn integrate_with_draft(
        &self,
        d: &Divergence,
        mode: Integration,
        draft: &str,
    ) -> Result<String> {
        self.integrate_with_transfer(d, mode, draft, &Transfer::default())
    }
    pub fn integrate_with_transfer(
        &self,
        d: &Divergence,
        mode: Integration,
        draft: &str,
        task: &Transfer,
    ) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        self.can_integrate()?;
        let result = self.integrate_guarded(d, mode, draft, task);
        self.clear_previews();
        result
    }
    pub fn verify_push(&self, plan: &SyncPlan, task: &Transfer) -> Result<String> {
        let mut msg = self.git.verify_push(plan, task)?;
        self.save_push_receipt(plan, &mut msg);
        Ok(msg)
    }
    // A local bookkeeping error must never prompt the user to repeat a successful push.
    fn save_push_receipt(&self, plan: &SyncPlan, message: &mut String) {
        if self.record_push(plan.source()).is_err() {
            message.push('\n');
            message.push_str(i18n::ui().recovery_push_warning);
        }
    }
}

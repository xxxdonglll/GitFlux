use super::{
    Cancel, CredentialTarget, Git, Transfer, transport::Issue, validate_ref, validate_url,
};
use anyhow::{Context, Result, bail, ensure};
use git_model::{Integration, RebasePlan, SyncRequest};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginReason {
    Embedded,
    Missing,
    Rejected,
}

/// The only permitted next action after a successful save.
pub enum ResumeSync {
    Confirm(SyncPlan),
    Retry(SyncPlan),
    VerifyPush(SyncPlan),
}

impl ResumeSync {
    pub fn plan(&self) -> &SyncPlan {
        match self {
            Self::Confirm(p) | Self::Retry(p) | Self::VerifyPush(p) => p,
        }
    }
}

/// A one-use continuation. Never put an address, account or secret into diagnostics.
pub struct SyncLogin {
    reason: LoginReason,
    credentials: CredentialTarget,
    resume: Box<ResumeSync>,
}
impl SyncLogin {
    pub fn reason(&self) -> LoginReason {
        self.reason
    }
    pub fn credentials(&self) -> &CredentialTarget {
        &self.credentials
    }
    pub fn resume(&self) -> &ResumeSync {
        &self.resume
    }
    pub fn confirmed(&self) -> bool {
        !matches!(self.resume(), ResumeSync::Confirm(_))
    }
}
impl fmt::Debug for SyncLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SyncLogin").field(&self.reason).finish()
    }
}
impl fmt::Display for SyncLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.confirmed() {
            i18n::ui().git_auth_failed
        } else {
            i18n::ui().remote_credentials_warning
        })
    }
}
impl std::error::Error for SyncLogin {}

/// A failed push check cannot have changed a remote ref. The UI can report
/// this directly instead of asking the user to verify a possible write.
#[derive(Debug)]
pub struct PushNotSent;
impl fmt::Display for PushNotSent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(i18n::ui().push_not_sent)
    }
}

/// Immutable confirmation. Callers cannot replace a validated endpoint or object.
#[derive(Clone, PartialEq, Eq)]
pub struct SyncPlan {
    op: SyncRequest,
    remote: String,
    url: String,
    source: String,
    target: String,
    expected: Option<String>,
    publish_upstream: Option<String>,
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
    fn http(&self) -> bool {
        self.url.starts_with("https://") || self.url.starts_with("http://")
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
        let url = self.single_remote_url(name, push)?;
        validate_url(&url)?;
        Ok(url)
    }
    pub(super) fn single_remote_url(&self, name: &str, push: bool) -> Result<String> {
        validate_ref(name)?;
        // Both are local reads. Keep the exact-name check even when Git
        // resolves a URL, and never reuse it across confirmation boundaries.
        let result = std::thread::scope(|scope| -> Result<String> {
            let names = scope.spawn(|| self.text(&["remote"]));
            let url = if push {
                self.text(&["remote", "get-url", "--push", "--all", name])
            } else {
                self.text(&["remote", "get-url", "--all", name])
            };
            let names = names
                .join()
                .map_err(|_| anyhow::anyhow!(i18n::ui().cannot_read_git_output))??;
            ensure!(
                names.lines().any(|r| r == name),
                i18n::ui().choose_a_configured_remote
            );
            url
        })?;
        let mut lines = result.lines();
        let url = lines.next().context(i18n::ui().set_remote_url_first)?;
        ensure!(lines.next().is_none(), i18n::ui().multiple_remote_urls);
        Ok(url.into())
    }
    fn sync_oid(&self, reference: &str) -> Result<String> {
        let s = self.text(&["rev-parse", "--verify", "--end-of-options", reference])?;
        let oid = s.trim_end();
        ensure!(
            matches!(oid.len(), 40 | 64) && oid.bytes().all(|x| x.is_ascii_hexdigit()),
            i18n::ui().invalid_ref
        );
        Ok(oid.into())
    }
    fn tracked_target(&self, branch: &str, upstream: &str) -> Result<(String, String)> {
        self.check_branch(branch)?;
        let field = |key: &str| -> Result<String> {
            let out = self
                .text(&["config", "--get-all", &format!("branch.{branch}.{key}")])
                .context(i18n::ui().no_available_upstream)?;
            ensure!(
                out.lines().count() == 1,
                i18n::ui().multiple_tracking_targets
            );
            Ok(out.trim_end().into())
        };
        let (remote, target) = std::thread::scope(|scope| -> Result<_> {
            let remote = scope.spawn(|| field("remote"));
            let target = field("merge");
            let remote = remote
                .join()
                .map_err(|_| anyhow::anyhow!(i18n::ui().cannot_read_git_output))??;
            Ok((remote, target?))
        })?;
        let name = target
            .strip_prefix("refs/heads/")
            .context(i18n::ui().upstream_is_not_a_remote_branch)?;
        ensure!(
            format!("{remote}/{name}") == upstream && remote != "." && name != "HEAD",
            i18n::ui().tracking_ref_changed
        );
        self.text(&["check-ref-format", &target])?;
        Ok((remote, target))
    }
    pub fn sync_plan(&self, op: SyncRequest) -> Result<SyncPlan> {
        let (plan, credentials) = self.prepare_sync(op)?;
        if let Some(credentials) = credentials {
            return Err(SyncLogin {
                reason: LoginReason::Embedded,
                resume: Box::new(ResumeSync::Confirm(plan)),
                credentials,
            }
            .into());
        }
        Ok(plan)
    }

    fn prepare_sync(&self, op: SyncRequest) -> Result<(SyncPlan, Option<CredentialTarget>)> {
        use SyncRequest::*;
        let mut publish_upstream = None;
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
                        i18n::ui().ambiguous_upstream
                    );
                    expected = Some(
                        self.sync_oid(&reference)
                            .context(i18n::ui().fetch_before_lease)?,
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
                // Publishing sets upstream. Do not overwrite a tracking choice
                // made in another client while the prompt was open.
                publish_upstream = Some(self.text(&[
                    "for-each-ref",
                    "--format=%(upstream)",
                    "--",
                    &format!("refs/heads/{branch}"),
                ])?);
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
                source = self
                    .sync_oid(&target)
                    .context(i18n::ui().local_tag_missing)?;
                remote.clone()
            }
        };
        let push = matches!(op, Push { .. } | Publish { .. } | PushTag { .. });
        let mut url = self.single_remote_url(&remote, push)?;
        let mut inline = None;
        if let Err(error) = validate_url(&url) {
            if (push || matches!(op, Pull { .. } | Fetch { .. }))
                && (url.starts_with("https://") || url.starts_with("http://"))
                && let Ok(target) = self.sync_credential_target(&remote, push)
                && target.removes_login()
                && target.matches_original(&url)
            {
                url = target.url().to_owned();
                inline = Some(target);
            } else {
                return Err(error);
            }
        }
        if push {
            let mirror = self.text(&[
                "config",
                "--type=bool",
                "--default=false",
                "--get",
                &format!("remote.{remote}.mirror"),
            ])?;
            ensure!(mirror.trim() == "false", i18n::ui().unsupported_mirror);
        }
        if matches!(op, SetUrl { .. }) || expected.is_some() {
            // An inherited push URL will be cleaned in the same config
            // entry. An independent push URL must still match the fetch URL
            // for a lease based on our remote-tracking ref to be valid.
            let opposite = self.single_remote_url(&remote, !push)?;
            let inherited = inline
                .as_ref()
                .is_some_and(|c| c.shared_push() && c.matches_original(&opposite));
            ensure!(
                inherited || (opposite == url && validate_url(&opposite).is_ok()),
                i18n::ui().fetch_and_push_urls_differ_verify_both
            );
            if matches!(op, SetUrl { .. }) {
                ensure!(
                    self.text(&["config", "--get-all", &format!("remote.{remote}.pushurl")])
                        .is_err(),
                    i18n::ui().separate_push_url
                );
            }
        }
        Ok((
            SyncPlan {
                op,
                remote,
                url,
                source,
                target,
                expected,
                publish_upstream,
            },
            inline,
        ))
    }

    fn verify_sync(&self, p: &SyncPlan) -> Result<()> {
        let (fresh, inline) = self.prepare_sync(p.op.clone())?;
        ensure!(
            inline.is_none() && &fresh == p,
            i18n::ui().sync_target_changed
        );
        Ok(())
    }

    pub fn save_sync_credentials(
        &self,
        login: SyncLogin,
        username: &str,
        password: &str,
    ) -> Result<ResumeSync> {
        let p = login.resume.plan();
        let (fresh, inline) = self.prepare_sync(p.op.clone())?;
        ensure!(
            &fresh == p && inline.as_ref() == (!login.confirmed()).then_some(&login.credentials),
            i18n::ui().sync_target_changed
        );
        // The config lock also protects the original URL, account and key.
        self.save_credentials(&login.credentials, username, password)?;
        self.verify_sync(p)?;
        Ok(*login.resume)
    }

    fn login_error(
        &self,
        p: &SyncPlan,
        error: anyhow::Error,
        next: fn(SyncPlan) -> ResumeSync,
    ) -> anyhow::Error {
        let reason = match error.downcast_ref::<Issue>() {
            Some(Issue::MissingLogin) => LoginReason::Missing,
            Some(Issue::InvalidLogin) => LoginReason::Rejected,
            _ => return error,
        };
        if !p.http() {
            return error;
        }
        let Ok(credentials) = self.sync_credential_target(&p.remote, p.is_push()) else {
            return error;
        };
        if !credentials.matches_original(&p.url) || self.verify_sync(p).is_err() {
            return anyhow::anyhow!(i18n::ui().sync_target_changed);
        }
        SyncLogin {
            reason,
            credentials,
            resume: Box::new(next(p.clone())),
        }
        .into()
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
        t.begin(i18n::ui().checking_local_and_remote_branches)?;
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
                    i18n::ui().fetching_remote_refs,
                )
                .map_err(|e| {
                    if t.is_background() {
                        e
                    } else {
                        self.login_error(p, e, ResumeSync::Retry)
                    }
                })?;
                i18n::fmt!(
                    fetched_from,
                    name,
                    if *tags {
                        i18n::ui().branches_and_tags
                    } else {
                        i18n::ui().branch
                    }
                )
            }
            SetUrl { url, .. } => {
                t.integrating()?;
                self.write(&["remote", "set-url", name, url], None)?;
                i18n::fmt!(updated_url_for, name)
            }
            Remove { .. } => {
                t.integrating()?;
                self.write(&["remote", "remove", name], None)?;
                i18n::fmt!(removed_remote_configuration_for, name)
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
                    i18n::ui().fetching_upstream,
                )
                .map_err(|e| self.login_error(p, e, ResumeSync::Retry))?;
                self.verify_sync(p)?;
                let fetched = self.sync_oid(&tracking)?;
                let counts = self.text(&[
                    "rev-list",
                    "--left-right",
                    "--count",
                    &format!("{}...{fetched}", p.source),
                ])?;
                let mut n = counts.split_whitespace().map(str::parse::<usize>);
                let ahead = n
                    .next()
                    .context(i18n::ui().cannot_determine_local_branch)??;
                let behind = n
                    .next()
                    .context(i18n::ui().cannot_determine_remote_branch)??;
                t.prepare_pull()?;
                if behind == 0 {
                    return Ok(SyncOutcome::Complete(i18n::fmt!(
                        local_branch_ahead_by_no_pull_needed,
                        ahead
                    )));
                }
                if ahead > 0 || defer_fast_forward {
                    let work = self.tracked_snapshot()?;
                    t.check_pull()?;
                    return Ok(SyncOutcome::Diverged(Divergence {
                        plan: Box::new(p.clone()),
                        fetched,
                        ahead,
                        behind,
                        preview: None,
                        work,
                    }));
                }
                t.integrating()?;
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
                i18n::fmt!(fast_forwarded_commits_from, upstream, behind)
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
                if p.http() {
                    // Only a dry run can prove that no update was sent. It
                    // contacts receive-pack (not the fetch URL), runs no
                    // pre-push hook and never sets tracking configuration.
                    let mut check = args.clone();
                    check.retain(|arg| *arg != "--set-upstream");
                    check.extend(["--dry-run", "--no-verify", "--", name, &spec]);
                    self.transmit(&check, t, i18n::ui().checking_push_login)
                        .map_err(|e| self.login_error(p, e, ResumeSync::Retry))
                        .and_then(|_| self.verify_sync(p))
                        .context(PushNotSent)?;
                }
                args.extend(["--", name, &spec]);
                // A late 401, even without progress output, is not proof of
                // rejection. A continuation may only read the original ref.
                self.transmit(&args, t, i18n::ui().pushing_objects)
                    .map_err(|e| self.login_error(p, e, ResumeSync::VerifyPush))?;
                i18n::fmt!(pushed_to, name, p.target)
            }
        };
        Ok(SyncOutcome::Complete(message))
    }
    pub fn verify_divergence(&self, d: &Divergence) -> Result<(String, String)> {
        let SyncRequest::Pull { branch, upstream } = &d.plan.op else {
            bail!(i18n::ui().pull_preview_missing)
        };
        self.verify_sync(&d.plan)?;
        let target = format!("refs/remotes/{upstream}");
        ensure!(
            self.sync_oid(&target)? == d.fetched,
            i18n::ui().upstream_changed_again_pull_again
        );
        Ok((branch.clone(), target))
    }
    // Bind the reviewed range to the exact endpoint and commits from fetch.
    pub fn preview_pull_rebase(&self, mut d: Divergence, c: &Cancel) -> Result<Divergence> {
        let (branch, target) = self.verify_divergence(&d)?;
        let plan = self.plan_rebase(branch, d.plan.source.clone(), &target, c)?;
        ensure!(
            plan.target_tip == d.fetched,
            i18n::ui().upstream_changed_during_preview_pull_again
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
                let plan = d
                    .preview()
                    .context(i18n::ui().preview_pull_rebase_range_first)?;
                return self.rebase_checked(plan, Some(&tracking));
            }
        };
        Ok(i18n::ui().upstream_integrated.into())
    }
    pub fn verify_push(&self, p: &SyncPlan, t: &Transfer) -> Result<String> {
        ensure!(
            p.is_push(),
            i18n::ui().only_confirmed_pushes_can_be_verified
        );
        ensure!(
            self.remote_address(&p.remote, true)? == p.url,
            i18n::ui().push_endpoint_changed
        );
        // ls-remote takes a URL here instead of the fetch remote name.
        // Refuse a second insteadOf expansion of the reviewed push URL.
        let read_url = self.text(&["ls-remote", "--get-url", "--", &p.url])?;
        ensure!(
            read_url.lines().eq([p.url.as_str()]),
            i18n::ui().push_endpoint_changed
        );
        let result = self.transmit(
            &["ls-remote", "--refs", "--", &p.url, &p.target],
            t,
            i18n::ui().verifying_remote_commit,
        )?;
        let output = std::str::from_utf8(&result)?;
        let found = output
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .find(|(_, r)| *r == p.target)
            .map(|(id, _)| id);
        match found {
            Some(id) if id == p.source => Ok(i18n::fmt!(verified_remote_at, id, p.target)),
            Some(id)
                if matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                bail!(i18n::fmt!(remote_oid_mismatch, id, p.source))
            }
            _ => bail!(i18n::ui().missing_remote_ref),
        }
    }
}

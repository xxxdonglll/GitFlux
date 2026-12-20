//! A per-worktree journal. Store only Git object identities, never content or authorization.
use super::{Action, Cancel, Divergence, Repository, Status};
use anyhow::{Context, Result, bail, ensure};
use git_model::{Integration, SyncRequest};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Protect,
    Integrate,
    Restore,
    Applying,
    Conflict,
    Index,
    Done,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub(super) struct Pull {
    pub id: String,
    pub branch: String,
    pub original: String,
    pub target: String,
    pub stash: Option<String>,
    pub rebase: bool,
    pub phase: Phase,
    pub integrated: Option<String>,
    pub operation_head: Option<String>,
    pub staged: Vec<String>,
}
fn oid(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|c| c.is_ascii_hexdigit())
}
impl Pull {
    fn prefix(&self) -> String {
        format!("refs/gitflux/pull/{}", self.id)
    }
    pub fn restoring(&self) -> bool {
        matches!(self.phase, Phase::Conflict | Phase::Applying | Phase::Index)
    }
}
pub(super) fn safe_path(root: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        !name.is_empty()
            && !name.contains(['\\', ':', '\0'])
            && name.split('/').all(|s| !s.is_empty()
                && !matches!(s, "." | "..")
                && !s.eq_ignore_ascii_case(".git")
                && !s.ends_with(['.', ' '])),
        "不支持的路径"
    );
    let mut path = root.to_owned();
    for part in name.split('/') {
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) => {
                ensure!(!meta.is_symlink(), "路径包含符号链接，已停止");
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        meta.file_attributes() & 0x400 == 0,
                        "路径包含重解析点，已停止"
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}
impl Repository {
    fn journal(&self) -> PathBuf {
        self.git.git_dir().join("gitflux-pull.json")
    }
    pub fn pull_pending(&self) -> bool {
        self.journal().try_exists().unwrap_or(true)
    }
    pub(super) fn pull_state(&self) -> Result<Pull> {
        let file = self.journal();
        ensure!(
            file.symlink_metadata()?.is_file() && file.metadata()?.len() < 8 * 1024 * 1024,
            "拉取记录无效"
        );
        let t: Pull = serde_json::from_slice(&fs::read(file)?)
            .map_err(|_| anyhow::anyhow!("拉取记录损坏，请核对恢复引用"))?;
        ensure!(
            t.id.len() <= 64
                && !t.id.is_empty()
                && t.id.bytes().all(|b| b.is_ascii_digit())
                && oid(&t.original)
                && oid(&t.target)
                && t.operation_head.as_deref().is_none_or(oid)
                && t.stash.as_deref().is_none_or(oid)
                && t.integrated.as_deref().is_none_or(oid),
            "拉取记录无效"
        );
        if t.phase != Phase::Done {
            for (suffix, id) in [("base", Some(&t.original)), ("work", t.stash.as_ref())] {
                if let Some(id) = id {
                    ensure!(
                        self.git
                            .text(&["rev-parse", "--verify", &format!("{}/{suffix}", t.prefix())])?
                            .trim()
                            == id,
                        "恢复引用已变化"
                    )
                }
            }
        }
        Ok(t)
    }
    pub(super) fn log_pull(&self, t: &Pull, new: bool) -> Result<()> {
        let mut f = tempfile::NamedTempFile::new_in(self.git.git_dir())?;
        f.write_all(&serde_json::to_vec(t)?)?;
        f.as_file().sync_all()?;
        if new {
            f.persist_noclobber(self.journal())?;
        } else {
            f.persist(self.journal())?;
        }
        Ok(())
    }
    pub(super) fn tracked(&self) -> Result<Status> {
        git_read::tracked_status(&self.git, &Cancel::default())
    }
    fn finish(&self, t: &mut Pull) -> Result<()> {
        if t.phase != Phase::Done {
            t.phase = Phase::Done;
            self.log_pull(t, false)?;
        }
        if !self
            .git
            .text(&["for-each-ref", "--format=%(objectname)", &t.prefix()])?
            .trim()
            .is_empty()
        {
            self.git
                .pull_refs(&t.prefix(), &t.original, t.stash.as_deref(), false)?;
        }
        fs::remove_file(self.journal())?;
        Ok(())
    }
    fn check_paths(&self, old: &str, other: &str) -> Result<()> {
        for name in self.git.changed_paths(old, other, true)? {
            let path = safe_path(self.path(), &name)?;
            ensure!(
                !path.try_exists()?,
                "新增路径 {name} 与本地文件冲突，原内容已保留"
            )
        }
        Ok(())
    }
    fn matches_work(&self, work: Option<&str>) -> Result<bool> {
        let actual = self.git.tracked_snapshot()?;
        match (work, actual) {
            (None, None) => Ok(true),
            (Some(a), Some(b)) => Ok(self.git.stash_identity(a)? == self.git.stash_identity(&b)?),
            _ => Ok(false),
        }
    }
    pub(super) fn integrate_guarded(&self, d: &Divergence, mode: Integration) -> Result<String> {
        let (branch, _) = self.git.verify_divergence(d)?;
        ensure!(
            mode != Integration::Rebase || d.preview().is_some(),
            "请先预览拉取变基范围"
        );
        let old = d.plan().source();
        let status = self.tracked()?;
        ensure!(
            status.conflicts == 0
                && status.operation.is_none()
                && status.head.as_deref() == Some(old)
                && status.branch == branch
                && self.matches_work(d.work())?,
            "拉取预览后工作区或分支发生变化，请重新拉取"
        );
        let mut paths = BTreeSet::new();
        for ch in status.staged.iter().chain(&status.unstaged) {
            let path = safe_path(self.path(), &ch.path)?;
            ensure!(
                !path.is_dir() && !(ch.code == 'D' && path.try_exists()?),
                "请先保护同名文件或子模块 {}",
                ch.path
            );
            if let Some(old_name) = &ch.old_path {
                ensure!(
                    !safe_path(self.path(), old_name)?.try_exists()?,
                    "重命名前的路径 {old_name} 仍有文件，请先手动保护"
                );
            }
            for p in ch.old_path.iter().chain(std::iter::once(&ch.path)) {
                safe_path(self.path(), p)?;
                paths.insert(p.clone());
            }
        }
        ensure!(
            paths.is_empty() == d.work().is_none(),
            "无法完整贮藏当前改动"
        );
        let mut t = Pull {
            id: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
                .to_string(),
            branch,
            original: old.into(),
            target: d.fetched().into(),
            stash: d.work().map(String::from),
            rebase: mode == Integration::Rebase,
            phase: Phase::Protect,
            integrated: None,
            operation_head: None,
            staged: vec![],
        };
        self.git.pull_refs(&t.prefix(), old, d.work(), true)?;
        if let Err(e) = self.log_pull(&t, true) {
            let _ = self.git.pull_refs(&t.prefix(), old, d.work(), false);
            return Err(e);
        }
        if let Some(id) = d.work() {
            ensure!(
                self.git.text(&["rev-parse", &format!("{id}^1")])?.trim() == old
                    && self.matches_work(Some(id))?,
                "本地修改已变化，停止拉取"
            );
            self.git.protect_clean(&paths)?;
        }
        ensure!(
            self.git.tracked_snapshot()?.is_none(),
            "工作区仍有修改，停止整合"
        );
        t.phase = Phase::Integrate;
        self.log_pull(&t, false)?;
        let result = self
            .check_paths(old, &t.target)
            .and_then(|_| self.git.integrate(d, mode));
        self.after_git(&mut t, result)
    }
    pub(super) fn verify_pull_op(&self, t: &Pull, s: &Status) -> Result<String> {
        let (op, target) = if t.rebase {
            ("rebase", "REBASE_HEAD")
        } else {
            ("merge", "MERGE_HEAD")
        };
        ensure!(
            s.operation.as_deref() == Some(op),
            "当前 Git 操作与拉取记录不一致"
        );
        let commit = self
            .git
            .text(&["rev-parse", "--verify", target])?
            .trim()
            .to_owned();
        if t.rebase {
            let path = self.git.git_dir().join("rebase-merge");
            ensure!(
                fs::read_to_string(path.join("orig-head"))?.trim() == t.original
                    && fs::read_to_string(path.join("onto"))?.trim() == t.target
                    && fs::read_to_string(path.join("head-name"))?.trim()
                        == format!("refs/heads/{}", t.branch),
                "变基目标已变化"
            );
            self.git
                .text(&["merge-base", "--is-ancestor", &commit, &t.original])?;
        } else {
            ensure!(
                commit == t.target
                    && s.head.as_deref() == Some(&t.original)
                    && s.branch == t.branch,
                "合并目标已变化"
            );
        }
        Ok(commit)
    }
    pub(super) fn staged_keys(s: &Status) -> Vec<String> {
        s.staged
            .iter()
            .zip(&s.index_entries)
            .map(|(f, entry)| format!("{entry} {} {}", f.code, f.path))
            .collect()
    }
    pub(super) fn after_git(&self, t: &mut Pull, result: Result<String>) -> Result<String> {
        let s = self.tracked()?;
        if s.operation.is_some() {
            if s.conflicts > 0 {
                t.operation_head = Some(self.verify_pull_op(t, &s)?);
                t.staged = Self::staged_keys(&s);
                self.log_pull(t, false)?;
                bail!(
                    "拉取遇到 {} 个冲突，可选择 AI 自动解决或手动处理",
                    s.conflicts
                )
            }
            return result.and_then(|_| anyhow::bail!("请完成当前 Git 操作"));
        }
        ensure!(
            s.branch == t.branch && s.conflicts == 0,
            "当前分支已改变，请核对恢复记录"
        );
        let head = s.head.context("无法核对本次整合结果")?;
        if head != t.original {
            self.git
                .text(&["merge-base", "--is-ancestor", &t.target, &head])
                .context("整合目标与历史不一致")?;
            if !t.rebase {
                self.git
                    .text(&["merge-base", "--is-ancestor", &t.original, &head])?;
            }
        }
        t.integrated = Some(head);
        if t.stash.is_none() {
            self.finish(t)?;
            return result;
        }
        t.phase = Phase::Restore;
        self.log_pull(t, false)?;
        let restored = self.restore(t)?;
        result.map(|msg| format!("{msg} · {restored}"))
    }
    fn restore(&self, t: &mut Pull) -> Result<String> {
        let s = self.tracked()?;
        ensure!(
            s.head == t.integrated && s.branch == t.branch && s.operation.is_none(),
            "拉取后的提交已变化，保留自动贮藏"
        );
        let id = t.stash.clone().context("未找到自动贮藏")?;
        if t.phase == Phase::Restore {
            ensure!(
                s.conflicts == 0 && s.staged.is_empty() && s.unstaged.is_empty(),
                "工作区另有改动，已保留自动贮藏"
            );
            self.check_paths(&t.original, &id)?;
            t.phase = Phase::Applying;
            self.log_pull(t, false)?;
            let result = self.git.restore_work(&id);
            let current = self.tracked()?;
            if current.conflicts > 0 {
                t.phase = Phase::Conflict;
                t.staged = Self::staged_keys(&current);
                self.log_pull(t, false)?;
                bail!("恢复本地修改遇到冲突。可用 AI 自动解决，或手动解决后恢复暂存范围")
            }
            result.context("恢复未完成。已保留自动贮藏，禁止重复应用")?;
        } else {
            ensure!(s.conflicts == 0, "请先解决剩余冲突");
            if t.phase == Phase::Applying {
                let head = t.integrated.as_deref().context("缺少整合结果")?;
                let (merged, conflicts) = self.git.merged_layer(&t.original, head, &id)?;
                ensure!(
                    conflicts.is_empty() && self.git.matches_layer(&merged, false, None)?,
                    "上次恢复被中断且工作区无法核验，请手动核对 {}/work，未重复应用",
                    t.prefix()
                );
            }
        }
        self.restore_staging(t)
    }
    pub(super) fn restore_staging(&self, t: &mut Pull) -> Result<String> {
        let head = t.integrated.as_deref().context("缺少已整合的提交")?;
        let s = self.tracked()?;
        ensure!(
            s.operation.is_none()
                && s.branch == t.branch
                && s.head == t.integrated
                && s.conflicts == 0,
            "恢复期间提交或冲突状态已变化"
        );
        let stash = t.stash.as_deref().context("缺少贮藏对象")?;
        let index = format!("{stash}^2");
        let staged = self.git.changed_paths(&t.original, &index, false)?;
        let unstaged = self.git.changed_paths(&index, stash, false)?;
        let affected: BTreeSet<_> = staged.union(&unstaged).cloned().collect();
        let (tree, ambiguous) = if staged.is_empty() {
            (head.to_string(), BTreeSet::new())
        } else {
            self.git.merged_layer(&t.original, head, &index)?
        };
        let modified = self.git.changed_paths(head, &tree, false)?;
        ensure!(
            modified.is_subset(&affected)
                && ambiguous.is_subset(&affected)
                && s.staged.iter().all(|f| affected.contains(&f.path)),
            "恢复中出现额外暂存或重命名，已保留备份"
        );
        // Only a conflicting partial stage loses its boundary. Fully staged resolutions stay staged.
        let fallback: BTreeSet<_> = ambiguous.intersection(&unstaged).cloned().collect();
        let restore: BTreeSet<_> = affected.difference(&ambiguous).cloned().collect();
        for path in ambiguous.difference(&fallback) {
            ensure!(
                s.staged.iter().any(|f| &f.path == path)
                    || !s.unstaged.iter().any(|f| &f.path == path),
                "请手动核对已解决文件 {path} 的暂存状态"
            );
        }
        let verified = || -> Result<bool> {
            Ok(self.git.matches_layer(&tree, true, Some(&restore))?
                && self.git.matches_layer(head, true, Some(&fallback))?)
        };
        ensure!(self.tracked()? == s, "恢复期间暂存状态已变化");
        if !verified()? {
            let before = Self::staged_keys(&s);
            ensure!(
                t.phase != Phase::Index || before == t.staged,
                "中断后暂存区已变化，保留恢复引用"
            );
            t.phase = Phase::Index;
            t.staged = before;
            self.log_pull(t, false)?;
            ensure!(self.tracked()? == s, "写入前仓库已变化");
            self.git.restore_index(&tree, &restore, head, &fallback)?;
            ensure!(verified()?, "暂存范围未能核实，已保留恢复引用");
        }
        let final_s = self.tracked()?;
        ensure!(
            final_s.head == t.integrated
                && final_s.branch == t.branch
                && final_s.conflicts == 0
                && final_s.operation.is_none(),
            "恢复后仓库状态不一致，已保留备份"
        );
        let message = if fallback.is_empty() {
            "已恢复本地修改和暂存状态".to_owned()
        } else {
            format!(
                "已恢复本地修改，以下文件全部退回未暂存：{}",
                fallback.into_iter().collect::<Vec<_>>().join("、")
            )
        };
        self.finish(t)?;
        Ok(message)
    }
    pub fn resume_pull(&self) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        let mut t = self.pull_state()?;
        self.clear_previews();
        match t.phase {
            Phase::Done => {
                self.finish(&mut t)?;
                Ok("已完成清理".into())
            }
            Phase::Protect if self.matches_work(t.stash.as_deref())? => {
                self.finish(&mut t)?;
                Ok("原工作区完整，已取消拉取".into())
            }
            Phase::Protect | Phase::Integrate => {
                self.after_git(&mut t, Ok("已核对整合结果".into()))
            }
            _ => self.restore(&mut t),
        }
    }
    /// Explicit recovery exit. Never replay a possibly partially applied stash.
    pub fn keep_pull_backup(&self, id: &str) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        let mut t = self.pull_state()?;
        let s = self.tracked()?;
        ensure!(
            id == t.id && s.operation.is_none() && s.conflicts == 0,
            "当前拉取或 Git 操作已变化"
        );
        let work = t
            .stash
            .clone()
            .context("本次未贮藏本地改动，请使用恢复入口")?;
        self.git.keep_work(&work)?;
        self.finish(&mut t)?;
        self.clear_previews();
        Ok(format!(
            "已将原始本地修改保存在贮藏列表（{}）。当前工作区和暂存区保持原样，不再自动恢复。",
            &work[..8]
        ))
    }
    pub(super) fn execute_with_pull(&self, op: &Action) -> Result<String> {
        if let Action::Pull { branch, upstream } = op {
            ensure!(
                !self.pull_pending()
                    && self.tracked()?.operation.is_none()
                    && self.tracked()?.conflicts == 0,
                "请先完成当前操作"
            );
            let plan = self.sync_plan(SyncRequest::Pull {
                branch: branch.clone(),
                upstream: upstream.clone(),
            })?;
            return match self.git.transfer_plan(&plan, &Default::default(), true)? {
                super::SyncOutcome::Complete(msg) => Ok(msg),
                super::SyncOutcome::Diverged(d) if d.counts().0 == 0 => {
                    self.integrate_guarded(&d, Integration::Merge)
                }
                _ => bail!("本地与上游已分叉，请选择整合方式"),
            };
        }
        if !self.pull_pending() {
            return self.git.apply(op);
        }
        let mut t = self.pull_state()?;
        match op {
            Action::Continue(_) | Action::Abort(_) | Action::Skip(_)
                if t.phase == Phase::Integrate =>
            {
                self.verify_pull_op(&t, &self.tracked()?)?;
                let result = self.git.advance_pull(op);
                self.after_git(&mut t, result)
            }
            Action::Resolve { .. } => {
                let before = self.tracked()?;
                if t.phase == Phase::Integrate {
                    self.verify_pull_op(&t, &before)?;
                } else {
                    ensure!(
                        t.restoring()
                            && before.operation.is_none()
                            && before.head == t.integrated
                            && before.branch == t.branch,
                        "恢复目标已改变"
                    );
                }
                let msg = self.git.apply(op)?;
                let after = self.tracked()?;
                if t.restoring() && after.conflicts == 0 {
                    self.restore_staging(&mut t)
                } else {
                    if Self::staged_keys(&before) == t.staged {
                        t.staged = Self::staged_keys(&after);
                        self.log_pull(&t, false)?;
                    }
                    Ok(msg)
                }
            }
            _ => self.git.apply(op),
        }
    }
}

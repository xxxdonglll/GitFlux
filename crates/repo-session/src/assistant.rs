use super::{
    Action, Cancel, Repository, Status,
    pull::{Phase, Pull, safe_path},
};
use ai_core::ModelProvider;
use anyhow::{Context, Result, bail, ensure};
use git_model::{Resolution, Unmerged};
use std::{collections::BTreeSet, fs, io::Write};

const CHANGED: &str = "等待期间仓库、文件或暂存状态已变化，已停止 AI 处理";
struct Input {
    file: Unmerged,
    disk: String,
    objects: [String; 3],
}
struct Round {
    state: Pull,
    status: Status,
    inputs: Vec<Input>,
}
impl Repository {
    pub fn generate_message(
        &self,
        status: &Status,
        amend: bool,
        model: &dyn ModelProvider,
        c: &Cancel,
    ) -> Result<ai::Summary> {
        let patch = {
            let _guard = self
                .lock
                .lock()
                .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
            git_read::verify_commit(&self.git, status)?;
            ensure!(amend || !status.staged.is_empty(), "没有已暂存的改动");
            let patch = self.git.staged_patch(status.head.as_deref(), amend, c)?;
            git_read::verify_commit(&self.git, status)?;
            patch
        };
        let result = ai::summarize(model, &patch, &|| c.cancelled())?;
        git_read::verify_commit(&self.git, status)?;
        ensure!(!c.cancelled(), "已停止生成");
        Ok(result)
    }
    pub fn active_pull(&self) -> Option<String> {
        if !self.pull_pending() {
            return None;
        }
        Some(self.pull_state().map(|t| t.id).unwrap_or_default())
    }
    fn conflict_input(&self, file: &Unmerged, c: &Cancel) -> Result<Input> {
        ensure!(
            file.modes
                .iter()
                .all(|m| matches!(m.as_str(), "100644" | "100755"))
                && file.modes[1] == file.modes[2],
            "请手工处理文件类型或删除冲突"
        );
        let path = safe_path(self.path(), &file.path)?;
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= 1024 * 1024 && !meta.permissions().readonly(),
            "需手动处理"
        );
        let disk = fs::read_to_string(path)?;
        let blob = |i: usize| -> Result<String> {
            Ok(String::from_utf8(self.git.query(
                &["cat-file", "blob", &file.stages[i]],
                c,
                1024 * 1024,
            )?)?)
        };
        Ok(Input {
            file: file.clone(),
            disk,
            objects: [blob(0)?, blob(1)?, blob(2)?],
        })
    }
    fn round(&self, id: &str, c: &Cancel) -> Result<Round> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        let state = self.pull_state()?;
        let status = self.tracked()?;
        ensure!(
            !c.cancelled()
                && state.id == id
                && status.conflicts > 0
                && status.conflicts <= 100
                && Self::staged_keys(&status) == state.staged,
            "冲突或暂存内容已改变，请手动核对本次拉取"
        );
        if state.phase == Phase::Conflict {
            ensure!(
                status.operation.is_none()
                    && status.head == state.integrated
                    && status.branch == state.branch,
                "恢复目标已改变"
            );
        } else {
            ensure!(
                state.phase == Phase::Integrate
                    && state.operation_head.as_deref()
                        == Some(&self.verify_pull_op(&state, &status)?),
                "操作目标已改变"
            );
        }
        let mut inputs = vec![];
        let mut budget = 0;
        for f in &status.unmerged {
            if c.cancelled() {
                bail!("AI 处理已停止")
            }
            if let Ok(data) = self.conflict_input(f, c) {
                budget += data.disk.len() + data.objects.iter().map(String::len).sum::<usize>();
                ensure!(budget <= 32 * 1024 * 1024, "冲突输入过大，请手动处理");
                inputs.push(data);
            }
        }
        Ok(Round {
            state,
            status,
            inputs,
        })
    }
    fn disk_matches(&self, f: &Input) -> Result<bool> {
        Ok(fs::read(safe_path(self.path(), &f.file.path)?)? == f.disk.as_bytes())
    }
    /// AI is allowed to replace only the spans from the checked-out diff3 markers.
    fn apply_round(
        &self,
        mut round: Round,
        results: Vec<Option<String>>,
        c: &Cancel,
    ) -> Result<(bool, String)> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        let mut current = self.tracked()?;
        ensure!(
            self.pull_state()? == round.state && current == round.status,
            "{CHANGED}"
        );
        for f in &round.inputs {
            ensure!(self.disk_matches(f)?, "{CHANGED}")
        }
        let mut done = vec![];
        let mut blocked: BTreeSet<_> = current.unmerged.iter().map(|f| f.path.clone()).collect();
        for (input, result) in round.inputs.iter().zip(results) {
            let Some(result) = result else { continue };
            let path = safe_path(self.path(), &input.file.path)?;
            let mut tmp =
                tempfile::NamedTempFile::new_in(path.parent().context("无效的文件目录")?)?;
            tmp.as_file()
                .set_permissions(path.metadata()?.permissions())?;
            tmp.write_all(result.as_bytes())?;
            tmp.as_file().sync_all()?;
            ensure!(
                current == self.tracked()?
                    && self.pull_state()? == round.state
                    && self.disk_matches(input)?,
                "{CHANGED}"
            );
            if !round.state.restoring() {
                ensure!(
                    Some(self.verify_pull_op(&round.state, &current)?)
                        == round.state.operation_head,
                    "{CHANGED}"
                );
            }
            ensure!(!c.cancelled(), "已停止，已处理 {} 个文件", done.len());
            tmp.persist(&path)?;
            ensure!(
                !c.cancelled()
                    && fs::read(&path)? == result.as_bytes()
                    && current == self.tracked()?,
                "写入后状态已变，请核对 {}",
                input.file.path
            );
            self.git.apply(&Action::Resolve {
                conflict: input.file.clone(),
                choice: Resolution::Mark,
                operation: current.operation.clone(),
                head: current.head.clone(),
            })?;
            self.clear_previews();
            let after = self.tracked()?;
            let others = |s: &Status| {
                s.staged
                    .iter()
                    .zip(s.index_entries.iter())
                    .filter(|(f, _)| f.path != input.file.path)
                    .map(|(f, id)| (f.clone(), id.clone()))
                    .collect::<Vec<_>>()
            };
            let unmerged = current
                .unmerged
                .iter()
                .filter(|u| *u != &input.file)
                .cloned()
                .collect::<Vec<_>>();
            ensure!(
                after.unmerged == unmerged
                    && others(&after) == others(&current)
                    && after.branch == current.branch
                    && after.operation == current.operation
                    && after.head == current.head
                    && fs::read(&path)? == result.as_bytes(),
                "{CHANGED}"
            );
            blocked.remove(&input.file.path);
            done.push(input.file.path.clone());
            current = after;
            round.state.staged = Self::staged_keys(&current);
            self.log_pull(&round.state, false)?;
        }
        ensure!(
            blocked.is_empty(),
            "已解决 {} 个文件。请手动处理剩余冲突：{}",
            done.len(),
            blocked.into_iter().collect::<Vec<_>>().join("、")
        );
        ensure!(
            !c.cancelled()
                && current.conflicts == 0
                && current == self.tracked()?
                && self.pull_state()? == round.state,
            "{CHANGED}"
        );
        let msg = if round.state.restoring() {
            self.restore_staging(&mut round.state)?
        } else {
            ensure!(
                Some(self.verify_pull_op(&round.state, &current)?) == round.state.operation_head,
                "{CHANGED}"
            );
            ensure!(!c.cancelled(), "AI 处理已停止");
            ensure!(
                !round.state.rebase || !current.staged.is_empty(),
                "本次变基将生成空提交，请手动核对后继续或跳过"
            );
            let result = self.git.advance_pull(&Action::Continue(
                current.operation.clone().context(CHANGED)?,
            ));
            if c.cancelled() && self.tracked()?.conflicts == 0 {
                bail!("已停止。Git 已结束本轮操作，可核对后继续恢复")
            }
            match self.after_git(&mut round.state, result) {
                Ok(m) => m,
                Err(_) if self.tracked()?.conflicts > 0 => return Ok((true, done.join("、"))),
                Err(e) => return Err(e),
            }
        };
        Ok((false, format!("{} · {msg}", done.join("、"))))
    }
    pub fn solve_pull(
        &self,
        id: &str,
        model: &dyn ModelProvider,
        c: &Cancel,
        progress: impl Fn(String),
    ) -> Result<String> {
        let mut history = vec![];
        let mut steps = BTreeSet::new();
        let mut remaining = 96;
        for _ in 0..32 {
            let round = self.round(id, c)?;
            let phase = if round.state.restoring() {
                "恢复本地修改"
            } else if round.state.rebase {
                "变基"
            } else {
                "合并"
            };
            ensure!(
                steps.insert((
                    phase,
                    round.state.operation_head.clone(),
                    round.status.head.clone()
                )),
                "冲突处理没有进展，已停止"
            );
            let mut results = Vec::new();
            for (i, input) in round.inputs.iter().enumerate() {
                ensure!(remaining > 0, "达到自动处理上限，请核对剩余冲突");
                remaining -= 1;
                progress(format!(
                    "{phase} · {}/{} · {}",
                    i + 1,
                    round.status.conflicts,
                    input.file.path
                ));
                let file = ai::ConflictText {
                    path: &input.file.path,
                    sides: if round.state.restoring() {
                        "left 是已整合的提交，right 是未提交的本地修改"
                    } else if round.state.rebase {
                        "left 是当前变基基线，right 是正在重放的本地提交"
                    } else {
                        "left 是本地提交，right 是远端提交"
                    },
                    current: &input.disk,
                    stages: input.objects.each_ref().map(String::as_str),
                };
                results.push(ai::resolve(model, &file, &|| c.cancelled())?);
            }
            let (more, summary) = self.apply_round(round, results, c)?;
            history.push(format!("{phase} · {summary}"));
            if !more {
                return Ok(history.join("\n"));
            }
        }
        bail!("本次自动解决达到 32 轮，现场已保留")
    }
}

use super::{
    Action, Cancel, Repository, Status,
    pull::{Phase, Pull, safe_path},
};
use ai_core::ModelProvider;
use anyhow::{Context, Result, bail, ensure};
use git_model::Unmerged;
use std::{collections::BTreeSet, fs, io::Write};
mod lookup;
mod transaction;
mod verification;
pub use verification::Verification;
struct WriteFile {
    name: String,
    old: String,
    new: String,
    conflict: bool,
}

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
            meta.is_file() && meta.len() <= 8 * 1024 * 1024 && !meta.permissions().readonly(),
            "需手动处理"
        );
        let disk = fs::read_to_string(path)?;
        ensure!(!ai::sensitive(&disk), "敏感或二进制文件");
        let blobs = self
            .git
            .snapshot_blobs(&file.stages.each_ref().map(String::as_str), c)?;
        let mut blobs = blobs.into_iter();
        let mut take = || -> Result<String> {
            let data = blobs.next().context(CHANGED)?;
            ensure!(data.len() <= 8 * 1024 * 1024, "文件超过读取上限");
            Ok(String::from_utf8(data)?)
        };
        Ok(Input {
            file: file.clone(),
            disk,
            objects: [take()?, take()?, take()?],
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
                && status.conflicts <= 512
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
        let mut ignored = BTreeSet::new();
        for chunk in status.unmerged.chunks(32) {
            ignored.extend(lookup::ignored(
                self,
                &chunk.iter().map(|u| u.path.as_str()).collect::<Vec<_>>(),
                c,
            )?);
        }
        for f in &status.unmerged {
            if !lookup::allowed(&f.path) || ignored.contains(&f.path) {
                continue;
            }
            if c.cancelled() {
                bail!("AI 处理已停止")
            }
            if let Ok(data) = self.conflict_input(f, c) {
                budget += data.disk.len() + data.objects.iter().map(String::len).sum::<usize>();
                ensure!(budget <= 64 * 1024 * 1024, "冲突输入过大，请手动处理");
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
    fn apply_round(
        &self,
        round: &Round,
        writes: &[WriteFile],
        library: &lookup::Library<'_>,
        notes: &[String],
        c: &Cancel,
    ) -> Result<(bool, String)> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        ensure!(
            self.pull_state()? == round.state && self.tracked()? == round.status,
            "{CHANGED}"
        );
        for f in &round.inputs {
            ensure!(self.disk_matches(f)?, "{CHANGED}")
        }
        if !round.state.restoring() {
            ensure!(
                Some(self.verify_pull_op(&round.state, &round.status)?)
                    == round.state.operation_head,
                "{CHANGED}"
            )
        }
        let summary = format!(
            "{} · {}",
            writes
                .iter()
                .map(|f| if f.conflict {
                    f.name.clone()
                } else {
                    format!("关联修复 {}", f.name)
                })
                .collect::<Vec<_>>()
                .join("、"),
            notes.join(" · ")
        );
        ensure!(!writes.is_empty(), "没有可安全自动解决的冲突。{summary}");
        let current = transaction::apply(self, round, writes, library, c)?;
        let mut state = round.state.clone();
        state.staged = Self::staged_keys(&current);
        ensure!(
            current.conflicts == 0,
            "已处理 {summary}。请手动处理剩余冲突"
        );
        ensure!(
            !c.cancelled() && current == self.tracked()? && self.pull_state()? == state,
            "{CHANGED}"
        );
        let msg = if state.restoring() {
            self.restore_staging(&mut state)?
        } else {
            ensure!(
                Some(self.verify_pull_op(&state, &current)?) == state.operation_head,
                "{CHANGED}"
            );
            ensure!(!c.cancelled(), "AI 处理已停止");
            ensure!(
                !state.rebase || !current.staged.is_empty(),
                "本次变基将生成空提交，请手动核对后继续或跳过"
            );
            let result = self.git.advance_pull(&Action::Continue(
                current.operation.clone().context(CHANGED)?,
            ));
            if c.cancelled() && self.tracked()?.conflicts == 0 {
                bail!("已停止。Git 已结束本轮操作，可核对后继续恢复")
            }
            match self.after_git(&mut state, result) {
                Ok(m) => m,
                Err(_) if self.tracked()?.conflicts > 0 => return Ok((true, summary)),
                Err(e) => return Err(e),
            }
        };
        Ok((false, format!("{summary} · {msg}")))
    }
    pub fn solve_pull(
        &self,
        id: &str,
        model: &dyn ModelProvider,
        c: &Cancel,
        progress: impl Fn(String),
    ) -> Result<String> {
        self.solve_checked(id, model, c, progress, &Verification::default())
    }
    pub fn solve_checked(
        &self,
        id: &str,
        model: &dyn ModelProvider,
        c: &Cancel,
        progress: impl Fn(String),
        checks: &Verification,
    ) -> Result<String> {
        let mut history = vec![];
        let mut steps = BTreeSet::new();
        let mut usage = ai::Usage::default();
        let started = std::time::Instant::now();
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
            let report = |s: String| progress(format!("{phase} · {s}"));
            let mut library = lookup::Library::new(self, &round, c);
            let files = round
                .inputs
                .iter()
                .map(|input| ai::ConflictText {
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
                })
                .collect::<Vec<_>>();
            let mut solver = ai::Solver {
                model,
                stop: &|| c.cancelled() || started.elapsed().as_secs() >= 1800,
                progress: &report,
                usage: &mut usage,
            };
            let mut plan = solver.solve(&files, |q| library.query(q))?;
            let mut writes = library.repairs(&plan.edits)?;
            for (input, result) in round.inputs.iter().zip(plan.resolved) {
                if let Some(new) = result {
                    writes.push(WriteFile {
                        name: input.file.path.clone(),
                        old: input.disk.clone(),
                        new,
                        conflict: true,
                    });
                }
            }
            for file in &round.status.unmerged {
                if !round
                    .inputs
                    .iter()
                    .any(|input| input.file.path == file.path)
                {
                    plan.notes.push(format!(
                        "{} 需手动处理（敏感、忽略、过大或特殊类型）",
                        file.path
                    ));
                }
            }
            report("核对修改范围和文件内容…".into());
            if !writes.is_empty() {
                ensure!(
                    !plan.require_test || checks.checker.is_some(),
                    "本次可能改变单位或关键行为，需要项目验证。请在设置中授权本仓库的验证程序，或手动核对冲突"
                );
                let result = checks.run(self, &round, &writes, plan.verify, c, &report)?;
                plan.notes.push(result);
            }
            let (more, summary) = self.apply_round(&round, &writes, &library, &plan.notes, c)?;
            history.push(format!("{phase} · {summary}"));
            if !more {
                let metering = if usage.metered == usage.requests {
                    format!("{} tokens", usage.tokens)
                } else {
                    format!(
                        "已计量 {}/{} 次，共 {} tokens",
                        usage.metered, usage.requests, usage.tokens
                    )
                };
                history.push(format!(
                    "{} 次请求 · {} KiB · {metering} · {:.1} 秒",
                    usage.requests,
                    usage.bytes.div_ceil(1024),
                    started.elapsed().as_secs_f32()
                ));
                return Ok(history.join("\n"));
            }
        }
        bail!("本次自动解决达到 32 轮，现场已保留")
    }
}

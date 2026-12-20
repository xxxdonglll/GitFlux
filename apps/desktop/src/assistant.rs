//! Async requests are scoped to the current desktop session. No persistent AI consent.
use super::*;
use ai_deepseek::{DeepSeek, Profile};
use native::credentials::Vault;

pub(super) fn profile(ai: &native::AiPreferences) -> anyhow::Result<Profile> {
    Profile::from_ids(ai.model.as_deref(), ai.reasoning_effort.as_deref())
}
fn provider(
    ai: &native::AiPreferences,
    stop: &Cancel,
) -> anyhow::Result<Box<dyn ai_core::ModelProvider>> {
    if let Some(chat) = ai.subscription() {
        let choice = chat
            .choices
            .get(&chat.account)
            .ok_or_else(|| anyhow::anyhow!("请在设置 → AI 中登录 ChatGPT 并选择模型"))?;
        return Ok(Box::new(ai_chatgpt::ChatGpt::connect(
            &chat.account,
            choice.clone(),
            &|| stop.cancelled(),
        )?));
    }
    Ok(Box::new(DeepSeek::connect(&Vault, profile(ai)?)?))
}
struct Candidate {
    target: Arc<Status>,
    amend: bool,
    draft: String,
    answer: ai::Summary,
    arrived: bool,
}
#[derive(Default)]
pub(super) struct State {
    pub pull: Option<String>,
    job: Option<Cancel>,
    solving: bool,
    progress: String,
    inserted: Option<String>,
    candidate: Option<Candidate>,
}
impl State {
    pub fn active(&self) -> bool {
        self.job.is_some()
    }
}
fn may_insert(now: &str, at_request: &str, previous: Option<&str>, composing: bool) -> bool {
    !composing && now == at_request && (now.trim().is_empty() || Some(now) == previous)
}
impl Desktop {
    pub(super) fn cancel_ai(&mut self) {
        if let Some(c) = self.ai.job.take() {
            c.cancel()
        }
        self.ai.candidate = None;
        self.ai.inserted = None;
    }
    pub(super) fn recheck_message(&mut self) {
        if self.ai.candidate.as_ref().is_some_and(|v| {
            v.amend != self.amend.is_some() || !v.target.same_commit_target(&self.status)
        }) {
            self.ai.candidate = None;
        }
    }
    fn generate_message(&mut self, cx: &mut Context<Self>) {
        if self.ai.solving {
            return;
        }
        if let Some(job) = self.ai.job.take() {
            job.cancel();
            self.info("已取消生成，已发出的请求仍可能计费");
            cx.notify();
            return;
        }
        if !self.can_commit() || !self.status_current || self.form.is_some() {
            return;
        }
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let amend = self.amend.is_some();
        let draft = self.draft.read(cx).value().to_string();
        let target = self.status.clone();
        let selection = self.prefs.ai.clone();
        let token = Cancel::default();
        let c = token.clone();
        self.ai.job = Some(token.clone());
        self.ai.candidate = None;
        self.info("正在根据拟提交的改动生成说明…");
        engine::worker(
            cx,
            move || {
                let model = provider(&selection, &c)?;
                let answer = repo.generate_message(&target, amend, model.as_ref(), &c)?;
                Ok(Candidate {
                    target,
                    amend,
                    draft,
                    answer,
                    arrived: true,
                })
            },
            move |s, r, cx| {
                if token.cancelled() {
                    return;
                }
                s.ai.job = None;
                match r {
                    Ok(v)
                        if v.amend == s.amend.is_some()
                            && v.target.same_commit_target(&s.status)
                            && !s.busy =>
                    {
                        s.ai.candidate = Some(v)
                    }
                    Ok(_) => s.fail("仓库或提交目标已改变，已丢弃生成结果"),
                    Err(e) => s.fail(e),
                }
                cx.notify()
            },
        );
        cx.notify();
    }
    pub(super) fn receive_message(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() || self.busy || !self.status_current || self.page != Page::Files {
            return;
        }
        let Some(v) = self.ai.candidate.as_mut().filter(|v| v.arrived) else {
            return;
        };
        v.arrived = false;
        let field = self.draft.read(cx);
        let fill = may_insert(
            &field.value(),
            &v.draft,
            self.ai.inserted.as_deref(),
            field.is_composing(),
        );
        let msg = v.answer.message.clone();
        let omitted = v.answer.omitted.len();
        if fill {
            self.draft.update(cx, |d, c| d.set_value(msg.clone(), w, c));
            self.ai.inserted = Some(msg);
            self.info(if omitted == 0 {
                "AI 说明已填入，请检查后提交".into()
            } else {
                format!("已生成说明，排除 {omitted} 个文件。点击「查看结果」核对")
            });
        } else {
            self.info("已保留当前草稿，点击「查看结果」选择是否采用 AI 说明")
        }
    }
    fn show_candidate(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.ai.candidate.as_ref() else {
            return;
        };
        if self.busy || self.draft.read(cx).is_composing() {
            return;
        }
        let mut prompt = v.answer.message.clone();
        if !v.answer.omitted.is_empty() {
            prompt.push_str(&format!(
                "\n\n以下 {} 项未发送（敏感、二进制、特殊类型或超过上限）\n{}",
                v.answer.omitted.len(),
                v.answer.omitted.join("\n")
            ));
        }
        self.form = Some(Form {
            id: "ai-candidate",
            title: "使用后将替换当前提交说明".into(),
            prompt,
            fields: vec![],
            action: None,
        });
        cx.notify()
    }
    pub(super) fn adopt_message(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.recheck_message();
        if !self.status_current || self.draft.read(cx).is_composing() || self.busy {
            return;
        }
        let Some(v) = self.ai.candidate.as_ref() else {
            return self.fail("生成结果已经过期");
        };
        let msg = v.answer.message.clone();
        self.draft.update(cx, |d, c| d.set_value(msg.clone(), w, c));
        self.ai.inserted = Some(msg);
        cx.notify()
    }
    pub(super) fn ai_draft_buttons(&self, cx: &mut Context<Self>) -> Div {
        let waiting = self.ai.active() && !self.ai.solving;
        let enabled = waiting || self.can_commit() && self.status_current;
        row()
            .gap(px(5.))
            .when(self.prefs.ai.subscription().is_some(), |row| {
                row.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(palette().muted))
                        .child("ChatGPT"),
                )
            })
            .when(self.ai.candidate.is_some(), |r| {
                r.child(
                    button("ai-view", "查看结果", false)
                        .h(px(23.))
                        .px(px(7.))
                        .on_click(cx.listener(|s, _, _, cx| s.show_candidate(cx))),
                )
            })
            .child(
                button(
                    "ai-generate",
                    if waiting {
                        "取消生成"
                    } else {
                        "AI 生成说明"
                    },
                    false,
                )
                .h(px(23.))
                .px(px(7.))
                .when(!enabled, |b| b.opacity(0.45))
                .on_click(cx.listener(|s, _, _, cx| s.generate_message(cx))),
            )
    }
    pub(super) fn ai_pull_buttons(&self, cx: &mut Context<Self>) -> Div {
        let mut group = row().gap(px(7.));
        if self.ai.solving {
            return group
                .child(ellipsis(self.ai.progress.clone()).max_w(px(245.)))
                .child(
                    button("ai-stop", "停止", false).on_click(cx.listener(|s, _, _, cx| {
                        if let Some(job) = &s.ai.job {
                            job.cancel()
                        }
                        s.ai.progress = "正在停止…".into();
                        cx.notify();
                    })),
                );
        }
        if self.status.conflicts > 0 {
            group =
                group
                    .child(div().text_size(px(12.)).child(
                        if self.prefs.ai.subscription().is_some() {
                            "冲突全文及关联代码将发至 ChatGPT（含未提交）"
                        } else {
                            "冲突全文及关联代码将发至 DeepSeek（含未提交）"
                        },
                    ))
                    .child(
                        button("ai-solve", "AI 自动解决", true)
                            .on_click(cx.listener(|s, _, _, cx| s.run_pull_task(true, cx))),
                    );
        } else if self.status.operation.is_none() {
            group = group
                .child(
                    button("pull-resume", "恢复本地修改", true)
                        .on_click(cx.listener(|s, _, _, cx| s.run_pull_task(false, cx))),
                )
                .child(
                    button("pull-keep", "保留为贮藏…", false)
                        .on_click(cx.listener(|s, _, _, cx| s.ask_keep_backup(cx))),
                );
        }
        group
    }
    fn ask_keep_backup(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.form = Some(Form {
            id: "pull-keep",
            title: "将原始修改保留为贮藏？".into(),
            prompt: concat!(
                "将拉取前的原始修改保存在贮藏列表，结束本次恢复。",
                "现有工作区和暂存区保持原样。以后应用该贮藏前，请先核对已经恢复的部分。"
            )
            .into(),
            action: None,
            fields: vec![],
        });
        cx.notify();
    }
    pub(super) fn keep_backup(&mut self, cx: &mut Context<Self>) {
        let (Some(repo), Some(id)) = (self.repo.clone(), self.ai.pull.clone()) else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        engine::worker(
            cx,
            move || repo.keep_pull_backup(&id),
            |s, r, cx| {
                s.busy = false;
                match r {
                    Ok(m) => s.info(m),
                    Err(e) => s.fail(e),
                }
                s.refresh(true, cx)
            },
        )
    }
    fn run_pull_task(&mut self, solve: bool, cx: &mut Context<Self>) {
        if self.busy || self.form.is_some() || !self.status_current {
            return;
        }
        let (Some(repo), Some(id)) = (self.repo.clone(), self.ai.pull.clone()) else {
            return;
        };
        self.cancel_ai();
        self.busy = true;
        self.ai.solving = solve;
        self.ai.progress = "正在核对冲突…".into();
        let c = Cancel::default();
        self.ai.job = Some(c.clone());
        let (tx, rx) = async_channel::unbounded::<String>();
        let checks = self
            .prefs
            .projects
            .get(repo.path())
            .filter(|p| p.trusted)
            .map(|p| repo_session::Verification {
                checker: (!p.ai_check.as_os_str().is_empty()).then(|| p.ai_check.clone()),
                unity: (!p.unity_merge.as_os_str().is_empty()).then(|| p.unity_merge.clone()),
            })
            .unwrap_or_default();
        let selection = self.prefs.ai.clone();
        let epoch = self.epoch.repo;
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = rx.recv().await {
                let _ = this.update(cx, |s, cx| {
                    if s.epoch.repo == epoch && s.ai.solving {
                        s.ai.progress = msg;
                        cx.notify()
                    }
                });
            }
        })
        .detach();
        engine::worker(
            cx,
            move || {
                if solve {
                    let model = provider(&selection, &c)?;
                    repo.solve_checked(
                        &id,
                        model.as_ref(),
                        &c,
                        |s| {
                            let _ = tx.try_send(s);
                        },
                        &checks,
                    )
                } else {
                    repo.resume_pull()
                }
            },
            move |s, out, cx| {
                if s.epoch.repo != epoch {
                    return;
                }
                s.busy = false;
                s.ai.job = None;
                s.ai.solving = false;
                s.browser.checked.clear();
                match out {
                    Ok(msg) => {
                        s.info("已处理本次拉取，请检查修改");
                        s.form = Some(Form {
                            id: "about",
                            title: "拉取处理结果".into(),
                            prompt: format!(
                                "{msg}\n\n请检查文件差异和提交历史，确认业务逻辑正确。"
                            ),
                            fields: vec![],
                            action: None,
                        });
                    }
                    Err(e) => {
                        s.fail(format!("{e:#}"));
                        s.form = Some(Form {
                            id: "about",
                            title: "拉取处理已暂停".into(),
                            prompt: format!(
                                "{e:#}\n\n保留当前 Git 现场与恢复记录，可手动处理。停止 AI 不会中止 Git 操作。"
                            ),
                            fields: vec![],
                            action: None,
                        })
                    }
                }
                s.refresh(true, cx)
            },
        );
        cx.notify()
    }
}
#[cfg(test)]
mod tests {
    use super::may_insert;
    #[test]
    fn never_replace_manual_or_composing_draft() {
        assert!(may_insert("", "", None, false));
        assert!(may_insert("AI", "AI", Some("AI"), false));
        assert!(!may_insert("AI+", "AI", Some("AI"), false));
        assert!(!may_insert("手写", "手写", None, false));
        assert!(!may_insert("", "", None, true));
    }
}

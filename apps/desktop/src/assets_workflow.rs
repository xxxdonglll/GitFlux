use super::*;
use git_model::Workflow;

impl Desktop {
    pub(super) fn inspect_assets(&mut self, kind: Workflow, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        self.busy = true;
        self.info("正在核对当前版本与本地文件…");
        self.workflow = None;
        engine::worker(
            cx,
            move || repo.workflow_plan(kind, &Cancel::default()),
            move |s, result, _| {
                s.busy = false;
                match result {
                    Err(e) => s.fail(format!("{e:#}")),
                    Ok(plan) => {
                        let prompt = workflows::describe(
                            kind,
                            plan.count(),
                            plan.pending(),
                            plan.dirty(),
                            &plan.examples(),
                        );
                        let confirm = !plan.dirty() && plan.pending() > 0;
                        s.info("检查完成");
                        s.form = Some(Form {
                            id: if confirm { "workflow" } else { "about" },
                            title: match kind {
                                Workflow::Lfs => "拉取 Git LFS 对象",
                                Workflow::Submodules => "递归更新子模块",
                            }
                            .into(),
                            prompt,
                            fields: vec![],
                            action: None,
                        });
                        if confirm {
                            s.workflow = Some(plan)
                        }
                    }
                }
            },
        );
    }
    pub(super) fn update_assets(&mut self, cx: &mut Context<Self>) {
        let (Some(repo), Some(plan)) = (self.repo.clone(), self.workflow.take()) else {
            return;
        };
        let task = self.start_transfer(cx);
        engine::worker(
            cx,
            move || repo.update_workflow(&plan, &task),
            |s, result, cx| {
                s.sync.task = None;
                s.busy = false;
                s.refresh(true, cx);
                match result {
                    Ok(info) => s.info(info),
                    Err(e) => s.fail(format!("{e:#}")),
                }
            },
        );
    }
}

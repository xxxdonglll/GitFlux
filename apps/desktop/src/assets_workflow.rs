use super::*;
use git_model::Workflow;

impl Desktop {
    pub(super) fn inspect_assets(&mut self, kind: Workflow, cx: &mut Context<Self>) {
        self.inspect_scoped(kind, None, cx);
    }
    pub(super) fn inspect_submodule(&mut self, path: String, cx: &mut Context<Self>) {
        self.inspect_scoped(Workflow::Submodules, Some(path), cx);
    }
    fn inspect_scoped(&mut self, kind: Workflow, path: Option<String>, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let single = path.is_some();
        let epoch = self.epoch.repo;
        self.busy = true;
        self.info(i18n::ui().checking_version_and_local_files);
        self.workflow = None;
        engine::worker(
            cx,
            move || match path {
                Some(path) => repo.submodule_plan(&path, &Cancel::default()),
                None => repo.workflow_plan(kind, &Cancel::default()),
            },
            move |s, result, _| {
                if epoch != s.epoch.repo {
                    return;
                }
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
                            single,
                        );
                        let confirm = !plan.dirty() && plan.pending() > 0;
                        s.info(i18n::ui().checks_complete);
                        s.form = Some(Form {
                            id: if confirm { "workflow" } else { "about" },
                            title: match kind {
                                Workflow::Lfs => i18n::ui().pull_git_lfs_objects,
                                Workflow::Submodules if single => i18n::ui().module_update_one,
                                Workflow::Submodules => i18n::ui().update_submodules_recursively,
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

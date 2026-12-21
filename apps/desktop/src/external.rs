use super::*;

pub(super) enum Launch {
    Edit(String),
    Compare(Change, String, Option<String>),
    Merge(git_model::Unmerged),
}

impl Desktop {
    pub(super) fn request_external(&mut self, id: &str, file: Change, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.as_ref() else {
            return;
        };
        if self.busy || self.form.is_some() {
            return;
        }
        let path = file.path.clone();
        if let Some(c) = self.status.unmerged.iter().find(|c| c.path == path)
            && ((id == "edit-current" && !c.editable())
                || (id == "merge-external" && !c.mergeable()))
        {
            return self.fail(i18n::ui().unsupported_conflict_tool);
        }
        let tools = &self.prefs.tools;
        let (action, label, program) = match id {
            "edit-current" => (
                Launch::Edit(path.clone()),
                i18n::ui().edit_working_file,
                &tools.editor,
            ),
            "diff-external" => {
                let revision = self
                    .stash
                    .as_ref()
                    .map(|e| e.revision_for(&file).to_owned())
                    .or_else(|| self.timeline.selected().map(|c| c.id.clone()))
                    .unwrap_or_default();
                (
                    Launch::Compare(file, revision, self.compare_base.clone()),
                    i18n::ui().compare_temporary_copies,
                    &tools.diff,
                )
            }
            "merge-external" => {
                let Some(conflict) = self
                    .status
                    .unmerged
                    .iter()
                    .find(|c| c.path == path)
                    .cloned()
                else {
                    return self.fail(i18n::ui().select_an_unresolved_file);
                };
                (
                    Launch::Merge(conflict),
                    i18n::ui().write_the_result_to_the_working_file,
                    &tools.merge,
                )
            }
            _ => return,
        };
        if id != "edit-current" && program.as_os_str().is_empty() {
            return self.fail(i18n::ui().set_the_executable_and_arguments_in_tools);
        }
        self.external = Some(action);
        if id != "merge-external" && self.prefs.trusted(repo.path()) {
            return self.launch_external(cx);
        }
        let exe = if program.as_os_str().is_empty() {
            i18n::ui().default_editor.into()
        } else {
            program.display().to_string()
        };
        self.form = Some(Form {
            id: "external",
            title: i18n::ui().launch_external_tool.into(),
            prompt: i18n::fmt!(launch_tool_prompt, label, path, exe, repo.path().display()),
            fields: vec![],
            action: None,
        });
        cx.notify()
    }
    pub(super) fn launch_external(&mut self, cx: &mut Context<Self>) {
        let (Some(repo), Some(action)) = (self.repo.clone(), self.external.take()) else {
            return;
        };
        let tools = self.prefs.tools.clone();
        self.busy = true;
        self.info(i18n::ui().external_tool_running);
        engine::worker(
            cx,
            move || match action {
                Launch::Edit(path) => {
                    tools.edit(repo.path(), &path)?;
                    Ok(i18n::ui().editor_launched.into())
                }
                Launch::Compare(file, revision, base) => {
                    let input = repo.compare_inputs(&file, &revision, base.as_deref())?;
                    tools.compare(&input.files[0], &input.files[1])?;
                    Ok(i18n::ui().external_comparison_finished.into())
                }
                Launch::Merge(conflict) => {
                    let input = repo.merge_inputs(&conflict)?;
                    let merged = native::work_file(repo.path(), &conflict.path)?;
                    let result =
                        tools.merge(&input.files[0], &input.files[1], &input.files[2], &merged);
                    let status = repo.status(&Cancel::default())?;
                    result?;
                    Ok(if status.unmerged.iter().any(|f| f.path == conflict.path) {
                        i18n::ui().external_conflict_remains.to_string()
                    } else {
                        i18n::ui().index_checked_file_resolved.to_string()
                    })
                }
            },
            |s, result, cx| {
                s.busy = false;
                s.refresh(true, cx);
                match result {
                    Ok(msg) => s.info(msg),
                    Err(e) => s.fail(format!("{e:#}")),
                }
            },
        )
    }
}

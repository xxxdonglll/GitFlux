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
            return self.fail("此冲突类型不适用该外部工具，请从冲突面板选择处理方式");
        }
        let tools = &self.prefs.tools;
        let (action, label, program) = match id {
            "edit-current" => (Launch::Edit(path.clone()), "编辑工作区文件", &tools.editor),
            "diff-external" => {
                let revision = self
                    .stash
                    .as_ref()
                    .map(|e| e.revision_for(&file).to_owned())
                    .or_else(|| self.timeline.selected().map(|c| c.id.clone()))
                    .unwrap_or_default();
                (
                    Launch::Compare(file, revision, self.compare_base.clone()),
                    "比较两个临时副本",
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
                    return self.fail("请选择尚未解决的冲突文件");
                };
                (
                    Launch::Merge(conflict),
                    "将合并结果写入工作文件，退出后请核对并手动标记解决",
                    &tools.merge,
                )
            }
            _ => return,
        };
        if id != "edit-current" && program.as_os_str().is_empty() {
            return self.fail("请在「工具 → 选项 → 外部工具」指定程序和参数");
        }
        self.external = Some(action);
        if id != "merge-external" && self.prefs.trusted(repo.path()) {
            return self.launch_external(cx);
        }
        let exe = if program.as_os_str().is_empty() {
            "默认编辑器".into()
        } else {
            program.display().to_string()
        };
        self.form = Some(Form {
            id: "external",
            title: "确认启动外部工具".into(),
            prompt: format!(
                "{label}\n\n仓库  {}\n文件  {path}\n程序  {exe}\n\n请仅对可信内容执行。此次确认不会更改仓库信任设置。",
                repo.path().display()
            ),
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
        self.info("正在使用外部工具…");
        engine::worker(
            cx,
            move || match action {
                Launch::Edit(path) => {
                    tools.edit(repo.path(), &path)?;
                    Ok("已启动编辑器".into())
                }
                Launch::Compare(file, revision, base) => {
                    let input = repo.compare_inputs(&file, &revision, base.as_deref())?;
                    tools.compare(&input.files[0], &input.files[1])?;
                    Ok("已结束外部比较".into())
                }
                Launch::Merge(conflict) => {
                    let input = repo.merge_inputs(&conflict)?;
                    let merged = native::work_file(repo.path(), &conflict.path)?;
                    let result =
                        tools.merge(&input.files[0], &input.files[1], &input.files[2], &merged);
                    let status = repo.status(&Cancel::default())?;
                    result?;
                    Ok(if status.unmerged.iter().any(|f| f.path == conflict.path) {
                        "文件仍有冲突，请核对工作文件并手动标记解决".to_string()
                    } else {
                        "已核对索引，该文件已无冲突".to_string()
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

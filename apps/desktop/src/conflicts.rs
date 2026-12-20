use super::*;
use git_model::Resolution;

fn side_text(file: &git_model::Unmerged, i: usize, label: &str) -> String {
    match file.modes[i].as_str() {
        "000000" => format!("{label}（删除）"),
        "120000" => format!("{label}（符号链接）"),
        "160000" => format!(
            "{label}（子模块 {}）",
            file.stages[i].chars().take(8).collect::<String>()
        ),
        _ => label.into(),
    }
}

impl Desktop {
    pub fn conflict_action(&mut self, path: &str, action: &str, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(conflict) = self
            .status
            .unmerged
            .iter()
            .find(|x| x.path == path)
            .cloned()
        else {
            self.fail("此文件已无冲突，请刷新列表");
            return;
        };
        if matches!(action, "edit" | "merge-tool") {
            if let Some(file) = self
                .status
                .unstaged
                .iter()
                .find(|f| f.path == path)
                .cloned()
            {
                self.request_external(
                    if action == "edit" {
                        "edit-current"
                    } else {
                        "merge-external"
                    },
                    file,
                    cx,
                );
            }
            return;
        }
        let labels = refs::conflict_labels(self.status.operation.as_deref());
        let (choice, description) = match action {
            "ours" => (Resolution::Ours, labels[0]),
            "theirs" => (Resolution::Theirs, labels[1]),
            "mark" => (Resolution::Mark, "当前工作区内容"),
            _ => return,
        };
        let idx = if choice == Resolution::Ours { 1 } else { 2 };
        let description = if choice == Resolution::Mark {
            description.to_owned()
        } else {
            side_text(&conflict, idx, description)
        };
        let warning = if conflict.gitlink() {
            if choice == Resolution::Mark {
                "只记录已检出子模块的当前 HEAD。请确认已在子模块内提交合并结果，未提交的改动不会写入父仓库。"
            } else if conflict.modes[idx] == "000000" {
                "只从父仓库索引移除子模块引用，保留目录和本地改动。请另行核对 .gitmodules。"
            } else {
                "只记录所选子模块提交，保留子模块目录与本地改动。请在确认安全后自行同步子模块。"
            }
        } else if choice == Resolution::Mark && conflict.symlink() {
            "仅暂存实际符号链接或删除状态。在 Windows 上若链接显示为文本，请直接采用一侧。"
        } else if choice == Resolution::Mark {
            "请先保存编辑并确认已移除冲突标记。将按当前文件或删除状态暂存。"
        } else if conflict.modes[idx] == "000000" {
            "该侧已删除文件。将删除工作区的该文件并暂存删除。"
        } else if conflict.modes[idx] == "120000" {
            "用所选链接覆盖工作区条目并保留链接类型，不修改链接目标。禁用符号链接时，工作区显示为路径文本。"
        } else {
            "将覆盖此文件尚未保存到索引的修改并标记为已解决。"
        };
        self.ask(
            "解决文件冲突",
            format!("{path}\n采用{description}。\n\n{warning}"),
            Op::Resolve {
                conflict,
                choice,
                head: self.status.head.clone(),
                operation: self.status.operation.clone(),
            },
        );
    }
    pub fn conflict_controls(&self, f: &Change, cx: &mut Context<Self>) -> Div {
        let labels = refs::conflict_labels(self.status.operation.as_deref());
        let Some(file) = self.status.unmerged.iter().find(|c| c.path == f.path) else {
            return col();
        };
        let hint = if file.gitlink() {
            "子模块冲突 · 仅更新父仓库中的引用，保留子模块目录。".into()
        } else if file.symlink() {
            "符号链接冲突 · 采用一侧会保留链接类型。".into()
        } else if !file.mergeable() {
            "修改与删除冲突 · 请核对删除方，选择删除会移除工作区文件。".into()
        } else {
            format!("以{}为基准查看工作区，选用一侧会覆盖该文件。", labels[0])
        };
        let strip = col()
            .gap(px(9.))
            .px(px(11.))
            .py(px(10.))
            .bg(rgb(palette().warning_bg))
            .flex_shrink_0()
            .child(div().text_color(rgb(palette().warning)).child(hint));
        let mut buttons = row().gap(px(5.)).flex_wrap();
        for (key, title) in [
            ("ours", format!("采用{}…", side_text(file, 1, labels[0]))),
            ("theirs", format!("采用{}…", side_text(file, 2, labels[1]))),
            ("edit", "外部编辑".to_owned()),
            ("merge-tool", "外部合并…".to_owned()),
            ("mark", "标记解决…".to_owned()),
        ] {
            if (key == "merge-tool" && !file.mergeable()) || (key == "edit" && !file.editable()) {
                continue;
            }
            let path = f.path.clone();
            buttons = buttons.child(button(key, title, key == "mark").px(px(7.)).on_click(
                cx.listener(move |s, _, _, cx| {
                    s.conflict_action(&path, key, cx);
                    cx.notify()
                }),
            ));
        }
        strip.child(buttons)
    }
    pub fn operation_banner(&self, cx: &mut Context<Self>) -> Div {
        let operation = self.status.operation.as_deref();
        let unresolved = self.status.conflicts;
        let progress = self
            .status
            .progress
            .map(|(i, n)| format!(" {i}/{n}"))
            .unwrap_or_default();
        let label = operation
            .map(refs::operation_name)
            .unwrap_or(if self.ai.pull.is_some() {
                "恢复本地修改"
            } else {
                "文件冲突"
            });
        let mut strip = row()
            .flex_shrink_0()
            .h(px(40.))
            .px(px(10.))
            .gap(px(7.))
            .bg(rgb(palette().warning_panel))
            .child(ellipsis(format!("{label}{progress}   ·   {unresolved} 个冲突待解决")).flex_1());
        if self.ai.pull.is_some() {
            strip = strip.child(self.ai_pull_buttons(cx));
        }
        if unresolved > 0 {
            strip = strip.child(
                button("view-conflicts", "查看冲突", false).on_click(cx.listener(|s, _, w, cx| {
                    s.browser.view.filter = workspace::Filter::Conflicted;
                    s.browser.view.collapsed.clear();
                    s.browser.view.needle.clear();
                    s.browser.input.update(cx, |i, c| i.set_value("", w, c));
                    s.change_view(cx)
                })),
            );
        }
        if let Some(op) = operation {
            for (id, label) in [("abort", "中止"), ("skip", "跳过"), ("continue", "继续")] {
                if id == "skip" && op == "merge" {
                    continue;
                }
                let enabled = id != "continue" || unresolved == 0;
                strip = strip.child(
                    button(id, label, id == "continue")
                        .when(!enabled, |b| b.opacity(0.4))
                        .on_click(cx.listener(move |s, _, w, cx| s.trigger(id, w, cx))),
                );
            }
        }
        strip
    }
}

use super::*;
use git_model::IgnoreRule;

impl Desktop {
    pub(super) fn edit_ignore(&mut self, path: &str, w: &mut Window, cx: &mut Context<Self>) {
        let seed = IgnoreRule::Extension.line(path).unwrap_or_default();
        let field = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("例如 debug-*.log")
                .default_value(seed)
        });
        field.update(cx, |s, c| s.focus(w, c));
        self.form = Some(Form {
            id: "ignore-pattern",
            title: "按文件名通配符忽略".into(),
            prompt: format!("当前文件 {path}\n匹配仓库各层的文件名。支持 * 和 ?，下一步核对规则。"),
            fields: vec![field],
            action: Some(FormAction::Git(Op::IgnoreFile(path.into()))),
        });
    }
    pub(super) fn review_ignore(&mut self, path: &str, rule: IgnoreRule) {
        let line = match rule.line(path) {
            Ok(s) => s,
            Err(e) => {
                self.fail(e);
                return;
            }
        };
        let scope = match &rule {
            IgnoreRule::Exact => "仅匹配当前文件。",
            IgnoreRule::Directory(_) => {
                "忽略此目录及其子目录中的未跟踪内容，包括当前筛选隐藏的文件。"
            }
            _ => "匹配整个仓库内同名规则的文件与目录，包括将来新增的内容。",
        };
        self.ask("确认忽略规则",format!("将下列规则追加到根目录 .gitignore\n\n{line}\n\n{scope}\n已跟踪文件不受影响。保留磁盘文件，规则不会自动暂存。"),Op::Ignore{path:path.into(),rule});
    }
}

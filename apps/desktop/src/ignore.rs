use super::*;
use git_model::IgnoreRule;

impl Desktop {
    pub(super) fn edit_ignore(&mut self, path: &str, w: &mut Window, cx: &mut Context<Self>) {
        let seed = IgnoreRule::Extension.line(path).unwrap_or_default();
        let field = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(i18n::ui().example_debug_log)
                .default_value(seed)
        });
        field.update(cx, |s, c| s.focus(w, c));
        self.form = Some(Form {
            id: "ignore-pattern",
            title: i18n::ui().ignore_pattern_title.into(),
            prompt: i18n::fmt!(current_file_match_names_at_any_depth, path),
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
            IgnoreRule::Exact => i18n::ui().match_only_this_file,
            IgnoreRule::Directory(_) => i18n::ui().ignore_folder_hint,
            _ => i18n::ui().ignore_pattern_hint,
        };
        self.ask(
            i18n::ui().confirm_ignore_rule,
            i18n::fmt!(confirm_ignore_prompt, line, scope),
            Op::Ignore {
                path: path.into(),
                rule,
            },
        );
    }
}

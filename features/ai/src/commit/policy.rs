use super::*;
use regex::RegexBuilder;

pub(super) struct Policy(Vec<(usize, bool, Action, Regex)>);

fn glob(pattern: &str) -> String {
    let normalized = pattern.replace('\\', "/");
    let mut chars = normalized.trim_start_matches('/').chars().peekable();
    let mut expr = if normalized.contains('/') {
        "^"
    } else {
        r"(?:^|/)"
    }
    .to_string();
    while let Some(c) = chars.next() {
        match c {
            '*' if chars.next_if_eq(&'*').is_some() => {
                if chars.next_if_eq(&'/').is_some() {
                    expr.push_str("(?:.*/)?")
                } else {
                    expr.push_str(".*")
                }
            }
            '*' => expr.push_str("[^/]*"),
            '?' => expr.push_str("[^/]"),
            c => expr.push_str(&regex::escape(&c.to_string())),
        }
    }
    expr.push('$');
    expr
}

pub fn validate_rules(settings: &CommitRules) -> Result<()> {
    Policy::new(settings).map(drop)
}
impl Policy {
    pub fn new(settings: &CommitRules) -> Result<Self> {
        ensure!(
            (1..=CHUNK * limits::SUMMARY_GROUPS / 1000).contains(&settings.capacity_kb),
            i18n::ui().ai_rule_capacity
        );
        ensure!(settings.rules.len() <= 64, i18n::ui().ai_rule_limit);
        let mut compiled = vec![];
        for (i, r) in settings.rules.iter().enumerate() {
            if !r.enabled {
                continue;
            }
            let pattern = r.pattern.trim();
            let invalid = || i18n::fmt!(ai_rule_error, i + 1);
            ensure!(
                !pattern.is_empty()
                    && pattern.len() <= 256
                    && !pattern.chars().any(char::is_control)
                    && (r.content || !pattern.trim_matches(['/', '\\']).is_empty()),
                invalid()
            );
            let expr = if r.content {
                pattern.to_string()
            } else {
                glob(pattern)
            };
            let regex = RegexBuilder::new(&expr)
                .case_insensitive(true)
                .size_limit(512 * 1024)
                .build()
                .map_err(|_| anyhow::anyhow!(invalid()))?;
            let action = match (r.content, r.action) {
                (true, _) => Action::Exclude,
                (_, Action::AutoCompact) if settings.full_analysis => continue,
                (_, Action::AutoCompact) => Action::Compact,
                (_, action) => action,
            };
            compiled.push((i + 1, r.content, action, regex));
        }
        Ok(Self(compiled))
    }
    pub fn find(&self, paths: [&str; 2], diff: &str) -> (Action, Option<usize>) {
        let mut choice = (Action::Balance, None);
        for (id, content, action, re) in &self.0 {
            if paths.iter().any(|s| re.is_match(s))
                || (*content && !diff.is_empty() && re.is_match(diff))
            {
                if *action == Action::Exclude {
                    return (*action, Some(*id));
                }
                if choice.1.is_none() {
                    choice = (*action, Some(*id));
                }
            }
        }
        choice
    }
    pub fn is_content(&self, number: usize) -> bool {
        self.0
            .iter()
            .any(|(id, content, _, _)| *id == number && *content)
    }
    pub fn blocked_name(&self, name: &str) -> bool {
        self.0
            .iter()
            .any(|(_, content, _, re)| *content && re.is_match(name))
    }
}

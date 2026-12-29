use super::*;

/// A solved point has four independent claims. Keep them separate until the
/// final rendering so a missing field can never fall back to a side label.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct Decision {
    left_change: String,
    right_change: String,
    resolution: String,
    reason: String,
}

// Compare whole phrases, not substrings. "Kept the left value of 15 because …"
// is useful, even though "kept the left value" alone says nothing.
static GENERIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:",
        r"(?:最终|决定|选择)?(?:采用|选用|保留|使用|取|合并|整合|兼顾|接受|选择)?(?:了)?",
        r"(?:左|右|两|双|双方|一|另一|本地|远端|远程|当前|传入|合并后)(?:侧|边|方)?(?:的)?(?:版本|改动|修改|更改|变更|内容|结果|值|代码|逻辑|意图)?",
        r"|(?:已)?合并(?:完成|改动)?|(?:避免|解决)冲突|已解决|无|略|同上|更合理|符合需求|原因|最终处理",
        r"|(?:左侧|右侧)相对基线的变化|结果实际保留舍弃或调整了什么|支持这一取舍的具体约束或影响",
        r"|(?:keep|kept|use|used|choose|chose|chosen|take|took|accept|accepted|merge|merged|combine|combined)?",
        r"(?:the)?(?:left|right|both|ours|theirs|local|remote|incoming|current)(?:sides?)?(?:version|changes?|edits?|values?|content|intent|code)?",
        r"|(?:left|right)changefrombase|actualresult|reason|resolution|(?:specific)?constraintorconsequencejustifying(?:it|thisdecision)",
        r"|merged|resolved|avoidconflicts?|na|none|todo|sameasabove)$"
    )).unwrap()
});

fn field(raw: &str) -> Option<String> {
    if raw.len() > 1024 {
        return None;
    }
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > 160
        || text.chars().any(char::is_control)
        || sensitive(raw)
        || sensitive(&text)
        || text.contains("\x60\x60\x60")
    {
        return None;
    }
    let key = text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    (!key.is_empty() && !GENERIC.is_match(&key)).then_some(text)
}

impl Decision {
    /// The commit needs only the result. The full decision is validated and
    /// retained separately for the file review.
    pub fn outcome(&self) -> Option<String> {
        field(&self.resolution)
    }
    /// One logical line so Git trailers, hand-written drafts and regeneration
    /// preserve each point as a unit.
    pub fn render(&self) -> Option<String> {
        let left = field(&self.left_change)?;
        let right = field(&self.right_change)?;
        let resolution = self.outcome()?;
        let reason = field(&self.reason)?;
        let clean = |s: &str| {
            s.trim_end_matches(['。', '.', '!', '！'])
                .to_ascii_lowercase()
        };
        let why = clean(&reason);
        if left == right
            || [&left, &right, &resolution]
                .into_iter()
                .any(|s| clean(s) == why)
        {
            return None;
        }
        let w = i18n::output_language().catalog();
        Some(format!(
            "{} {} · {} {} · {} {} · {} {}",
            w.ai_output_left,
            left,
            w.ai_output_right,
            right,
            w.ai_output_resolution,
            resolution,
            w.ai_output_reason,
            reason
        ))
    }
}

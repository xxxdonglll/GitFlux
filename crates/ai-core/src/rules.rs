//! Local preferences for commit descriptions. Never used by conflict resolution.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Exclude,
    Stats,
    Compact,
    /// Only found in legacy settings. New rules use explicit actions.
    AutoCompact,
    Balance,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub enabled: bool,
    /// Content expressions are always exclusions. Paths use Git-style wildcards.
    pub content: bool,
    pub pattern: String,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitRules {
    pub full_analysis: bool,
    pub capacity_kb: usize,
    #[serde(deserialize_with = "load_rules")]
    pub rules: Vec<Rule>,
}

impl Default for CommitRules {
    fn default() -> Self {
        Self {
            capacity_kb: 384,
            full_analysis: false,
            rules: Vec::new(),
        }
    }
}

// Old settings stored presets alongside user rules. AutoCompact was never
// selectable. A standalone *.meta / Stats rule, on the other hand, may be
// user-authored, so only remove it as part of the recognizable original set.
fn load_rules<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Rule>, D::Error> {
    let mut rules = Vec::<Rule>::deserialize(d)?;
    const PRESETS: [(&str, Action); 5] = [
        ("*.meta", Action::Stats),
        ("*.prefab", Action::AutoCompact),
        ("*.unity", Action::AutoCompact),
        ("*.g.cs", Action::AutoCompact),
        ("**/Generated/**", Action::AutoCompact),
    ];
    if let Some(start) = rules.windows(PRESETS.len()).position(|group| {
        group
            .iter()
            .zip(PRESETS)
            .all(|(r, (pattern, action))| !r.content && r.pattern == pattern && r.action == action)
    }) {
        rules.drain(start..start + PRESETS.len());
    }
    rules.retain(|r| {
        r.content
            || r.action != Action::AutoCompact
            || !PRESETS.contains(&(r.pattern.as_str(), r.action))
    });
    Ok(rules)
}

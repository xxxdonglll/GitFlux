//! Sidebar projection. Keep indices in snapshot order so folded trees remain intact.
use git_model::Refs;
use std::collections::HashMap;

pub fn matching_refs(refs: &Refs, text: &str) -> HashMap<&'static str, Vec<usize>> {
    let needle = text.trim().to_lowercase();
    if needle.is_empty() {
        return HashMap::new();
    }
    // Most Git names need no conversion. Reuse one buffer for mixed-case
    // ASCII names and preserve Unicode contextual case mapping for the rest.
    let mut scratch = String::new();
    let mut matches = |name: &str| {
        if name.is_ascii() {
            if !name.as_bytes().iter().any(u8::is_ascii_uppercase) {
                return name.contains(&needle);
            }
            scratch.clear();
            scratch.push_str(name);
            scratch.make_ascii_lowercase();
            scratch.contains(&needle)
        } else {
            name.to_lowercase().contains(&needle)
        }
    };
    let mut out = HashMap::with_capacity(5);
    for (key, names) in [
        ("branches", &refs.branches),
        ("tags", &refs.tags),
        ("remotes", &refs.remotes),
        ("backups", &refs.backups),
    ] {
        out.insert(
            key,
            names
                .iter()
                .enumerate()
                .filter_map(|(i, n)| matches(n).then_some(i))
                .collect(),
        );
    }
    out.insert(
        "stashes",
        refs.stashes
            .iter()
            .enumerate()
            .filter_map(|(i, e)| matches(&e.label).then_some(i))
            .collect(),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_keeps_snapshot_indices_and_distinguishes_empty_results() {
        let refs = Refs {
            branches: vec![
                "fix".into(),
                "Feature/ABC".into(),
                "feature/中文".into(),
                "短".into(),
            ],
            remotes: vec!["origin/fEATURE/x".into(), "origin/bug".into()],
            tags: vec!["V1".into()],
            ..Refs::default()
        };
        let hits = matching_refs(&refs, " FEATURE/ ");
        assert_eq!(hits["branches"], [1, 2]);
        assert_eq!(hits["remotes"], [0]);
        assert_eq!(matching_refs(&refs, "中文")["branches"], [2]);
        assert_eq!(matching_refs(&refs, "missing").len(), 5);
        assert!(matching_refs(&refs, "  ").is_empty());
    }
}

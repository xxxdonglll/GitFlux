use git_model::{HistoryEdit, LocalHistory};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    Fold,
}
pub struct Draft {
    pub history: Arc<LocalHistory>,
    pub groups: Vec<Vec<usize>>,
}
impl Draft {
    pub fn new(history: LocalHistory) -> Self {
        let groups = (0..history.commits.len()).map(|i| vec![i]).collect();
        Self {
            history: Arc::new(history),
            groups,
        }
    }
    pub fn reset(&mut self) {
        self.groups = (0..self.history.commits.len()).map(|i| vec![i]).collect();
    }
    pub fn change(&mut self, i: usize, action: Move) {
        if i >= self.groups.len() {
            return;
        }
        match action {
            Move::Up if i > 0 => self.groups.swap(i - 1, i),
            Move::Down if i + 1 < self.groups.len() => self.groups.swap(i, i + 1),
            Move::Fold if i > 0 => {
                let after = self.groups.remove(i);
                self.groups[i - 1].extend(after);
            }
            _ => {}
        }
    }
    pub fn changed(&self) -> bool {
        self.groups
            .iter()
            .enumerate()
            .any(|(i, g)| g.as_slice() != [i])
    }
    pub fn edit(&self) -> Option<HistoryEdit> {
        self.changed()
            .then(|| HistoryEdit::Arrange(self.groups.clone()))
    }
}
pub fn operation_name(op: &str) -> &str {
    match op {
        "merge" => i18n::ui().merge,
        "rebase" => i18n::ui().rebase,
        "cherry-pick" => i18n::ui().cherry_pick,
        "revert" => i18n::ui().revert,
        _ => op,
    }
}
pub fn conflict_labels(op: Option<&str>) -> [&'static str; 2] {
    match op {
        Some("rebase") => [
            i18n::ui().rebase_target_and_replayed_commits,
            i18n::ui().original_commit_being_replayed,
        ],
        Some("cherry-pick") => [i18n::ui().current_branch, i18n::ui().cherry_picked_commit],
        Some("revert") => [i18n::ui().current_branch, i18n::ui().reverted_version],
        Some("merge") => [i18n::ui().current_branch, i18n::ui().incoming_branch],
        _ => [i18n::ui().current_stage_2, i18n::ui().incoming_stage_3],
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_preserve_all_members_and_reset() {
        let mut d = Draft::new(LocalHistory {
            branch: String::new(),
            upstream: String::new(),
            upstream_tip: String::new(),
            commits: (0..3)
                .map(|i| git_model::LocalCommit {
                    id: i.to_string(),
                    parent: String::new(),
                    tree: String::new(),
                    author: String::new(),
                    email: String::new(),
                    authored: String::new(),
                    message: String::new(),
                })
                .collect(),
        });
        assert!(d.edit().is_none());
        d.change(0, Move::Up);
        d.change(1, Move::Fold);
        d.change(0, Move::Down);
        assert_eq!(d.groups, vec![vec![2], vec![0, 1]]);
        d.change(0, Move::Fold);
        d.change(1, Move::Up);
        assert_eq!(d.groups, vec![vec![0, 1], vec![2]]);
        d.reset();
        assert_eq!(d.groups, vec![vec![0], vec![1], vec![2]]);
        assert!(d.edit().is_none());
    }
    #[test]
    fn rebase_sides_differ_from_merge() {
        assert_eq!(conflict_labels(Some("rebase"))[1], "正在重放的原提交");
        assert_eq!(conflict_labels(Some("merge"))[1], "合入的分支");
    }
}

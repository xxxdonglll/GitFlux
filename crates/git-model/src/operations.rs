//! Git identities captured for a confirmation, independent of GPUI.
#[derive(Clone, Debug)]
pub struct BranchInfo {
    pub tip: String,
    pub upstream: String,
    pub worktree: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmerged {
    pub path: String,
    pub stages: [String; 3],
    pub modes: [String; 3],
}
impl Unmerged {
    pub fn gitlink(&self) -> bool {
        self.modes.iter().any(|m| m == "160000")
    }
    pub fn symlink(&self) -> bool {
        self.modes.iter().any(|m| m == "120000")
    }
    pub fn editable(&self) -> bool {
        self.modes
            .iter()
            .all(|m| matches!(m.as_str(), "100644" | "100755" | "000000"))
    }
    pub fn mergeable(&self) -> bool {
        self.editable() && self.modes[1] != "000000" && self.modes[2] != "000000"
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Ours,
    Theirs,
    Mark,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalCommit {
    pub id: String,
    pub parent: String,
    pub tree: String,
    pub author: String,
    pub email: String,
    pub authored: String,
    pub message: String,
}
impl LocalCommit {
    pub fn subject(&self) -> &str {
        self.message.lines().next().unwrap_or_default()
    }
}
/// A single confirmed branch tip. A root has no parent, a merge has several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoPlan {
    pub branch: String,
    pub head: String,
    pub parents: Vec<String>,
    pub message: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalHistory {
    pub branch: String,
    pub upstream: String,
    pub upstream_tip: String,
    /// Oldest first. Only the linear, unpublished suffix of the current branch.
    pub commits: Vec<LocalCommit>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HistoryEdit {
    Undo,
    /// Groups of original indices in replay order. Each nonempty group becomes one commit.
    Arrange(Vec<Vec<usize>>),
}
impl LocalHistory {
    pub fn tip(&self) -> Option<&str> {
        self.commits.last().map(|c| c.id.as_str())
    }
    pub fn backup(&self) -> String {
        format!("refs/gitflux/undo/{}", self.tip().unwrap_or_default())
    }
}

/// The newest branch-only commits are shown first. The full OIDs bind confirmation to Git state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebasePlan {
    pub branch: String,
    pub head: String,
    pub target: String,
    pub target_tip: String,
    pub commits: Vec<(String, String)>,
    pub more: bool,
}

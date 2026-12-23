//! Types shared by the engine and feature modules. No window handles or git-library types.
use std::{path::PathBuf, sync::Arc};
mod ignore;
pub mod limits;
pub use ignore::IgnoreRule;
mod operations;
mod sync;
pub use operations::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workflow {
    Lfs,
    Submodules,
}
pub use sync::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub refs: String,
    pub author: String,
    pub email: String,
    pub date: String,
    pub subject: String,
    pub matched_path: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Index,
    Worktree,
    Commit,
}

/// One-based source line in a unified patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Old(usize),
    New(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub old_path: Option<String>,
    pub code: char,
    pub side: Side,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorktreeAction {
    Discard,
    DeleteUntracked,
}

impl WorktreeAction {
    pub fn accepts(self, file: &Change) -> bool {
        file.side == Side::Worktree
            && file.old_path.is_none()
            && match self {
                Self::Discard => matches!(file.code, 'M' | 'D'),
                Self::DeleteUntracked => file.code == '?' && !file.path.ends_with('/'),
            }
    }
}

/// A content patch may keep an executable-bit change or staged rename in place.
/// Special entries and changes spanning multiple files require whole-file operations.
pub fn regular_patch_header(header: &str) -> bool {
    let mut seen = false;
    for line in header.lines() {
        if line.starts_with("diff --git ") && std::mem::replace(&mut seen, true) {
            return false;
        }
        if line.starts_with("copy ")
            || line.starts_with("new file ")
            || line.starts_with("deleted file ")
        {
            return false;
        }
        if let Some(mode) = line
            .strip_prefix("old mode ")
            .or_else(|| line.strip_prefix("new mode "))
            && !matches!(mode, "100644" | "100755")
        {
            return false;
        }
        if line.starts_with("index ")
            && let Some(mode) = line.split_ascii_whitespace().nth(2)
            && !matches!(mode, "100644" | "100755")
        {
            return false;
        }
    }
    true
}
impl Change {
    pub fn supports_content(&self) -> bool {
        (self.side != Side::Commit && self.code == 'M' && self.old_path.is_none())
            || (self.side == Side::Index && self.code == 'R' && self.old_path.is_some())
    }
    pub fn from_path(path: String, code: char, side: Side) -> Self {
        Self {
            path,
            code,
            side,
            old_path: None,
        }
    }
}
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Status {
    /// Number of changed paths reported by porcelain, across both panes.
    pub changed_paths: usize,
    pub branch: String,
    pub upstream: String,
    pub ahead: usize,
    pub behind: usize,
    /// HEAD and exact staged modes / blob IDs from the same porcelain v2 read.
    pub head: Option<String>,
    pub index_entries: Vec<String>,
    pub conflicts: usize,
    pub unmerged: Vec<Unmerged>,
    pub progress: Option<(usize, usize)>,
    pub staged: Vec<Change>,
    pub unstaged: Vec<Change>,
    pub operation: Option<String>,
}
impl Status {
    pub fn same_commit_target(&self, current: &Self) -> bool {
        self.head == current.head
            && self.branch == current.branch
            && self.operation == current.operation
            && self.staged == current.staged
            && self.index_entries == current.index_entries
            && self.conflicts == 0
            && current.conflicts == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashEntry {
    pub slot: usize,
    pub oid: String,
    pub label: String,
    /// Third parent of a stash created with -u or -a.
    pub untracked: Option<String>,
}
impl StashEntry {
    pub fn revision_for(&self, file: &Change) -> &str {
        if file.code == '?'
            && let Some(id) = &self.untracked
        {
            return id;
        }
        &self.oid
    }
    pub fn selector(&self) -> String {
        format!("stash@{{{}}}", self.slot)
    }
}

#[derive(Default, Debug)]
pub struct Refs {
    pub branches: Vec<String>,
    pub branch_info: std::collections::HashMap<String, BranchInfo>,
    pub tag_targets: std::collections::HashMap<String, String>,
    pub tags: Vec<String>,
    pub backups: Vec<String>,
    pub remotes: Vec<String>,
    pub remote_names: Vec<String>,
    pub stashes: Vec<StashEntry>,
}
#[derive(Default, Clone, Debug)]
pub struct Details {
    pub message: String,
    pub committer: String,
    pub files: Vec<Change>,
}
#[derive(Debug, Clone)]
pub struct BlameLine {
    pub oid: Arc<str>,
    pub author: Arc<str>,
    pub summary: Arc<str>,
    pub original_line: usize,
    pub original_path: Arc<str>,
    pub text: String,
}
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub local_only: bool,
    pub first_parent: bool,
    pub topological: bool,
    pub follow: bool,
    pub literal_message: bool,
    pub author: String,
    pub since: String,
    pub until: String,
    pub revision: String,
    pub search: String,
    pub skip: usize,
    pub limit: usize,
    pub path: Option<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    Staged,
    Changes,
}

#[derive(Debug, Clone)]
pub enum Action {
    RenameBranch {
        from: String,
        to: String,
    },
    Track {
        remote_ref: String,
        local: String,
    },
    BranchAt {
        name: String,
        revision: String,
    },
    TagAt {
        name: String,
        revision: String,
    },
    Discard {
        file: Change,
        original: Arc<str>,
        hunk: Option<usize>,
    },
    Stage(Vec<Change>),
    Unstage(Vec<Change>),
    IgnoreFile(String),
    Ignore {
        path: String,
        rule: IgnoreRule,
    },
    StageAll,
    UnstageAll,
    Patch {
        file: Change,
        original: Arc<str>,
        hunks: Vec<usize>,
    },
    Lines {
        file: Change,
        original: Arc<str>,
        start: Line,
        end: Line,
    },
    Commit {
        message: String,
        amend: bool,
        expected: Arc<Status>,
    },
    NewBranch(String),
    Switch(String),
    Tag(String),
    DeleteBranch(String),
    Merge(String),
    Rebase(Arc<RebasePlan>),
    CherryPick(String),
    Revert(String),
    Continue(String),
    Skip(String),
    Resolve {
        conflict: Unmerged,
        choice: Resolution,
        operation: Option<String>,
        head: Option<String>,
    },
    Undo(Arc<UndoPlan>),
    Rewrite {
        plan: Arc<LocalHistory>,
        edit: HistoryEdit,
    },
    DeleteTag {
        name: String,
        expected: String,
    },
    /// Only the history backup IDs shown when the user confirmed, never a wildcard.
    DeleteBackups {
        repository: PathBuf,
        expected: Vec<String>,
    },
    SetUpstream {
        branch: String,
        remote_ref: String,
    },
    UnsetUpstream {
        branch: String,
        expected: String,
    },
    Abort(String),
    Stash(String),
    ApplyStash(StashEntry),
    PopStash(StashEntry),
    DropStash(StashEntry),
    Fetch,
    Pull {
        branch: String,
        upstream: String,
    },
    Push {
        branch: String,
        upstream: String,
    },
    Publish {
        branch: String,
        remote: String,
        destination: String,
    },
    AddRemote {
        name: String,
        url: String,
    },
    RemoveRemote(String),
    SubmoduleUpdate,
    LfsPull,
}
#[derive(Debug, Clone)]
pub struct RepoConfig {
    pub path: PathBuf,
    pub executable: PathBuf,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPage {
    pub commits: Vec<Commit>,
    pub more: bool,
}

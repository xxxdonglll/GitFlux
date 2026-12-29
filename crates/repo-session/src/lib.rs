//! Per-worktree facade. No GPUI entities may cross the worker boundary.
use anyhow::{Result, ensure};
use git_cli::Git;
pub use git_cli::{Cancel, MissingGit, Submodule, WorkflowPlan};
pub use git_history::Graph;
use git_model::{Action, Change, Details, HistoryPage, Query, Refs, Status};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
mod operations;
mod worktree;
pub use worktree::WorktreePlan;
mod tools;
pub use git_cli::{
    CredentialTarget, Identity, LoginReason, PushNotSent, ResumeSync, Scope, SyncLogin,
};
pub use tools::ToolInputs;
mod assistant;
pub use assistant::{
    CommitPolicy, ConflictActivity, ConflictPreview, ConflictReport, NativePreviewOptions,
    PendingMessage, PreviewOptions, Verification, append_resolutions, preserve_resolutions,
};
mod links;
mod preview;
mod pull;
mod recent_history;
mod recovery;
pub use recent_history::TabHistory;
pub use recovery::{RecoveryGroup, RecoveryPlan, RecoveryPoint, RetentionPlan};
mod scope;
mod sync;
pub use git_cli::{Divergence, Progress, SyncOutcome, SyncPlan, Transfer};
use scope::Dirty;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};

#[derive(Clone)]
pub struct Repository {
    git: Git,
    #[cfg(windows)]
    scan: Arc<git_read::FullScan>,
    lock: Arc<Mutex<()>>,
    history: Arc<recent_history::Recent>,
    details: Arc<preview::Cache<Details>>,
    patches: Arc<preview::Cache<String>>,
}
type Locks = Mutex<HashMap<PathBuf, Weak<Mutex<()>>>>;
static LOCKS: OnceLock<Locks> = OnceLock::new();

fn affects_history(p: &Path) -> bool {
    p == Path::new("logs/refs/stash")
        || p.starts_with("refs")
        || p.starts_with("reftable")
        || p == Path::new("info/grafts")
        || p == Path::new("info/attributes")
        || matches!(
            p.to_str(),
            Some("HEAD" | "packed-refs" | "shallow" | "config" | "config.worktree")
        )
}

impl Repository {
    pub fn submodules(&self, c: &Cancel) -> Result<Vec<Submodule>> {
        self.git.submodules(c)
    }
    pub fn submodule_root(&self, path: &str, c: &Cancel) -> Result<std::path::PathBuf> {
        self.git.submodule_root(path, c)
    }
    pub fn submodule_plan(&self, path: &str, c: &Cancel) -> Result<WorkflowPlan> {
        self.git.submodule_plan(path, c)
    }
    pub fn workflow_plan(&self, kind: git_model::Workflow, c: &Cancel) -> Result<WorkflowPlan> {
        self.git.workflow_plan(kind, c)
    }
    pub fn update_workflow(&self, plan: &WorkflowPlan, t: &Transfer) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let result = self.git.update_workflow(plan, t);
        self.clear_previews();
        result
    }
    pub fn identity(&self, scope: Option<Scope>) -> Result<Identity> {
        self.git.identity(scope)
    }
    pub fn set_identity(&self, scope: Scope, old: &Identity, new: &Identity) -> Result<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        self.git.set_identity(scope, old, new)?;
        self.clear_previews();
        Ok(())
    }
    pub fn validate_git(exe: &Path) -> Result<String> {
        let version = Git::new(std::env::temp_dir(), exe).text(&["--version"])?;
        ensure!(
            version.starts_with("git version "),
            i18n::ui().unrecognized_git_executable
        );
        Ok(version.trim().to_owned())
    }
    pub fn tools(exe: &Path) -> String {
        let git = Git::new(std::env::temp_dir(), exe);
        let version = |args: &[&str]| {
            git.text(args)
                .ok()
                .and_then(|s| {
                    s.lines()
                        .next()
                        .map(|l| l.chars().take(68).collect::<String>())
                })
                .unwrap_or_else(|| i18n::ui().not_detected.to_string())
        };
        format!(
            "Git    {}\nGit LFS    {}\nGit Flow    {}",
            version(&["--version"]),
            version(&["lfs", "version"]),
            version(&["flow", "version"])
        )
    }
    fn wrap(git: Git) -> Result<Self> {
        let key = git.common_dir().to_owned();
        let mut locks = LOCKS.get_or_init(Default::default).lock().unwrap();
        locks.retain(|_, lock| lock.strong_count() > 0);
        let lock = locks.get(&key).and_then(Weak::upgrade).unwrap_or_default();
        locks.insert(key, Arc::downgrade(&lock));
        Ok(Self {
            git,
            #[cfg(windows)]
            scan: Default::default(),
            lock,
            history: Default::default(),
            details: Default::default(),
            patches: Default::default(),
        })
    }
    pub fn open(path: &Path, exe: &Path) -> Result<Self> {
        if !path.join(".git/objects/pack").is_dir() {
            return Self::wrap(Git::open(path, exe)?);
        }
        let (git, config) = std::thread::scope(|scope| {
            let check = scope.spawn(|| recent_history::check_config(path, exe));
            (Git::open(path, exe), check.join().ok().flatten())
        });
        let mut repo = Self::wrap(git?)?;
        if std::path::absolute(path).ok().as_deref() == Some(repo.path()) {
            repo.history = Arc::new(recent_history::Recent::with_config(config));
        }
        Ok(repo)
    }
    pub fn create(path: &Path, exe: &Path, remote: Option<&str>) -> Result<Self> {
        Self::wrap(Git::create(path, exe, remote)?)
    }
    pub fn path(&self) -> &Path {
        self.git.dir()
    }
    pub fn resolve_commit(&self, key: &str, c: &Cancel) -> Result<String> {
        git_read::resolve_commit(&self.git, key, c)
    }
    pub fn history(&self, q: &Query, c: &Cancel) -> Result<HistoryPage> {
        self.history.read(&self.git, q, c)
    }
    pub fn status(&self, c: &Cancel) -> Result<Status> {
        #[cfg(windows)]
        return self.scan.read(&self.git, c);
        #[cfg(not(windows))]
        git_read::status(&self.git, c)
    }
    pub fn folder_status(&self, old: &Status, folder: &str, c: &Cancel) -> Result<Option<Status>> {
        git_read::status_folder(&self.git, c, old, folder)
    }
    pub fn refs(&self, c: &Cancel) -> Result<Refs> {
        git_read::refs(&self.git, c)
    }
    pub fn clear_previews(&self) {
        self.history.clear();
        self.details.clear();
        self.patches.clear();
    }
    pub fn commit_message(&self, id: &str, c: &Cancel) -> Result<String> {
        ensure!(
            matches!(id.len(), 40 | 64) && id.bytes().all(|ch| ch.is_ascii_hexdigit()),
            i18n::ui().invalid_commit
        );
        let bytes = self.git.query(
            &["show", "--no-patch", "--format=%B", id, "--"],
            c,
            1024 * 1024,
        )?;
        Ok(String::from_utf8(bytes)?
            .trim_end_matches(['\n', '\r'])
            .to_owned())
    }
    pub fn details(&self, id: &str, c: &Cancel) -> Result<Arc<Details>> {
        self.details
            .read(id, None, None, c, || git_read::details(&self.git, id, c))
    }
    pub fn stash_details(&self, entry: &git_model::StashEntry, c: &Cancel) -> Result<Arc<Details>> {
        let mut details = self.details(&entry.oid, c)?;
        if let Some(id) = &entry.untracked {
            let extra = self.details(id, c)?;
            Arc::make_mut(&mut details)
                .files
                .extend(extra.files.iter().cloned().map(|mut f| {
                    f.code = '?';
                    f
                }));
        }
        Ok(details)
    }
    pub fn compare(&self, base: &str, head: &str, c: &Cancel) -> Result<Arc<Details>> {
        self.details.read(head, Some(base), None, c, || {
            git_read::compare(&self.git, base, head, c)
        })
    }
    pub fn compare_file(
        &self,
        file: &Change,
        base: &str,
        head: &str,
        c: &Cancel,
    ) -> Result<String> {
        ensure!(
            file.side == git_model::Side::Commit,
            i18n::ui().choose_a_file_in_history
        );
        self.patches
            .read(head, Some(base), Some(&file.path), c, || {
                self.git.diff_from(file, Some(base), head, c)
            })
            .map(|s| (*s).clone())
    }
    pub fn blame(&self, id: &str, path: &str, c: &Cancel) -> Result<Vec<git_model::BlameLine>> {
        git_read::blame(&self.git, id, path, c)
    }
    /// Read enough adjacent pages to retain the previously visible selection after a fetch.
    pub fn history_window(
        &self,
        q: &Query,
        previous: usize,
        anchor: Option<&str>,
        c: &Cancel,
    ) -> Result<HistoryPage> {
        let size = git_model::limits::HISTORY_PAGE;
        let read = |query: &Query, remaining: usize| {
            if remaining > size && query.limit == size && !query.follow {
                git_read::history_batch(&self.git, query, remaining, c)
            } else {
                self.history(query, c)
            }
        };
        let mut page = read(q, previous)?;
        let mut depth = page.commits.len();
        let mut found = anchor.is_none_or(|id| page.commits.iter().any(|commit| commit.id == id));
        while page.more && (depth < previous || (!found && depth < previous.saturating_add(4000))) {
            let next = Query {
                skip: q.skip + depth,
                limit: git_model::limits::HISTORY_PAGE,
                ..q.clone()
            };
            let batch = read(&next, previous.saturating_sub(depth))?;
            if batch.commits.is_empty() {
                page.more = false;
                break;
            }
            found |= batch
                .commits
                .iter()
                .any(|commit| Some(commit.id.as_str()) == anchor);
            depth += batch.commits.len();
            page.more = batch.more;
            page.commits.extend(batch.commits);
        }
        Ok(page)
    }
    pub fn diff(&self, file: &Change, id: &str, c: &Cancel) -> Result<String> {
        if file.side != git_model::Side::Commit {
            return self.git.file_diff(file, id, c);
        }
        self.patches
            .read(id, None, Some(&file.path), c, || {
                self.git.file_diff(file, id, c)
            })
            .map(|s| (*s).clone())
    }
    pub fn execute(&self, op: &Action) -> Result<String> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed_reopen_repository))?;
        self.verify_operation(op)?;
        if let Action::Commit { expected, .. } = op {
            git_read::verify_commit(&self.git, expected)?;
        }
        let result = self.execute_with_pull(op);
        self.clear_previews();
        result
    }
    pub fn watch(&self) -> Result<Watch> {
        let (tx, rx) = async_channel::bounded(1);
        let (refs_tx, refs_rx) = async_channel::bounded(1);
        let root = self.path().to_owned();
        let dot = root.join(".git");
        let git_dir = self.git.git_dir().to_owned();
        let common = self.git.common_dir();
        let extra = git_dir != dot;
        let scopes = Arc::new(Mutex::new(Dirty::default()));
        let pending = scopes.clone();
        let mut watcher = notify::recommended_watcher(move |r: notify::Result<Event>| {
            if let Ok(e) = r
                && !e.need_rescan()
                && !e.paths.is_empty()
            {
                if matches!(e.kind, EventKind::Access(_)) {
                    return;
                }
                for path in e.paths {
                    if let Ok(p) = path.strip_prefix(&dot) {
                        if p.starts_with("objects")
                            || p.starts_with("gitflux-recovery")
                            || p.starts_with("refs/gitflux/recovery")
                            || (p.starts_with("logs") && !affects_history(p))
                            || p.extension().is_some_and(|v| v == "lock")
                        {
                            continue;
                        }
                        if affects_history(p) {
                            let _ = refs_tx.try_send(());
                        }
                    } else if !path.starts_with(&root)
                        || path.file_name().is_some_and(|s| s == ".gitattributes")
                    {
                        let _ = refs_tx.try_send(());
                    }
                    pending.lock().unwrap().record(&root, &path, e.kind);
                    let _ = tx.try_send(());
                }
            } else {
                *pending.lock().unwrap() = Dirty::Full;
                let _ = refs_tx.try_send(());
                let _ = tx.try_send(());
            }
        })?;
        watcher.watch(self.path(), RecursiveMode::Recursive)?;
        if extra {
            watcher.watch(&git_dir, RecursiveMode::NonRecursive)?;
        }
        if extra && common.join("refs").is_dir() {
            watcher.watch(&common.join("refs"), RecursiveMode::Recursive)?;
        }
        ensure!(self.path().is_dir(), i18n::ui().repository_removed);
        Ok(Watch {
            scopes,
            _watcher: watcher,
            events: rx,
            refs: refs_rx,
        })
    }
}
pub struct Watch {
    scopes: Arc<Mutex<Dirty>>,
    _watcher: RecommendedWatcher,
    pub events: async_channel::Receiver<()>,
    pub refs: async_channel::Receiver<()>,
}

impl Watch {
    pub fn pending(&self) -> bool {
        *self.scopes.lock().unwrap() != Dirty::Empty
    }
    pub fn take_folder(&self) -> Option<String> {
        match std::mem::take(&mut *self.scopes.lock().unwrap()) {
            Dirty::Folder(dir) => Some(dir),
            _ => None,
        }
    }
}

#[test]
fn metadata_refresh_scope() {
    for path in [
        "index",
        "index.lock",
        "COMMIT_EDITMSG",
        "FETCH_HEAD",
        "ORIG_HEAD",
        "",
    ] {
        assert!(!affects_history(Path::new(path)))
    }
    for path in [
        "HEAD",
        "packed-refs",
        "config",
        "refs/remotes/origin/main",
        "refs/stash",
        "refs/heads/feature/topic",
        "reftable/tables.list",
    ] {
        assert!(affects_history(Path::new(path)))
    }
}

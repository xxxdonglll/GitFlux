//! One short-lived first page per session. Only serve an exact query after
//! comparing the actual contents of the refs, including decorations and HEAD.
use crate::{Cancel, Git, HistoryPage, Query, Repository};
use anyhow::{Result, ensure};
use ring::digest::{SHA256, digest};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const MAX_BYTES: usize = 512 * 1024;
const TTL: Duration = Duration::from_secs(12);
#[derive(Default, PartialEq, Eq)]
struct Inputs {
    files: BTreeMap<PathBuf, Vec<u8>>,
    bytes: usize,
    created: Option<std::time::SystemTime>,
}
impl Inputs {
    fn add(&mut self, path: &Path, optional: bool) -> Option<()> {
        let meta = match path.symlink_metadata() {
            Err(e) if optional && e.kind() == std::io::ErrorKind::NotFound => return Some(()),
            Ok(m) => m,
            _ => return None,
        };
        let room = MAX_BYTES.checked_sub(self.bytes)?;
        if !meta.is_file() || meta.len() > room as u64 || self.files.len() >= 192 {
            return None;
        }
        let mut data = Vec::new();
        fs::File::open(path)
            .ok()?
            .take(room as u64 + 1)
            .read_to_end(&mut data)
            .ok()?;
        if data.len() as u64 != meta.len() {
            return None;
        }
        self.bytes += data.len();
        self.files.insert(path.into(), data);
        Some(())
    }
    fn refs(&mut self, dir: &Path, budget: &mut usize, c: &Cancel) -> Option<()> {
        *budget = budget.checked_sub(1)?;
        if !dir.symlink_metadata().ok()?.is_dir() {
            return None;
        }
        for entry in fs::read_dir(dir).ok()? {
            if c.cancelled() {
                return None;
            }
            let e = entry.ok()?;
            let p = e.path();
            if e.file_type().ok()?.is_dir() {
                self.refs(&p, budget, c)?
            } else {
                if p.extension().is_some_and(|ext| ext == "lock") {
                    return None;
                }
                self.add(&p, false)?;
            }
        }
        Some(())
    }
    fn capture(g: &Git, c: &Cancel) -> Option<Self> {
        let root = g.git_dir();
        if root != g.common_dir() || c.cancelled() {
            return None;
        }
        // --all includes the other worktrees. Reftable, replacement maps,
        // in-progress writes and custom object stores stay on the CLI path.
        for name in [
            "worktrees",
            "reftable",
            "refs/replace",
            "objects/info/alternates",
            "HEAD.lock",
            "packed-refs.lock",
            "config.lock",
        ] {
            if root.join(name).try_exists().ok()? {
                return None;
            }
        }
        let mut snapshot = Self {
            created: fs::metadata(root).ok()?.created().ok(),
            ..Self::default()
        };
        snapshot.add(&root.join("HEAD"), false)?;
        for name in [
            "packed-refs",
            "config",
            "config.worktree",
            "shallow",
            "info/grafts",
        ] {
            snapshot.add(&root.join(name), true)?;
        }
        let mut budget = 64;
        snapshot.refs(&root.join("refs"), &mut budget, c)?;
        // Config contents can include private URLs. They are only compared,
        // never interpreted by the packed reader or kept in an inactive tab.
        for name in ["config", "config.worktree"] {
            if let Some(bytes) = snapshot.files.get_mut(&root.join(name)) {
                *bytes = digest(&SHA256, bytes).as_ref().to_vec();
            }
        }
        Some(snapshot)
    }
}

struct Page {
    start: Instant,
    query: Query,
    inputs: Inputs,
    result: HistoryPage,
}

impl Page {
    fn size(&self) -> usize {
        use std::mem::size_of;
        let mut bytes = size_of::<Self>()
            + self.inputs.bytes
            + self.result.commits.capacity() * size_of::<git_model::Commit>();
        for path in self.inputs.files.keys() {
            bytes += path.capacity() + 128;
        }
        for c in &self.result.commits {
            bytes += c.id.capacity()
                + c.refs.capacity()
                + c.author.capacity()
                + c.email.capacity()
                + c.date.capacity()
                + c.subject.capacity()
                + c.parents.capacity() * size_of::<String>()
                + c.parents.iter().map(String::capacity).sum::<usize>();
        }
        bytes
    }
}

/// Window-owned LRU. It holds no repository, watcher, worker or worktree diff.
/// A restored candidate is still checked by Recent::read on the worker.
#[derive(Default)]
pub struct TabHistory(VecDeque<(PathBuf, Arc<Page>, usize)>);

impl TabHistory {
    const BUDGET: usize = 8 * 1024 * 1024;
    const TABS: usize = 3;

    pub fn retain(&mut self, tabs: &[PathBuf]) {
        self.0
            .retain(|(p, page, _)| tabs.contains(p) && page.start.elapsed() < TTL);
    }

    pub fn remember(&mut self, repo: &Repository) {
        let path = repo.path();
        self.0
            .retain(|(p, page, _)| p != path && page.start.elapsed() < TTL);
        // Only transfer a page when the open-time configuration was checked.
        let Some((at, config)) = &repo.history.1 else {
            return;
        };
        let Some(page) = repo.history.0.lock().unwrap().page.clone() else {
            return;
        };
        if at.elapsed() >= TTL
            || page.start.elapsed() >= TTL
            || page.inputs.created.is_none()
            || page.inputs.files.get(&repo.git.git_dir().join("config")) != Some(config)
        {
            return;
        }
        let bytes = page.size() + path.as_os_str().len();
        if bytes > Self::BUDGET {
            return;
        }
        while self.0.len() >= Self::TABS
            || self.0.iter().map(|e| e.2).sum::<usize>() + bytes > Self::BUDGET
        {
            self.0.pop_front();
        }
        self.0.push_back((path.to_owned(), page, bytes));
    }

    pub fn restore(&mut self, repo: &Repository) {
        if let Some(pos) = self.0.iter().position(|e| e.0 == repo.path())
            && let Some((_, page, _)) = self.0.remove(pos)
            && page.start.elapsed() < TTL
            && let Some((_, config)) = &repo.history.1
            && page.inputs.files.get(&repo.git.git_dir().join("config")) == Some(config)
        {
            repo.history.0.lock().unwrap().page = Some(page);
        }
    }
}
#[derive(Default)]
struct Slot {
    generation: u64,
    page: Option<Arc<Page>>,
}
#[derive(Default)]
pub(super) struct Recent(Mutex<Slot>, Option<(Instant, Vec<u8>)>);
/// In parallel with rev-parse on open, check names only. No credentials
/// or values from global config are retained. Local config is compared by digest.
pub(super) fn check_config(path: &Path, exe: &Path) -> Option<Vec<u8>> {
    let root = path.join(".git");
    if [
        "TZ",
        "GIT_NAMESPACE",
        "GIT_REPLACE_REF_BASE",
        "GIT_SHALLOW_FILE",
        "GIT_GRAFT_FILE",
        "GIT_CONFIG",
    ]
    .iter()
    .any(|k| std::env::var_os(k).is_some())
        || !std::fs::read_dir(root.join("objects/pack"))
            .ok()?
            .flatten()
            .any(|e| e.path().extension().is_some_and(|s| s == "pack"))
    {
        return None;
    }
    let path_config = root.join("config");
    if path_config.symlink_metadata().ok()?.len() > MAX_BYTES as u64 {
        return None;
    }
    let config = fs::read(&path_config).ok()?;
    let keys = Git::new(path, exe)
        .text(&["config", "--includes", "--list", "--name-only", "-z"])
        .ok()?;
    for key in keys.split('\0') {
        // Fixed overrides in Git::command take precedence over user settings.
        if matches!(key, "log.showsignature" | "i18n.logoutputencoding") {
            continue;
        }
        if key.starts_with("extensions.")
            || key.starts_with("log.")
            || key.starts_with("include")
            || key.starts_with("i18n.")
            || key == "core.alternaterefscommand"
        {
            return None;
        }
    }
    Some(digest(&SHA256, &config).as_ref().to_vec())
}
impl Recent {
    pub fn with_config(config: Option<Vec<u8>>) -> Self {
        Self(
            Mutex::default(),
            config.map(|bytes| (Instant::now(), bytes)),
        )
    }
    pub fn clear(&self) {
        let mut s = self.0.lock().unwrap();
        s.page = None;
        s.generation = s.generation.wrapping_add(1)
    }
    pub fn read(&self, g: &Git, q: &Query, c: &Cancel) -> Result<HistoryPage> {
        ensure!(!c.cancelled(), i18n::ui().read_canceled);
        if q.skip != 0
            || q.limit > 400
            || q.follow
            || !q.search.is_empty()
            || !q.author.is_empty()
            || !q.since.is_empty()
            || !q.until.is_empty()
            || q.path.is_some()
            || !matches!(q.revision.as_str(), "" | "HEAD")
        {
            return git_read::history(g, q, c);
        }
        let (generation, page) = {
            let guard = self.0.lock().unwrap();
            (guard.generation, guard.page.clone())
        };
        let Some(inputs) = Inputs::capture(g, c) else {
            return git_read::history(g, q, c);
        };
        if let Some(page) = page
            && page.query == *q
            && page.inputs == inputs
            && page.start.elapsed() < TTL
            && self.0.lock().unwrap().generation == generation
        {
            ensure!(!c.cancelled(), i18n::ui().read_canceled);
            return Ok(page.result.clone());
        }
        let start = Instant::now();
        let native = self
            .1
            .as_ref()
            .filter(|(at, conf)| {
                at.elapsed() < TTL && inputs.files.get(&g.git_dir().join("config")) == Some(conf)
            })
            .and_then(|_| git_read::packed_first_page(g, q, &inputs.files, c));
        let used_native = native.is_some();
        let result = match native {
            Some(page) => page,
            None => git_read::history(g, q, c)?,
        };
        if Inputs::capture(g, c).as_ref() != Some(&inputs) {
            if used_native {
                return git_read::history(g, q, c);
            }
        } else if !result.commits.is_empty() {
            let mut guard = self.0.lock().unwrap();
            if guard.generation == generation && !c.cancelled() {
                guard.page = Some(Arc::new(Page {
                    start,
                    query: q.clone(),
                    inputs,
                    result: result.clone(),
                }));
            }
        }
        ensure!(!c.cancelled(), i18n::ui().read_canceled);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(name: &str) -> Repository {
        let path = PathBuf::from(name);
        let mut repo = Repository::wrap(Git::new(&path, "git")).unwrap();
        let signature = vec![1; 32];
        repo.history = Arc::new(Recent::with_config(Some(signature.clone())));
        let mut inputs = Inputs {
            created: Some(std::time::SystemTime::now()),
            ..Default::default()
        };
        inputs
            .files
            .insert(repo.git.git_dir().join("config"), signature);
        repo.history.0.lock().unwrap().page = Some(Arc::new(Page {
            start: Instant::now(),
            query: Query::default(),
            inputs,
            result: HistoryPage {
                commits: vec![git_model::Commit::default()],
                more: false,
            },
        }));
        repo
    }

    #[test]
    fn transferred_pages_are_bounded_expiring_and_consumed_once() {
        let mut tabs = TabHistory::default();
        for name in ["a", "b", "c", "d"] {
            tabs.remember(&candidate(name));
        }
        assert_eq!(tabs.0.len(), TabHistory::TABS);
        assert_eq!(tabs.0.front().unwrap().0, Path::new("b"));
        let repo = candidate("b");
        repo.clear_previews();
        tabs.restore(&repo);
        assert!(repo.history.0.lock().unwrap().page.is_some());
        repo.clear_previews();
        tabs.restore(&repo);
        assert!(repo.history.0.lock().unwrap().page.is_none());
        tabs.retain(&["d".into()]);
        assert_eq!(tabs.0.len(), 1);
        let mut old = tabs.0.front_mut().unwrap().1.clone();
        tabs.0.clear();
        Arc::get_mut(&mut old).unwrap().start -= TTL;
        tabs.0.push_back(("d".into(), old, 100));
        let d = candidate("d");
        d.clear_previews();
        tabs.restore(&d);
        assert!(d.history.0.lock().unwrap().page.is_none());
        let huge = candidate("large");
        {
            let mut state = huge.history.0.lock().unwrap();
            let page = Arc::get_mut(state.page.as_mut().unwrap()).unwrap();
            page.result.commits[0].subject = String::with_capacity(TabHistory::BUDGET);
        }
        tabs.remember(&huge);
        assert!(tabs.0.is_empty());
    }
}

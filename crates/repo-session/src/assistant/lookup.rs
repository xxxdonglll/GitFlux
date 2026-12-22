//! Read-only evidence broker. Only local Git commands with fixed options and literal searches.
use super::*;
use ai::{Edit, Query, Related};
use std::{collections::BTreeMap, sync::Arc};

pub(super) fn ignored(repo: &Repository, names: &[&str], c: &Cancel) -> Result<BTreeSet<String>> {
    let mut args = vec!["ls-files", "-ci", "--exclude-standard", "-z", "--"];
    args.extend_from_slice(names);
    let data = repo.git.query(&args, c, 16 * 1024 * 1024)?;
    Ok(String::from_utf8(data)?
        .split_terminator('\0')
        .map(str::to_owned)
        .collect())
}
fn repository_path(path: &str) -> bool {
    !path.chars().any(char::is_control) && !path.split('/').any(|p| p.eq_ignore_ascii_case(".git"))
}

pub(super) fn allowed(path: &str) -> bool {
    repository_path(path)
        && !ai::sensitive(path)
        && !path.split('/').any(|p| {
            p.eq_ignore_ascii_case(".gitmodules") || p.eq_ignore_ascii_case(".gitattributes")
        })
}
struct Document {
    name: String,
    raw: String,
    normalized: String,
    editable: bool,
    worktree_only: bool,
    disk: bool,
}
pub(super) struct Library<'a> {
    pub(super) repo: &'a Repository,
    pub(super) source: &'a Repository,
    pub(super) access: RepoAccess,
    round: Option<&'a Round>,
    policy: Option<Arc<ai::ContextPolicy>>,
    c: &'a Cancel,
    paths: BTreeMap<String, String>,
    cache: BTreeMap<usize, Document>,
    bytes: usize,
    loaded: bool,
}
impl<'a> Library<'a> {
    pub fn new(repo: &'a Repository, round: &'a Round, c: &'a Cancel) -> Self {
        Self {
            repo,
            source: repo,
            access: RepoAccess::Git,
            round: Some(round),
            policy: None,
            c,
            paths: BTreeMap::new(),
            cache: BTreeMap::new(),
            bytes: 0,
            loaded: false,
        }
    }
    pub fn for_commit(
        repo: &'a Repository,
        access: RepoAccess,
        policy: Arc<ai::ContextPolicy>,
        c: &'a Cancel,
    ) -> Self {
        Self {
            repo,
            source: repo,
            round: None,
            policy: Some(policy),
            access,
            c,
            paths: BTreeMap::new(),
            cache: BTreeMap::new(),
            bytes: 0,
            loaded: false,
        }
    }
    fn permits(&self, path: &str, text: &str) -> bool {
        match &self.policy {
            Some(policy) => repository_path(path) && policy.permits(path, text),
            None => allowed(path) && !ai::sensitive(text),
        }
    }
    fn catalog(&mut self) -> Result<()> {
        if self.loaded {
            return Ok(());
        }
        let mut excluded = BTreeSet::new();
        if self.access != RepoAccess::All {
            excluded = ignored(self.repo, &[], self.c)?;
            if !std::ptr::eq(self.repo, self.source) {
                excluded.extend(ignored(self.source, &[], self.c)?);
            }
        }
        let data = self
            .repo
            .git
            .query(&["ls-files", "-sz"], self.c, 128 * 1024 * 1024)?;
        for entry in data.split(|b| *b == 0) {
            let Some((meta, name)) = std::str::from_utf8(entry)
                .ok()
                .and_then(|s| s.split_once('\t'))
            else {
                continue;
            };
            let mut fields = meta.split_whitespace();
            if matches!(fields.next(), Some("100644" | "100755"))
                && let Some(oid) = fields.next()
                && fields.next() == Some("0")
                && !excluded.contains(name)
                && self.permits(name, "")
            {
                self.paths.insert(name.into(), oid.into());
            }
        }
        if self.access != RepoAccess::Git {
            let mut args = vec!["ls-files", "--others", "-z"];
            if self.access == RepoAccess::Workspace {
                args.push("--exclude-standard")
            }
            let raw = self.source.git.query(&args, self.c, 128 * 1024 * 1024)?;
            for name in raw
                .split(|b| *b == 0)
                .filter_map(|s| std::str::from_utf8(s).ok())
            {
                if !name.is_empty() && !name.ends_with('/') && self.permits(name, "") {
                    self.paths.entry(name.into()).or_default();
                }
            }
        }
        self.loaded = true;
        Ok(())
    }
    fn save(
        &mut self,
        name: &str,
        raw: String,
        editable: bool,
        worktree_only: bool,
        disk: bool,
    ) -> Result<usize> {
        ensure!(
            self.permits(name, &raw)
                && raw.len() <= limits::LOOKUP_FILE_BYTES
                && self.bytes + raw.len() <= limits::LOOKUP_TOTAL_BYTES,
            i18n::ui().file_unavailable
        );
        let normalized = raw.replace("\r\n", "\n");
        ensure!(
            !normalized.contains('\r') && !normalized.starts_with("version https://git-lfs."),
            i18n::ui().file_unavailable
        );
        let id = self.round.map_or(0, |r| r.inputs.len()) + 1 + self.cache.len();
        self.bytes += raw.len();
        self.cache.insert(
            id,
            Document {
                name: name.into(),
                raw,
                normalized,
                editable,
                worktree_only,
                disk,
            },
        );
        Ok(id)
    }
    fn load(&mut self, name: &str) -> Result<usize> {
        if let Some((&id, _)) = self.cache.iter().find(|(_, d)| d.name == name) {
            return Ok(id);
        }
        let oid = self.paths.get(name).context(i18n::ui().file_unavailable)?;
        let repo = if oid.is_empty() {
            self.source
        } else {
            self.repo
        };
        let path = safe_path(repo.path(), name)?;
        let mut parent = path.parent();
        while let Some(p) = parent.filter(|p| *p != repo.path()) {
            ensure!(!p.join(".git").try_exists()?, i18n::ui().file_unavailable);
            parent = p.parent();
        }
        let index = if oid.is_empty() {
            None
        } else {
            self.repo
                .git
                .local_blob(oid, limits::LOOKUP_FILE_BYTES, self.c)
                .ok()
                .and_then(|v| String::from_utf8(v).ok())
        };
        let meta = path
            .symlink_metadata()
            .ok()
            .filter(|m| m.is_file() && m.len() <= limits::LOOKUP_FILE_BYTES as u64);
        let disk = if meta.is_some() && (self.access != RepoAccess::Git || self.round.is_some()) {
            fs::read_to_string(&path).ok()
        } else {
            None
        };
        let matches = disk
            .as_ref()
            .zip(index.as_ref())
            .is_some_and(|(d, i)| d.replace("\r\n", "\n") == i.replace("\r\n", "\n"));
        let from_disk = matches || self.access != RepoAccess::Git;
        let raw = if from_disk { disk } else { index }.context(i18n::ui().file_unavailable)?;
        // In a continuing operation, Git commits all staged paths as it advances.
        // An auto-merged caller can follow the conflict fix if its index and disk
        // agree. Never carry unstaged or untracked work into a replayed commit.
        let continuing = !std::ptr::eq(self.repo, self.source);
        let worktree_only = !matches
            || (!continuing
                && self
                    .round
                    .is_some_and(|r| r.status.staged.iter().any(|s| s.path == name)));
        let editable = self.round.is_some()
            && from_disk
            && meta.is_some_and(|m| !m.permissions().readonly())
            && (!worktree_only || !continuing);
        self.save(name, raw, editable, worktree_only, from_disk)
    }

    // The model supplies a path, never a Git revision, option, or executable.
    fn historical(&mut self, kind: &str, path: &str, start: usize) -> Result<Vec<Related>> {
        let (reference, path) = if kind == "branch" {
            let (branch, path) = path
                .split_once(':')
                .context(i18n::ui().invalid_ai_response)?;
            // Resolve a literal local branch by exact match. Never pass a model-supplied revision to Git.
            let refs = self.source.git.query(
                &[
                    "for-each-ref",
                    "--format=%(objectname) %(refname:strip=2)",
                    "refs/heads/",
                ],
                self.c,
                8 * 1024 * 1024,
            )?;
            let Some(id) = std::str::from_utf8(&refs)?
                .lines()
                .filter_map(|s| s.split_once(' '))
                .find_map(|(id, n)| (n == branch).then(|| id.to_owned()))
            else {
                return Ok(vec![]);
            };
            (Some(id), path)
        } else {
            (None, path)
        };
        let _ = safe_path(self.repo.path(), path)?;
        if !self.permits(path, "")
            || (self.access != RepoAccess::All
                && (ignored(self.repo, &[path], self.c)?.contains(path)
                    || (!std::ptr::eq(self.repo, self.source)
                        && ignored(self.source, &[path], self.c)?.contains(path))))
        {
            return Ok(vec![]);
        }
        let git = &self.repo.git;
        let data = if kind == "history" {
            git.query(
                &[
                    "log",
                    "--all",
                    "-n",
                    "10",
                    "--no-show-signature",
                    "--format=%h %s",
                    "--",
                    path,
                ],
                self.c,
                32768,
            )
        } else {
            let rev = if let Some(id) = reference.as_deref() {
                id
            } else if kind == "left" {
                "HEAD"
            } else {
                match self.round.and_then(|r| r.status.operation.as_deref()) {
                    Some("merge") => "MERGE_HEAD",
                    Some("rebase") => "REBASE_HEAD",
                    Some("cherry-pick") => "CHERRY_PICK_HEAD",
                    Some("revert") => "REVERT_HEAD",
                    _ => "HEAD^",
                }
            };
            git.query(
                &["cat-file", "blob", &format!("{rev}:{path}")],
                self.c,
                limits::LOOKUP_FILE_BYTES,
            )
        };
        let Some(text) = data.ok().and_then(|b| String::from_utf8(b).ok()) else {
            return Ok(vec![]);
        };
        if text.is_empty() || !self.permits(path, &text) {
            return Ok(vec![]);
        }
        let label = if let Some(id) = reference {
            format!("{path} ({kind} {})", &id[..8])
        } else {
            format!("{path} ({kind})")
        };
        let id = self.save(&label, text, false, false, false)?;
        Ok(vec![self.excerpt(id, start, None, 4096)?])
    }
    fn excerpt(
        &self,
        id: usize,
        start: usize,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Related> {
        let doc = self
            .cache
            .get(&id)
            .context(i18n::ui().invalid_related_file_id)?;
        let text = &doc.normalized;
        let at = if start > 0 {
            start - 1
        } else {
            query.and_then(|q| text.find(q)).map_or(0, |n| {
                text[..n]
                    .bytes()
                    .filter(|b| *b == b'\n')
                    .count()
                    .saturating_sub(5)
            })
        };
        let offset = if at == 0 {
            0
        } else {
            text.match_indices('\n')
                .nth(at - 1)
                .context(i18n::ui().invalid_read_range)?
                .0
                + 1
        };
        let s = &text[offset..];
        let mut end = s.floor_char_boundary(s.len().min(limit));
        if end < s.len() {
            end = s[..end]
                .rfind('\n')
                .context(i18n::ui().line_too_long_in_related_file)?
                + 1;
        }
        Ok(Related {
            file: id,
            path: doc.name.clone(),
            start: at + 1,
            text: s[..end].to_string(),
            more: end < s.len(),
            editable: doc.editable,
        })
    }
    pub fn query(&mut self, q: &Query) -> Result<Vec<Related>> {
        if let Some(round) = self.round {
            round.check_operation(self.repo)?;
            ensure!(
                !self.c.cancelled() && self.repo.tracked()? == round.status,
                i18n::ui().ai_snapshot_changed
            );
        }
        if let Some(id) = q.read {
            return Ok(vec![self.excerpt(id, q.start, None, 8192)?]);
        }
        let key = q.search.as_deref().context(i18n::ui().enter_search_text)?;
        ensure!(
            (2..=200).contains(&key.trim().len())
                && !key.chars().any(char::is_control)
                && (self.policy.is_some() || !ai::sensitive(key)),
            i18n::ui().invalid_ai_response
        );
        if self.round.is_none() {
            // No file IDs survive a commit-packet lookup. Keep the name index
            // but release text so long full analyses don't exhaust a session budget.
            self.cache.clear();
            self.bytes = 0;
        }
        if key == "branches" {
            let refs = self.source.git.query(
                &["for-each-ref", "--format=%(refname:strip=2)", "refs/heads/"],
                self.c,
                8 * 1024 * 1024,
            )?;
            let text = std::str::from_utf8(&refs)?
                .lines()
                .filter(|s| self.permits(s, s))
                .take(500)
                .collect::<Vec<_>>()
                .join("\n");
            if text.is_empty() {
                return Ok(vec![]);
            }
            let id = self.save("[branches]", text, false, false, false)?;
            return Ok(vec![self.excerpt(id, q.start, None, 4096)?]);
        }
        if let Some((kind, path)) = key.split_once(':')
            && matches!(kind, "history" | "left" | "right" | "branch")
        {
            return self.historical(kind, path, q.start);
        }
        self.catalog()?;
        let mut args = vec!["grep", "--no-textconv", "-I", "-l", "-z", "-F"];
        match self.access {
            RepoAccess::Git => args.push("--cached"),
            RepoAccess::Workspace => args.push("--untracked"),
            RepoAccess::All => args.extend(["--untracked", "--no-exclude-standard"]),
        }
        args.extend(["-e", key, "--"]);
        let mut hits = self
            .repo
            .git
            .query(&args, self.c, 16 * 1024 * 1024)
            .unwrap_or_default();
        if self.access != RepoAccess::Git && !std::ptr::eq(self.repo, self.source) {
            hits.extend(
                self.source
                    .git
                    .query(&args, self.c, 16 * 1024 * 1024)
                    .unwrap_or_default(),
            );
        }
        let mut seen = BTreeSet::new();
        let names = self
            .paths
            .keys()
            .map(String::as_str)
            .filter(|n| n.contains(key))
            .chain(
                hits.split(|c| *c == 0)
                    .filter_map(|s| std::str::from_utf8(s).ok()),
            )
            .filter(|n| self.paths.contains_key(*n) && seen.insert(*n))
            .skip(q.start.saturating_sub(1))
            .take(24)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut out = Vec::new();
        for name in names {
            ensure!(!self.c.cancelled(), i18n::ui().search_stopped);
            if let Ok(id) = self.load(&name)
                && let Ok(doc) = self.excerpt(id, 0, Some(key), 2304)
            {
                out.push(doc);
                if out.len() == 5 {
                    break;
                }
            }
        }
        Ok(out)
    }
    pub fn check(&self, skip: &BTreeSet<String>) -> Result<()> {
        for doc in self
            .cache
            .values()
            .filter(|d| d.disk && !skip.contains(&d.name))
        {
            ensure!(
                fs::read(safe_path(
                    if self.paths.get(&doc.name).is_some_and(String::is_empty) {
                        self.source.path()
                    } else {
                        self.repo.path()
                    },
                    &doc.name
                )?)? == doc.raw.as_bytes(),
                i18n::ui().ai_snapshot_changed
            );
        }
        Ok(())
    }
    /// Match the catalog before reading a byte. Never accept a model-supplied OS path.
    pub(super) fn snapshot(&mut self, name: &str) -> Result<(Vec<u8>, bool)> {
        self.catalog()?;
        let id = self.paths.get(name).context(i18n::ui().file_unavailable)?;
        ensure!(self.permits(name, ""), i18n::ui().file_unavailable);
        let disk = self.access != RepoAccess::Git;
        let data = if disk {
            let repo = if id.is_empty() {
                self.source
            } else {
                self.repo
            };
            let path = safe_path(repo.path(), name)?;
            let mut parent = path.parent();
            while let Some(p) = parent.filter(|p| *p != repo.path()) {
                ensure!(!p.join(".git").try_exists()?, i18n::ui().file_unavailable);
                parent = p.parent()
            }
            let meta = path.symlink_metadata()?;
            ensure!(
                meta.is_file() && meta.len() <= limits::FILE_BYTES as u64,
                i18n::ui().file_unavailable
            );
            fs::read(path)?
        } else {
            self.repo.git.local_blob(id, limits::FILE_BYTES, self.c)?
        };
        if let Ok(text) = std::str::from_utf8(&data)
            && !text.contains('\0')
        {
            ensure!(self.permits(name, text), i18n::ui().file_unavailable)
        }
        Ok((data, disk))
    }
    pub(super) fn names(&mut self, pattern: &str, start: usize) -> Result<Vec<String>> {
        self.catalog()?;
        let key = pattern.to_lowercase();
        Ok(self
            .paths
            .keys()
            .filter(|p| p.to_lowercase().contains(&key))
            .skip(start)
            .take(100)
            .cloned()
            .collect())
    }
    pub fn dependencies(&self) -> Vec<(String, Vec<u8>)> {
        self.cache
            .values()
            .filter(|d| d.disk)
            .map(|d| (d.name.clone(), d.raw.as_bytes().to_vec()))
            .collect()
    }
    pub fn repairs(&self, edits: &[Edit]) -> Result<Vec<WriteFile>> {
        let mut changes: BTreeMap<usize, Vec<(usize, usize, &str)>> = BTreeMap::new();
        ensure!(edits.len() <= 48, i18n::ui().extra_edits_too_extensive);
        for e in edits {
            let doc = self
                .cache
                .get(&e.file)
                .filter(|d| d.editable)
                .context(i18n::ui().ai_snapshot_changed)?;
            let text = &doc.normalized;
            let pos = text.find(&e.old).context(i18n::ui().ai_snapshot_changed)?;
            ensure!(
                text.rfind(&e.old) == Some(pos),
                i18n::fmt!(ambiguous_edit_location_in, doc.name)
            );
            let item = (pos, pos + e.old.len(), e.new.as_str());
            let list = changes.entry(e.file).or_default();
            if !list.contains(&item) {
                list.push(item)
            }
        }
        let mut writes = vec![];
        for (id, mut spans) in changes {
            let doc = &self.cache[&id];
            let mut next = doc.normalized.clone();
            spans.sort_unstable();
            let mut end = next.len();
            for (a, b, new) in spans.into_iter().rev() {
                ensure!(b <= end, i18n::fmt!(overlapping_edits_in, doc.name));
                next.replace_range(a..b, new);
                end = a;
            }
            ai::validate_candidate(&doc.name, &next)?;
            if doc.raw.contains("\r\n") {
                ensure!(
                    doc.normalized.replace('\n', "\r\n") == doc.raw,
                    i18n::ui().mixed_line_endings
                );
                next = next.replace('\n', "\r\n");
            }
            writes.push(WriteFile {
                name: doc.name.clone(),
                old: doc.raw.as_bytes().to_vec(),
                new: next.into_bytes(),
                preview: None,
                conflict: false,
                worktree_only: doc.worktree_only,
                explanation: format!(
                    "{} {}",
                    i18n::output_language().catalog().ai_output_related,
                    edits
                        .iter()
                        .filter(|e| e.file == id)
                        .map(|e| e.symbol.as_str())
                        .collect::<Vec<_>>()
                        .join(i18n::output_language().catalog().ai_output_list)
                ),
            })
        }
        Ok(writes)
    }
}

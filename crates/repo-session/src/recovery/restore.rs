use super::*;
use crate::links;
use snapshot::{Entry, index_rows};
use std::sync::MutexGuard;

pub struct RecoveryPlan {
    pub changes: Vec<String>,
    pub commits: Vec<String>,
    pub reason: Option<String>,
    pub interrupted_backup: bool,
    group: RecoveryGroup,
    number: usize,
    before: Snapshot,
    after: Snapshot,
}
impl RecoveryPlan {
    /// Only the links that will actually be recreated need a warning.
    pub fn links_to_restore(&self) -> impl Iterator<Item = (&str, String)> {
        self.after
            .files
            .iter()
            .filter_map(|(name, item)| match item {
                Entry::Link(link) if self.before.files.get(name) != Some(item) => {
                    Some((name.as_str(), link.describe()))
                }
                _ => None,
            })
    }
}
#[derive(Serialize, Deserialize)]
struct Pending {
    group: String,
    point: usize,
    backup: String,
    index_hash: String,
}
impl Repository {
    fn restore_guard(&self) -> Result<fs::File> {
        let guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(safe_path(self.git.git_dir(), "gitflux-restore.guard")?)?;
        guard.try_lock().context(i18n::ui().recovery_interrupted)?;
        Ok(guard)
    }
    fn exclusive(&self) -> Result<MutexGuard<'_, ()>> {
        self.lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))
    }
    pub(super) fn pending_file(&self) -> Result<PathBuf> {
        safe_path(self.git.git_dir(), "gitflux-restore.json")
    }
    pub fn recovery_interrupted(&self) -> bool {
        self.pending_file()
            .and_then(|p| Ok(p.try_exists()?))
            .unwrap_or(true)
    }
    fn receipts(&self) -> Result<PathBuf> {
        safe_path(self.git.common_dir(), "gitflux-pushed")
    }
    pub(crate) fn record_push(&self, id: &str) -> Result<()> {
        ensure!(oid(id), i18n::ui().invalid_commit_id);
        let file = self.receipts()?;
        let mut set: BTreeSet<String> = if file.try_exists()? {
            read(&file)?
        } else {
            BTreeSet::new()
        };
        if set.insert(id.to_owned()) {
            document(&file, &set)?;
        }
        Ok(())
    }
    // A later pull can bring in new upstream commits without publishing local work.
    // Check the intersection *before* excluding that upstream history from older groups.
    pub(crate) fn observe_incoming(&self, pull: &Pull) -> Result<()> {
        for mut g in self.groups()?.into_iter().filter(|g| {
            g.branch == pull.branch
                && !g.published
                && g.target != pull.target
                && !g.imports.contains(&pull.target)
        }) {
            let mut tips = vec![pull.original.clone()];
            tips.extend(g.results.iter().cloned());
            let mut exclude = vec![g.original.clone(), g.target.clone()];
            exclude.extend(g.imports.iter().cloned());
            let previous = self.git.recovery_range(&tips, &exclude)?;
            exclude.push(pull.target.clone());
            if !previous.is_empty() && self.git.recovery_range(&tips, &exclude)? != previous {
                g.published = true;
            } else {
                g.imports.insert(pull.target.clone());
            }
            self.save_group(&g)?;
        }
        Ok(())
    }
    fn affected(&self, g: &RecoveryGroup, s: &Snapshot) -> Result<BTreeSet<String>> {
        let mut tips = vec![s.tip.clone(), s.head.clone()];
        tips.extend(g.results.iter().cloned());
        let mut exclude = vec![g.original.clone(), g.target.clone()];
        exclude.extend(g.imports.iter().cloned());
        self.git.recovery_range(&tips, &exclude)
    }
    fn check_published(&self, g: &RecoveryGroup, before: &Snapshot) -> Result<bool> {
        if g.published {
            return Ok(true);
        }
        let git = &self.git;
        ensure!(
            git.text(&["rev-parse", "--is-shallow-repository"])?.trim() == "false"
                && !git.common_dir().join("info/grafts").try_exists()?,
            i18n::ui().recovery_unknown
        );
        let candidates = self.affected(g, before)?;
        let tips: Vec<_> = candidates.iter().cloned().collect();
        let mut known: Vec<String> = git
            .text(&["for-each-ref", "--format=%(objectname)", "refs/remotes"])?
            .lines()
            .map(str::to_owned)
            .collect();
        let file = self.receipts()?;
        if file.try_exists()? {
            let receipts: BTreeSet<String> = read(&file)?;
            if !receipts.is_disjoint(&candidates) {
                return Ok(true);
            }
            known.extend(receipts);
        }
        let intersects = |mut heads: Vec<String>| -> Result<bool> {
            if tips.is_empty() {
                return Ok(false);
            }
            heads.extend([g.original.clone(), g.target.clone()]);
            let local = git.recovery_range(&tips, &heads)?;
            Ok(!candidates.is_subset(&local))
        };
        if intersects(known)? {
            return Ok(true);
        }
        let urls = git.recovery_endpoints()?;
        ensure!(
            hash(&serde_json::to_vec(&urls)?) == g.endpoints,
            i18n::ui().recovery_unknown
        );
        let task = Transfer::background();
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = task.clone();
        let timer = std::thread::spawn(move || {
            if rx.recv_timeout(std::time::Duration::from_secs(45)).is_err() {
                cancel.cancel()
            }
        });
        let result = git.recovery_remote_heads(&urls, &task);
        let _ = tx.send(());
        let _ = timer.join();
        intersects(result?.into_iter().collect())
    }
    fn guard_recovery(
        &self,
        g: &RecoveryGroup,
        current: &Snapshot,
        target: &Snapshot,
    ) -> Result<()> {
        if self.recovery_interrupted() {
            bail!(i18n::ui().recovery_interrupted)
        }
        if let Some(active) = &current.pull {
            ensure!(
                active.id == g.id || target.pull.as_ref().is_some_and(|p| p.id == active.id),
                i18n::ui().recovery_other
            );
        }
        if target.detached {
            ensure!(
                self.git
                    .text(&[
                        "for-each-ref",
                        "--format=%(worktreepath)",
                        &format!("refs/heads/{}", g.branch)
                    ])?
                    .lines()
                    .all(|s| s.is_empty() || Path::new(s) == self.path()),
                i18n::ui().recovery_other
            );
        }
        if g.published {
            bail!(i18n::ui().recovery_published)
        }
        let current_index = index_rows(&current.index)?;
        let target_index = index_rows(&target.index)?;
        for name in target
            .files
            .keys()
            .map(String::as_str)
            .chain(target_index.keys().copied())
        {
            if target_index
                .get(name)
                .is_some_and(|rows| rows.iter().any(|s| s.starts_with("160000 ")))
            {
                ensure!(
                    current_index.get(name) == target_index.get(name),
                    i18n::fmt!(recovery_path_conflict, name)
                );
                continue;
            }
            if !current.files.contains_key(name)
                && links::metadata(&links::leaf(self.path(), name)?)?.is_some()
            {
                bail!(i18n::fmt!(recovery_path_conflict, name))
            }
        }
        match self.check_published(g, current) {
            Ok(false) => Ok(()),
            Ok(true) => {
                let mut locked = g.clone();
                locked.published = true;
                self.save_group(&locked)?;
                bail!(i18n::ui().recovery_published)
            }
            Err(_) => bail!(i18n::ui().recovery_unknown),
        }
    }
    pub fn plan_recovery(&self, id: &str, number: usize, draft: &str) -> Result<RecoveryPlan> {
        let _guard = self.exclusive()?;
        let group = self.group(id)?;
        ensure!(group.visible, i18n::ui().invalid_pull_record);
        let after = self.load_point(&group, number)?;
        let before = self.snapshot(&group.branch, None, draft)?;
        let old = index_rows(&before.index)?;
        let new = index_rows(&after.index)?;
        let mut changes = BTreeSet::new();
        for name in old.keys().chain(new.keys()) {
            if old.get(name) != new.get(name) {
                changes.insert(name.to_string());
            }
        }
        for name in before.files.keys().chain(after.files.keys()) {
            if before.files.get(name) != after.files.get(name) {
                changes.insert(name.clone());
            }
        }
        let mut reason = self
            .guard_recovery(&group, &before, &after)
            .err()
            .map(|e| format!("{e:#}"));
        let mut keep = vec![after.head.clone(), after.tip.clone(), group.target.clone()];
        keep.extend(group.imports.iter().cloned());
        let commits = self
            .git
            .recovery_range(&[before.head.clone(), before.tip.clone()], &keep)
            .unwrap_or_else(|_| {
                reason = Some(i18n::ui().recovery_unknown.into());
                BTreeSet::new()
            });
        Ok(RecoveryPlan {
            interrupted_backup: group.backup
                && self
                    .pending_file()
                    .and_then(|p| read::<Pending>(&p))
                    .is_ok_and(|p| p.backup == group.id),
            changes: changes.into_iter().collect(),
            commits: commits.into_iter().collect(),
            reason,
            group,
            number,
            before,
            after,
        })
    }
    pub fn recovery_diff(&self, p: &RecoveryPlan, name: &str) -> Result<String> {
        ensure!(
            p.changes.iter().any(|s| s == name),
            i18n::ui().restore_target_changed
        );
        let dir = self.group_dir(&p.group.id)?;
        let from = if let Some(src) = p.before.files.get(name) {
            src.verify(self.path(), name)?;
            match src {
                Entry::File(_) => fs::read(safe_path(self.path(), name)?)?,
                Entry::Link(link) => link.describe().into_bytes(),
            }
        } else {
            vec![]
        };
        let to = match p.after.files.get(name) {
            Some(Entry::File(f)) => f.bytes(self, &dir)?,
            Some(Entry::Link(link)) => link.describe().into_bytes(),
            None => vec![],
        };
        let mut out = String::new();
        let old = index_rows(&p.before.index)?;
        let new = index_rows(&p.after.index)?;
        if old.get(name) != new.get(name) {
            out += &format!("{}\n", i18n::ui().staged);
            for (sign, rows) in [("-", old.get(name)), ("+", new.get(name))] {
                for row in rows.into_iter().flatten() {
                    out += &format!("{sign} {row}\n");
                }
            }
            let stage_bytes = |entries: Option<&Vec<&str>>| -> Result<Vec<u8>> {
                if let Some(entry) = entries
                    .and_then(|r| r.first())
                    .filter(|v| v.ends_with(" 0") && !v.starts_with("160000 "))
                {
                    let id = entry
                        .split(' ')
                        .nth(1)
                        .context(i18n::ui().invalid_object_list)?;
                    return self.git.local_blob(id, 1024 * 1024, &Cancel::default());
                }
                Ok(vec![])
            };
            if let (Ok(a), Ok(b)) = (stage_bytes(old.get(name)), stage_bytes(new.get(name)))
                && !a.contains(&0)
                && !b.contains(&0)
                && let (Ok(a), Ok(b)) = (std::str::from_utf8(&a), std::str::from_utf8(&b))
            {
                out += &similar::TextDiff::from_lines(a, b)
                    .unified_diff()
                    .context_radius(2)
                    .to_string();
            }
        }
        if from == to && !out.is_empty() {
            return Ok(out);
        }
        out += &format!("\n{}\n", i18n::ui().recovery_diff_title);
        if from.len() + to.len() <= 1024 * 1024
            && !from.contains(&0)
            && !to.contains(&0)
            && let (Ok(a), Ok(b)) = (std::str::from_utf8(&from), std::str::from_utf8(&to))
        {
            out += &similar::TextDiff::from_lines(a, b)
                .unified_diff()
                .context_radius(2)
                .to_string();
        } else {
            out += &format!(
                "- {} B  {}\n+ {} B  {}",
                from.len(),
                hash(&from),
                to.len(),
                hash(&to)
            );
        }
        Ok(out)
    }
    // Revalidate protected data under the repository lock. The public plan is never authority.
    pub fn restore_recovery(&self, p: &RecoveryPlan, draft: &str) -> Result<String> {
        let _guard = self.exclusive()?;
        let _claim = self.restore_guard()?;
        ensure!(
            p.reason.is_none()
                && self.group(&p.group.id)? == p.group
                && self.load_point(&p.group, p.number)? == p.after,
            i18n::ui().restore_target_changed
        );
        let g = &p.group;
        let before = &p.before;
        let target = &p.after;
        ensure!(
            before.draft == draft && self.snapshot(&g.branch, None, draft)? == *before,
            i18n::ui().restore_target_changed
        );
        self.guard_recovery(g, before, target)?;
        let root = self.git.git_dir();
        let dir = self.group_dir(&g.id)?;
        let prepared = tempfile::tempdir_in(root)?;
        let index = prepared.path().join("index");
        self.git.recovery_index(&index, target.index.as_bytes())?;
        let paths: BTreeSet<_> = before
            .files
            .keys()
            .chain(target.files.keys())
            .filter(|n| before.files.get(*n) != target.files.get(*n))
            .collect();
        for (i, name) in paths.iter().enumerate() {
            let path = links::leaf(self.path(), name)?;
            if let Some(file) = target.files.get(*name) {
                file.prepare(self, &dir, &prepared.path().join(i.to_string()), name)?;
            }
            if let Some(meta) = links::metadata(&path)?
                && !meta.is_symlink()
            {
                ensure!(
                    meta.is_file() && !meta.permissions().readonly(),
                    "{} · {name}",
                    i18n::ui().recovery_locked
                );
            }
        }
        let mut backup = RecoveryGroup {
            id: now()?.to_string(),
            branch: g.branch.clone(),
            published: false,
            backup: true,
            visible: true,
            original: g.original.clone(),
            target: g.target.clone(),
            imports: g.imports.clone(),
            results: BTreeSet::new(),
            endpoints: g.endpoints.clone(),
            points: vec![],
        };
        self.save_point(&mut backup, "backup", draft, Some(before))?;
        if before.tip != target.tip {
            self.git.recovery_backup_tip(&before.tip)?;
        }
        if before.head != before.tip {
            self.git.recovery_backup_tip(&before.head)?;
        }
        let lock = safe_path(root, "index.lock")?;
        let pending = self.pending_file()?;
        let intent = Pending {
            group: g.id.clone(),
            point: p.number,
            backup: backup.id.clone(),
            index_hash: hash(&fs::read(&index)?),
        };
        fs::OpenOptions::new()
            .write(true)
            .open(&index)?
            .sync_all()?;
        self.guard_recovery(g, before, target)?;
        ensure!(
            !lock.try_exists()?,
            i18n::ui().index_changed_during_recovery
        );
        document(&pending, &intent)?;
        if let Err(e) = fs::hard_link(&index, &lock) {
            fs::remove_file(pending)?;
            return Err(e.into());
        }
        let mut installed = false;
        let result = (|| -> Result<()> {
            ensure!(
                self.snapshot(&g.branch, None, draft)? == *before,
                i18n::ui().restore_target_changed
            );
            for (i, name) in paths.into_iter().enumerate() {
                let path = links::leaf(self.path(), name)?;
                let old = before.files.get(name);
                if let Some(src) = old {
                    src.verify(self.path(), name)?;
                } else {
                    ensure!(
                        links::metadata(&path)?.is_none(),
                        i18n::ui().repository_changed_before_write
                    );
                }
                let new = target.files.get(name);
                let temp = prepared.path().join(i.to_string());
                if new.is_some() {
                    fs::create_dir_all(path.parent().context(i18n::ui().invalid_destination)?)?;
                }
                if matches!(old, Some(Entry::Link(_))) || matches!(new, Some(Entry::Link(_))) {
                    // Move the leaf itself (even a dangling directory link). Never
                    // open its target, hard-link it, or remove a directory tree.
                    let saved = prepared.path().join(format!("old-{i}"));
                    if old.is_some() {
                        fs::rename(&path, &saved)?;
                    }
                    let installed = match new {
                        Some(Entry::Link(link)) => link.create(&path),
                        Some(Entry::File(_)) => fs::hard_link(temp, &path).map_err(Into::into),
                        None => Ok(()),
                    };
                    if let Err(error) = installed {
                        if old.is_some() && links::metadata(&path)?.is_none() {
                            fs::rename(saved, &path)?;
                        }
                        return Err(
                            error.context(format!("{} · {name}", i18n::ui().restore_inconsistent))
                        );
                    }
                } else {
                    let path = safe_path(self.path(), name)?;
                    match (old, new) {
                        (Some(_), Some(_)) => fs::rename(temp, path)?,
                        (None, Some(_)) => fs::hard_link(temp, path)?,
                        (_, None) => fs::remove_file(path)?,
                    }
                }
            }
            self.write_state(before, target)?;
            self.git.recovery_move(
                &g.branch,
                &before.tip,
                &target.tip,
                target.detached.then_some(target.head.as_str()),
            )?;
            fs::rename(&lock, safe_path(root, "index")?)?;
            installed = true;
            ensure!(
                self.snapshot(&g.branch, None, &target.draft)? == *target,
                i18n::ui().restore_inconsistent
            );
            fs::remove_file(pending)?;
            Ok(())
        })();
        if !installed && lock.try_exists()? && hash(&fs::read(&lock)?) == intent.index_hash {
            fs::remove_file(&lock)?;
        }
        self.clear_previews();
        result.context(i18n::ui().recovery_interrupted)?;
        Ok(target.draft.clone())
    }
    fn write_state(&self, before: &Snapshot, target: &Snapshot) -> Result<()> {
        let root = self.git.git_dir();
        for (name, bytes) in &before.state {
            let path = safe_path(root, name)?;
            ensure!(
                fs::read(&path)? == *bytes,
                i18n::ui().restore_target_changed
            );
            if !target.state.contains_key(name) {
                fs::remove_file(path)?;
            }
        }
        if before.state.keys().any(|k| k.starts_with("rebase-merge/"))
            && !target.state.keys().any(|k| k.starts_with("rebase-merge/"))
        {
            fs::remove_dir(safe_path(root, "rebase-merge")?)?;
        }
        for (name, bytes) in &target.state {
            let path = safe_path(root, name)?;
            ensure!(
                before.state.contains_key(name) || !path.try_exists()?,
                i18n::ui().restore_target_changed
            );
            fs::create_dir_all(path.parent().context(i18n::ui().invalid_destination)?)?;
            store(&path, bytes)?;
        }
        let same = before
            .pull
            .as_ref()
            .zip(target.pull.as_ref())
            .is_some_and(|(a, b)| a.id == b.id);
        if let Some(t) = &before.pull
            && !same
        {
            fs::remove_file(safe_path(root, "gitflux-pull.json")?)?;
            self.git.pull_refs(
                &format!("refs/gitflux/pull/{}", t.id),
                &t.original,
                t.stash.as_deref(),
                false,
            )?;
        }
        if let Some(t) = &target.pull {
            if !same {
                self.git.pull_refs(
                    &format!("refs/gitflux/pull/{}", t.id),
                    &t.original,
                    t.stash.as_deref(),
                    true,
                )?;
            }
            self.log_pull(t, !same)?;
        }
        Ok(())
    }
    /// End the warning after explicit review of the independent safety backup.
    /// No Git state, user file, or saved checkpoint is changed here.
    pub fn keep_interrupted_state(&self, plan: &RecoveryPlan, draft: &str) -> Result<()> {
        let _guard = self.exclusive()?;
        let _claim = self.restore_guard()?;
        let file = self.pending_file()?;
        let pending: Pending = read(&file)?;
        ensure!(
            plan.group.backup
                && plan.group.id == pending.backup
                && self.group(&pending.backup)? == plan.group
                && self.load_point(&plan.group, 0)? == plan.after
                && !safe_path(self.git.git_dir(), "index.lock")?.try_exists()?
                && self.snapshot(&plan.group.branch, None, draft)? == plan.before,
            i18n::ui().restore_target_changed
        );
        fs::remove_file(file)?;
        Ok(())
    }
    /// On restart acknowledge only a fully verified write. Never replay an ambiguous operation.
    pub fn check_recovery(&self) -> Result<()> {
        let _guard = self.exclusive()?;
        let file = self.pending_file()?;
        if !file.try_exists()? {
            return Ok(());
        }
        let _claim = self.restore_guard()?;
        let pending: Pending = read(&file)?;
        let lock = safe_path(self.git.git_dir(), "index.lock")?;
        if lock.try_exists()? {
            ensure!(
                hash(&fs::read(&lock)?) == pending.index_hash,
                i18n::ui().recovery_interrupted
            );
            fs::remove_file(&lock)?;
        }
        let group = self.group(&pending.group)?;
        let point = self.load_point(&group, pending.point)?;
        let before = self.load_point(&self.group(&pending.backup)?, 0)?;
        let actual = self.snapshot(&group.branch, None, "")?;
        let mut expected = point;
        let mut original = before;
        expected.draft.clear();
        original.draft.clear();
        ensure!(
            actual == expected || actual == original,
            i18n::ui().recovery_interrupted
        );
        fs::remove_file(file)?;
        Ok(())
    }
}

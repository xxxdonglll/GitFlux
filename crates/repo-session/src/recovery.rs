//! Durable, per-worktree pull checkpoints. Git pins tracked objects only.
//! Private work and operation metadata live alongside the worktree's Git directory.
use super::{
    Cancel, Repository, Transfer,
    pull::{Pull, safe_path},
};
use anyhow::{Context, Result, bail, ensure};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
mod pending;
mod snapshot;
use snapshot::Snapshot;
mod restore;
pub use restore::RecoveryPlan;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecoveryPoint {
    pub time: u64,
    pub phase: String,
    checksum: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecoveryGroup {
    pub id: String,
    pub branch: String,
    pub points: Vec<RecoveryPoint>,
    pub backup: bool,
    pub published: bool,
    visible: bool,
    original: String,
    target: String,
    results: BTreeSet<String>,
    #[serde(default)]
    imports: BTreeSet<String>,
    endpoints: String,
}
#[derive(Debug, PartialEq, Eq)]
pub struct RetentionPlan {
    pub limit: usize,
    pub remove: Vec<RecoveryGroup>,
    previous: usize,
}
fn now() -> Result<u128> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos())
}
fn hash(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_digit())
}
fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn store(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().context(i18n::ui().invalid_destination)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}
fn document<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let data = serde_json::to_vec(value)?;
    store(path, &[hash(&data).as_bytes(), b"\n", &data].concat())
}
fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = fs::read(path)?;
    ensure!(
        bytes.len() > 65 && hash(&bytes[65..]).as_bytes() == &bytes[..64],
        i18n::ui().invalid_pull_record
    );
    Ok(serde_json::from_slice(&bytes[65..])?)
}
impl Repository {
    fn recovery_root(&self) -> Result<PathBuf> {
        safe_path(self.git.git_dir(), "gitflux-recovery")
    }
    fn group_dir(&self, id: &str) -> Result<PathBuf> {
        ensure!(valid_id(id), i18n::ui().invalid_pull_record);
        safe_path(&self.recovery_root()?, id)
    }
    fn group(&self, id: &str) -> Result<RecoveryGroup> {
        let g: RecoveryGroup = read(&safe_path(&self.group_dir(id)?, "record")?)?;
        ensure!(
            g.id == id
                && !g.points.is_empty()
                && oid(&g.original)
                && oid(&g.target)
                && g.results.iter().chain(&g.imports).all(|s| oid(s)),
            i18n::ui().invalid_pull_record
        );
        Ok(g)
    }
    fn save_group(&self, g: &RecoveryGroup) -> Result<()> {
        let path = safe_path(&self.group_dir(&g.id)?, "record")?;
        document(&path, g)?;
        ensure!(self.group(&g.id)? == *g, i18n::ui().invalid_pull_record);
        Ok(())
    }
    fn endpoint_key(&self) -> Result<String> {
        Ok(hash(&serde_json::to_vec(&self.git.recovery_endpoints()?)?))
    }
    fn save_point(
        &self,
        g: &mut RecoveryGroup,
        phase: &str,
        draft: &str,
        expected: Option<&Snapshot>,
        task: Option<&Transfer>,
    ) -> Result<()> {
        let dir = self.group_dir(&g.id)?;
        let pending = if g.points.is_empty() {
            let root = self.recovery_root()?;
            fs::create_dir_all(&root)?;
            Some(pending::Pending::new(&root)?)
        } else {
            None
        };
        let work = pending
            .as_ref()
            .map_or(dir.as_path(), pending::Pending::path);
        let point = self.snapshot_observed(&g.branch, Some(work), draft, task)?;
        if let Some(expected) = expected {
            ensure!(point == *expected, i18n::ui().restore_target_changed);
        }
        let n = g.points.len();
        let bytes = serde_json::to_vec(&point)?;
        let file = safe_path(work, &format!("{n}.json"))?;
        store(&file, &bytes)?;
        ensure!(fs::read(&file)? == bytes, i18n::ui().invalid_pull_record);
        if let Some(t) = task {
            t.seal(i18n::ui().pull_sealing)?;
        }
        if let Some(pending) = pending {
            pending.publish(&dir)?;
        }
        point.pin(self, &g.id, n, &g.target)?;
        g.points.push(RecoveryPoint {
            time: (now()? / 1_000_000_000) as u64,
            phase: phase.into(),
            checksum: hash(&bytes),
        });
        self.save_group(g)
    }
    fn load_point(&self, g: &RecoveryGroup, n: usize) -> Result<Snapshot> {
        let info = g.points.get(n).context(i18n::ui().invalid_pull_record)?;
        let dir = self.group_dir(&g.id)?;
        let data = fs::read(safe_path(&dir, &format!("{n}.json"))?)?;
        ensure!(hash(&data) == info.checksum, i18n::ui().invalid_pull_record);
        let point: Snapshot = serde_json::from_slice(&data)?;
        point.validate(&g.branch)?;
        Ok(point)
    }
    pub(super) fn start_recovery(&self, t: &Pull, draft: &str, task: &Transfer) -> Result<()> {
        task.begin(i18n::ui().pull_listing_files)?;
        let mut g = RecoveryGroup {
            id: t.id.clone(),
            branch: t.branch.clone(),
            backup: false,
            published: false,
            visible: false,
            original: t.original.clone(),
            target: t.target.clone(),
            points: vec![],
            results: BTreeSet::new(),
            imports: BTreeSet::new(),
            endpoints: self.endpoint_key().unwrap_or_default(),
        };
        self.save_point(&mut g, "pull", draft, None, Some(task))
    }
    pub(super) fn show_recovery(&self, t: &Pull) -> Result<()> {
        // An older pull or an isolated rehearsal has no private checkpoint directory.
        if !self.group_dir(&t.id)?.try_exists()? {
            return Ok(());
        }
        let mut g = self.group(&t.id)?;
        g.visible = true;
        if let Some(id) = &t.integrated
            && g.results.insert(id.clone())
        {
            self.git.pin_recovery_result(&g.id, id)?;
        }
        self.save_group(&g)
    }
    pub(super) fn confirm_recovery(&self, t: &Pull, draft: &str) -> Result<()> {
        ensure!(
            !self.recovery_interrupted(),
            i18n::ui().recovery_interrupted
        );
        if !self.group_dir(&t.id)?.try_exists()? {
            // Upgrade in the middle of a pull. Do not invent a pre-pull snapshot.
            let mut g = RecoveryGroup {
                id: t.id.clone(),
                branch: t.branch.clone(),
                backup: false,
                published: false,
                visible: true,
                original: t.original.clone(),
                target: t.target.clone(),
                points: vec![],
                results: BTreeSet::new(),
                imports: BTreeSet::new(),
                endpoints: self.endpoint_key().unwrap_or_default(),
            };
            return self.save_point(&mut g, Self::checkpoint_phase(t), draft, None, None);
        }
        let mut g = self.group(&t.id)?;
        g.visible = true;
        self.save_point(&mut g, Self::checkpoint_phase(t), draft, None, None)
    }
    fn checkpoint_phase(t: &Pull) -> &'static str {
        if t.restoring() {
            "work"
        } else if t.rebase {
            "rebase"
        } else {
            "merge"
        }
    }
    pub(super) fn finish_recovery(&self, t: &Pull) -> Result<()> {
        if !self.group_dir(&t.id)?.try_exists()? {
            return Ok(());
        }
        let mut g = self.group(&t.id)?;
        if !g.visible {
            return self.remove_group(&g);
        }
        if let Some(id) = &t.integrated
            && g.results.insert(id.clone())
        {
            self.git.pin_recovery_result(&g.id, id)?;
        }
        self.save_group(&g)?;
        Ok(())
    }
    fn groups(&self) -> Result<Vec<RecoveryGroup>> {
        let root = self.recovery_root()?;
        let mut items = vec![];
        if root.try_exists()? {
            for item in fs::read_dir(&root)? {
                let name = item?.file_name();
                let Some(id) = name.to_str().filter(|n| valid_id(n)) else {
                    continue;
                };
                if !safe_path(&self.group_dir(id)?, "record")?.try_exists()? {
                    continue;
                }
                let g = self.group(id)?;
                if g.visible {
                    items.push(g);
                }
            }
        }
        items.sort_by(|a, b| a.backup.cmp(&b.backup).then_with(|| b.id.cmp(&a.id)));
        Ok(items)
    }
    pub fn recovery_groups(&self) -> Result<Vec<RecoveryGroup>> {
        let _lock = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        self.groups()
    }
    fn removal_files(&self, g: &RecoveryGroup) -> Result<Vec<PathBuf>> {
        let path = self.group_dir(&g.id)?;
        ensure!(
            !g.backup && self.group(&g.id)? == *g,
            i18n::ui().restore_target_changed
        );
        // Never recursively delete a path supplied by a manifest.
        let mut files = Vec::new();
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!(i18n::ui().unsupported_path))?;
            ensure!(
                entry.file_type()?.is_file()
                    && !entry.metadata()?.permissions().readonly()
                    && (name == "record"
                        || name.strip_suffix(".json").is_some_and(valid_id)
                        || name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())),
                i18n::ui().recovery_locked
            );
            if name != "record" {
                files.push(safe_path(&path, &name)?);
            }
        }
        Ok(files)
    }
    fn remove_group(&self, g: &RecoveryGroup) -> Result<()> {
        let path = self.group_dir(&g.id)?;
        let files = self.removal_files(g)?;
        self.git.drop_recovery_refs(&g.id)?;
        for file in files {
            fs::remove_file(file)?;
        }
        fs::remove_file(path.join("record"))?;
        fs::remove_dir(path)?;
        Ok(())
    }
    pub fn recovery_limit(&self) -> Result<usize> {
        let file = safe_path(self.git.common_dir(), "gitflux-recovery-limit")?;
        if !file.try_exists()? {
            return Ok(3);
        }
        let n = read(&file)?;
        ensure!(n > 0, i18n::ui().invalid_pull_record);
        Ok(n)
    }
    fn retention(&self, limit: usize) -> Result<RetentionPlan> {
        ensure!(limit > 0, i18n::ui().invalid_pull_record);
        let mut counts = BTreeMap::new();
        let mut remove = vec![];
        let active = self.active_pull();
        let pending = self.pending_file()?.try_exists()?;
        for g in self.groups()?.into_iter().filter(|g| !g.backup) {
            if pending || active.as_ref() == Some(&g.id) {
                continue;
            }
            let n = counts.entry(g.branch.clone()).or_insert(0);
            *n += 1;
            if *n > limit {
                remove.push(g);
            }
        }
        Ok(RetentionPlan {
            previous: self.recovery_limit()?,
            limit,
            remove,
        })
    }
    pub fn plan_retention(&self, limit: usize) -> Result<RetentionPlan> {
        let _lock = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        self.retention(limit)
    }
    pub fn apply_retention(&self, p: RetentionPlan) -> Result<()> {
        let _lock = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        ensure!(
            p == self.retention(p.limit)?,
            i18n::ui().restore_target_changed
        );
        for g in &p.remove {
            self.removal_files(g)?;
        }
        document(
            &safe_path(self.git.common_dir(), "gitflux-recovery-limit")?,
            &p.limit,
        )?;
        for g in p.remove {
            self.remove_group(&g)?;
        }
        Ok(())
    }
    pub(super) fn trim_recovery(&self, t: &Pull) -> Result<()> {
        if !self.group_dir(&t.id)?.try_exists()? {
            return Ok(());
        }
        let g = self.group(&t.id)?;
        let old: Vec<_> = self
            .retention(self.recovery_limit()?)?
            .remove
            .into_iter()
            .filter(|old| old.branch == g.branch && old.id != g.id)
            .collect();
        if old.is_empty() {
            return Ok(());
        }
        // Never evict an older fallback until every private file in the new group is intact.
        let dir = self.group_dir(&g.id)?;
        let mut verified = BTreeSet::new();
        for n in 0..g.points.len() {
            for file in self.load_point(&g, n)?.files.into_values() {
                if file.private && verified.insert(file.id.clone()) {
                    let path = safe_path(&dir, &file.id)?;
                    ensure!(
                        snapshot::File::capture(&path, None, None)?.id == file.id,
                        i18n::ui().invalid_pull_record
                    );
                }
            }
        }
        for group in old {
            self.remove_group(&group)?;
        }
        Ok(())
    }
}

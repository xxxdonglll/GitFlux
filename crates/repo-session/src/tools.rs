//! Exact byte snapshots for external tools. Never run a repository-defined tool.
use crate::{Cancel, Repository};
use anyhow::{Context, Result, ensure};
use git_model::{Change, Side, Unmerged};
use std::path::{Path, PathBuf};
const LIMIT: usize = 32 * 1024 * 1024;

pub struct ToolInputs {
    _temp: tempfile::TempDir,
    pub files: Vec<PathBuf>,
}
impl ToolInputs {
    fn new() -> Result<Self> {
        Ok(Self {
            _temp: tempfile::tempdir()?,
            files: vec![],
        })
    }
    fn add(&mut self, name: &str, path: &str, bytes: &[u8]) -> Result<()> {
        let mut file = self._temp.path().join(name);
        if let Some(ext) = Path::new(path)
            .extension()
            .and_then(|p| p.to_str())
            .filter(|e| e.len() <= 24 && e.chars().all(char::is_alphanumeric))
        {
            file.set_extension(ext);
        }
        std::fs::write(&file, bytes)?;
        self.files.push(file);
        Ok(())
    }
}
impl Repository {
    fn blob(&self, object: &str) -> Result<Vec<u8>> {
        self.git
            .query(&["cat-file", "blob", object], &Cancel::default(), LIMIT)
            .context(i18n::ui().external_input_failed)
    }
    pub fn compare_inputs(
        &self,
        file: &Change,
        revision: &str,
        base: Option<&str>,
    ) -> Result<ToolInputs> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let is_oid =
            |v: &str| matches!(v.len(), 40 | 64) && v.bytes().all(|c| c.is_ascii_hexdigit());
        let path = &file.path;
        let old = file.old_path.as_deref().unwrap_or(path);
        ensure!(file.code != 'U', i18n::ui().use_merge_tool);
        let (left, right) = match file.side {
            Side::Commit => {
                ensure!(
                    is_oid(revision) && base.is_none_or(is_oid),
                    i18n::ui().select_a_specific_commit
                );
                let previous = base
                    .map(String::from)
                    .unwrap_or_else(|| format!("{revision}^"));
                (
                    format!("{previous}:{old}"),
                    Some(format!("{revision}:{path}")),
                )
            }
            Side::Index => (format!("HEAD:{old}"), Some(format!(":{path}"))),
            Side::Worktree => (format!(":{old}"), None),
        };
        let mut files = ToolInputs::new()?;
        if matches!(file.code, 'A' | '?') {
            files.add("left", old, &[])?;
        } else {
            files.add("left", old, &self.blob(&left)?)?;
        }
        if file.code == 'D' {
            files.add("right", path, &[])?;
        } else if let Some(spec) = right {
            files.add("right", path, &self.blob(&spec)?)?;
        } else {
            use std::io::Read;
            let full = self.path().join(path);
            ensure!(
                full.symlink_metadata()?.is_file()
                    && full
                        .canonicalize()?
                        .starts_with(self.path().canonicalize()?),
                i18n::ui().choose_a_regular_file_in_the_repository
            );
            let mut bytes = vec![];
            let file = std::fs::File::open(full)?;
            ensure!(
                file.metadata()?.len() <= LIMIT as u64,
                i18n::ui().working_file_exceeds_32_mi_b_use
            );
            file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() <= LIMIT,
                i18n::ui().working_file_exceeds_32_mi_b
            );
            files.add("right", path, &bytes)?;
        }
        Ok(files)
    }
    pub fn merge_inputs(&self, conflict: &Unmerged) -> Result<ToolInputs> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))?;
        let status = git_read::tracked_status(&self.git, &Cancel::default())?;
        ensure!(
            status.unmerged.contains(conflict),
            i18n::ui().conflict_changed_refresh
        );
        ensure!(conflict.mergeable(), i18n::ui().external_merge_unsupported);
        let mut files = ToolInputs::new()?;
        for (n, label) in ["base", "local", "remote"].iter().enumerate() {
            match conflict.modes[n].as_str() {
                "000000" if n == 0 => files.add(label, &conflict.path, &[])?,
                "100644" | "100755" => {
                    files.add(label, &conflict.path, &self.blob(&conflict.stages[n])?)?
                }
                _ => anyhow::bail!(i18n::ui().manual_conflict_required),
            }
        }
        Ok(files)
    }
}

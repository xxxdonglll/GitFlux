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
            .context("无法读取外部工具输入。请核对版本和文件，单侧最多 32 MiB")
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
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        let is_oid =
            |v: &str| matches!(v.len(), 40 | 64) && v.bytes().all(|c| c.is_ascii_hexdigit());
        let path = &file.path;
        let old = file.old_path.as_deref().unwrap_or(path);
        ensure!(file.code != 'U', "请使用外部合并工具处理冲突");
        let (left, right) = match file.side {
            Side::Commit => {
                ensure!(
                    is_oid(revision) && base.is_none_or(is_oid),
                    "请选择明确的目标提交"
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
                "请选择仓库内的普通文件"
            );
            let mut bytes = vec![];
            let file = std::fs::File::open(full)?;
            ensure!(
                file.metadata()?.len() <= LIMIT as u64,
                "工作文件大于 32 MiB，请直接使用编辑器"
            );
            file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= LIMIT, "工作文件超过 32 MiB");
            files.add("right", path, &bytes)?;
        }
        Ok(files)
    }
    pub fn merge_inputs(&self, conflict: &Unmerged) -> Result<ToolInputs> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("仓库任务异常"))?;
        let status = git_read::tracked_status(&self.git, &Cancel::default())?;
        ensure!(status.unmerged.contains(conflict), "冲突已变化，请刷新");
        ensure!(
            conflict.mergeable(),
            "删除、符号链接和子模块冲突无法使用外部合并工具"
        );
        let mut files = ToolInputs::new()?;
        for (n, label) in ["base", "local", "remote"].iter().enumerate() {
            match conflict.modes[n].as_str() {
                "000000" if n == 0 => files.add(label, &conflict.path, &[])?,
                "100644" | "100755" => {
                    files.add(label, &conflict.path, &self.blob(&conflict.stages[n])?)?
                }
                _ => anyhow::bail!("删除、符号链接及子模块冲突请手动处理"),
            }
        }
        Ok(files)
    }
}

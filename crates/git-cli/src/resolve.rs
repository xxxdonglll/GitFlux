use super::Git;
use anyhow::{Context, Result, ensure};
use git_model::{Resolution, Unmerged};

impl Git {
    fn record_stage(&self, path: &str, mode: &str, id: &str) -> Result<String> {
        ensure!(
            matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "冲突对象无效"
        );
        self.write(
            &["update-index", "--add", "--cacheinfo", mode, id, path],
            None,
        )
    }
    fn mark_resolved(&self, file: &Unmerged) -> Result<String> {
        let path = &file.path;
        let location = self.dir().join(path);
        if file.gitlink() {
            ensure!(
                location.symlink_metadata().is_ok_and(|m| m.is_dir())
                    && location
                        .join(".git")
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() || m.is_dir()),
                "未找到已检出的子模块，请采用一侧，或先在子模块内完成提交"
            );
            let head = self.text(&[
                "-C",
                path,
                "rev-parse",
                "--show-prefix",
                "--verify",
                "HEAD^{commit}",
            ])?;
            let (prefix, id) = head.split_once('\n').context("无法确认子模块目录")?;
            ensure!(prefix.trim().is_empty(), "请选择子模块根目录");
            let conflicts = self.text(&["-C", path, "ls-files", "--unmerged"])?;
            ensure!(conflicts.is_empty(), "请先解决子模块内部的冲突");
            return self.record_stage(path, "160000", id.trim());
        }
        if let Ok(meta) = location.symlink_metadata() {
            ensure!(!meta.is_dir(), "不能将冲突路径下的整个目录标记为已解决");
            ensure!(
                !file.symlink() || meta.is_symlink(),
                "请先创建真实符号链接或直接采用一侧"
            );
        }
        self.write(&["add", "-A", "--", path], None)
    }
    pub(super) fn resolve(&self, file: &Unmerged, choice: Resolution) -> Result<String> {
        let path = &file.path;
        ensure!(!path.is_empty() && !path.contains('\0'), "无效的冲突路径");
        let (idx, option) = match choice {
            Resolution::Ours => (1, "--ours"),
            Resolution::Theirs => (2, "--theirs"),
            Resolution::Mark => return self.mark_resolved(file),
        };
        let mode = file.modes[idx].as_str();
        let id = &file.stages[idx];
        match mode {
            // The superproject owns the link, never the submodule's working files.
            "160000" => self.record_stage(path, mode, id),
            "000000" if file.gitlink() => {
                self.write(&["update-index", "--force-remove", "--", path], None)
            }
            "000000" => self.write(&["rm", "--", path], None),
            "100644" | "100755" | "120000" => {
                ensure!(
                    !file.gitlink(),
                    "子模块与普通文件类型冲突，请先手动核对路径"
                );
                self.write(&["checkout", option, "--", path], None)?;
                // With core.symlinks=false checkout materializes a plain file.
                // Staging the reviewed object preserves 120000 and the exact link text.
                self.record_stage(path, mode, id)
            }
            _ => anyhow::bail!("不支持的冲突类型"),
        }
    }
}

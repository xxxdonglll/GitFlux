use super::Git;
use anyhow::{Context, Result, ensure};
use git_model::{Resolution, Unmerged};

impl Git {
    fn record_stage(&self, path: &str, mode: &str, id: &str) -> Result<String> {
        ensure!(
            matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()),
            i18n::ui().invalid_conflict_object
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
                i18n::ui().no_checked_out_submodule_choose_a_side
            );
            let head = self.text(&[
                "-C",
                path,
                "rev-parse",
                "--show-prefix",
                "--verify",
                "HEAD^{commit}",
            ])?;
            let (prefix, id) = head
                .split_once('\n')
                .context(i18n::ui().cannot_verify_submodule_directory)?;
            ensure!(prefix.trim().is_empty(), i18n::ui().select_submodule_root);
            let conflicts = self.text(&["-C", path, "ls-files", "--unmerged"])?;
            ensure!(conflicts.is_empty(), i18n::ui().unresolved_submodule);
            return self.record_stage(path, "160000", id.trim());
        }
        if let Ok(meta) = location.symlink_metadata() {
            ensure!(!meta.is_dir(), i18n::ui().conflict_directory_error);
            ensure!(
                !file.symlink() || meta.is_symlink(),
                i18n::ui().create_a_real_symlink_or_select_one
            );
        }
        self.write(&["add", "-A", "--", path], None)
    }
    pub(super) fn resolve(&self, file: &Unmerged, choice: Resolution) -> Result<String> {
        let path = &file.path;
        ensure!(
            !path.is_empty() && !path.contains('\0'),
            i18n::ui().invalid_conflict_path
        );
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
                ensure!(!file.gitlink(), i18n::ui().submodule_type_conflict);
                self.write(&["checkout", option, "--", path], None)?;
                // With core.symlinks=false checkout materializes a plain file.
                // Staging the reviewed object preserves 120000 and the exact link text.
                self.record_stage(path, mode, id)
            }
            _ => anyhow::bail!(i18n::ui().unsupported_conflict_type),
        }
    }
}

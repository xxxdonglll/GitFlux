//! Classify launch failures at the process boundary, before parsing Git output.
use std::{
    fmt, io,
    path::Path,
    process::{Child, Command},
};

#[derive(Debug)]
pub struct MissingGit;

impl std::error::Error for MissingGit {}

impl fmt::Display for MissingGit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(windows)]
        let message = i18n::ui().git_missing_windows;
        #[cfg(not(windows))]
        let message = i18n::ui().git_missing;
        f.write_str(message)
    }
}

pub(super) fn spawn(command: &mut Command, context: &'static str) -> anyhow::Result<Child> {
    command.spawn().map_err(|error| {
        // A missing working directory can also produce NotFound. Probe only
        // after a failed launch, never on the hot path or after Git has run.
        if error.kind() == io::ErrorKind::NotFound {
            if let Some(dir) = command.get_current_dir()
                && !dir.is_dir()
            {
                return anyhow::Error::new(error).context(i18n::ui().working_tree_access_error);
            }
            let exe = Path::new(command.get_program());
            if exe.components().count() == 1 || matches!(exe.try_exists(), Ok(false)) {
                return MissingGit.into();
            }
        }
        anyhow::Error::new(error).context(context)
    })
}

#[cfg(test)]
mod tests {
    use super::MissingGit;
    use crate::{Git, Transfer};

    #[test]
    fn missing_git_is_identifiable_for_reads_writes_and_clone() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let exe = dir.join("not-installed").join("git.exe");
        let target = dir.join("new");
        let errors = [
            Git::open(dir, &exe).unwrap_err(),
            Git::create(&target, &exe, None).unwrap_err(),
            Git::create_with_transfer(
                &target,
                &exe,
                Some("https://example.invalid/example.git"),
                &Transfer::default(),
            )
            .unwrap_err(),
        ];
        for error in errors {
            assert!(error.is::<MissingGit>(), "{error:#}");
            assert!(error.to_string().contains("Git 与身份"));
        }
        assert!(!target.exists());
    }

    #[test]
    fn missing_workdir_and_git_exit_errors_are_not_missing_git() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("gone");
        let err = Git::new(&missing, missing.join("git.exe"))
            .text(&["--version"])
            .unwrap_err();
        assert!(!err.is::<MissingGit>());
        let err = Git::new(root.path(), "git")
            .text(&["--gitflux-invalid-option"])
            .unwrap_err();
        assert!(!err.is::<MissingGit>());
        assert!(Git::new(root.path(), "git").text(&["--version"]).is_ok());
    }
}

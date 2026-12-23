//! Optional project-local opt-in. A model cannot select an executable or supply arguments.
use super::*;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
mod unity;

#[derive(Default)]
pub struct Verification {
    pub isolated: bool,
    pub checker: Option<PathBuf>,
    pub unity: Option<PathBuf>,
}
fn run_tool(
    repo: &Repository,
    exe: &Path,
    dir: &Path,
    args: &[&str],
    isolated: bool,
    c: &Cancel,
) -> Result<()> {
    ensure!(
        exe.is_absolute()
            && exe.symlink_metadata().is_ok_and(|m| m.is_file())
            && !exe.canonicalize()?.starts_with(repo.path().canonicalize()?),
        i18n::ui().external_validator_required
    );
    #[cfg(windows)]
    ensure!(
        exe.extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("exe")),
        i18n::ui().choose_a_trusted_exe
    );
    ensure!(!c.cancelled(), i18n::ui().validation_canceled);
    if isolated {
        #[cfg(not(windows))]
        bail!(i18n::ui().agent_isolation);
        #[cfg(windows)]
        {
            let exit = conflict_sandbox::job::validate(
                exe,
                dir,
                args,
                super::limits::VALIDATION_TIMEOUT,
                &|| c.cancelled(),
            )
            .context(i18n::ui().agent_isolation)?;
            ensure!(!c.cancelled(), i18n::ui().validation_canceled);
            let code = exit.context(i18n::ui().validation_timed_out)?;
            ensure!(code != 2, i18n::ui().no_matching_validation_cases);
            ensure!(code == 0, i18n::ui().validation_failed);
            return Ok(());
        }
    }
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(dir)
        .env_clear()
        .env("TEMP", dir)
        .env("TMP", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", &root)
                .env("PATH", Path::new(&root).join("System32"));
        }
    }
    let mut child = cmd.spawn().context(i18n::ui().cannot_start_validator)?;
    let start = Instant::now();
    loop {
        if c.cancelled() || start.elapsed() > super::limits::VALIDATION_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            bail!(if c.cancelled() {
                i18n::ui().validation_canceled
            } else {
                i18n::ui().validation_timed_out
            })
        }
        if let Some(status) = child.try_wait()? {
            if status.code() == Some(2) {
                bail!(i18n::ui().no_matching_validation_cases)
            }
            ensure!(status.success(), i18n::ui().validation_failed);
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}
fn export(
    repo: &Repository,
    writes: &[WriteFile],
    dir: &Path,
    isolated: bool,
    c: &Cancel,
) -> Result<()> {
    let list = repo.git.query(&["ls-files", "-sz"], c, 16 * 1024 * 1024)?;
    let ignored = lookup::ignored(repo, &[], c)?;
    let mut files = vec![];
    let mut size = 0;
    for entry in std::str::from_utf8(&list)?.split_terminator('\0') {
        let (meta, path) = entry
            .split_once('\t')
            .context(i18n::ui().ai_snapshot_changed)?;
        if writes.iter().any(|w| w.name == path) {
            continue;
        }
        let mut fields = meta.split_whitespace();
        let mode = fields.next();
        let oid = fields.next().context(i18n::ui().ai_snapshot_changed)?;
        // Do not substitute either side of an unresolved path into the test tree.
        if fields.next() != Some("0") {
            continue;
        }
        if !matches!(mode, Some("100644" | "100755"))
            || !lookup::allowed(path)
            || ignored.contains(path)
        {
            continue;
        }
        files.push((oid, path));
    }
    ensure!(
        files.len() <= super::limits::VALIDATION_FILES,
        i18n::ui().too_many_files_for_validation
    );
    let mut add = |path: &str, data: &[u8]| -> Result<()> {
        size += data.len();
        ensure!(
            size <= super::limits::VALIDATION_BYTES,
            i18n::ui().validation_copy_too_large
        );
        let dest = safe_path(dir, path)?;
        fs::create_dir_all(dest.parent().context(i18n::ui().ai_snapshot_changed)?)?;
        fs::File::create_new(dest)?.write_all(data)?;
        Ok(())
    };
    for group in files.chunks(64) {
        let ids = group.iter().map(|v| v.0).collect::<Vec<_>>();
        for ((_, path), data) in group.iter().zip(repo.git.snapshot_blobs(&ids, c)?) {
            // A project checker may need a tracked binary source (textures,
            // templates, workbooks). Never replace a missing LFS object
            // with its pointer or feed it a worktree version.
            if !data.starts_with(b"version https://git-lfs.")
                && std::str::from_utf8(&data).map_or(isolated, |s| !ai::sensitive(s))
            {
                add(path, &data)?;
            }
        }
    }
    for w in writes {
        if w.edit != EditKind::Delete {
            add(&w.name, &w.new)?;
        }
    }
    Ok(())
}
impl Verification {
    pub(super) fn asset(
        &self,
        repo: &Repository,
        input: &Input,
        w: &WriteFile,
        c: &Cancel,
        progress: &dyn Fn(String),
    ) -> Result<bool> {
        let name = w.name.to_ascii_lowercase();
        let unity = if name.ends_with(".meta") {
            input
                .objects
                .iter()
                .any(|v| v.starts_with(b"fileFormatVersion:") || v.starts_with(b"guid:"))
        } else {
            (name.ends_with(".unity") || name.ends_with(".prefab"))
                && input
                    .objects
                    .iter()
                    .any(|v| v.windows(4).any(|b| b == b"!u!1") || v.starts_with(b"%YAML"))
        };
        if unity {
            progress(i18n::fmt!(checking_asset_references, w.name));
            unity::check(repo, input, w, self.unity.as_deref(), self.isolated, c)?;
        }
        Ok(unity)
    }

    pub(super) fn run(
        &self,
        repo: &Repository,
        writes: &[WriteFile],
        verify: bool,
        unity_checked: bool,
        c: &Cancel,
        progress: &dyn Fn(String),
    ) -> Result<String> {
        let scope = if unity_checked {
            i18n::ui().content_and_asset_references_checked
        } else {
            i18n::ui().content_and_scope_checked
        };
        let artifact = writes.iter().any(|w| w.preview.is_some());
        if !verify && !unity_checked && !artifact {
            return Ok(i18n::fmt!(simple_merge_project_tests_skipped, scope));
        }
        let Some(exe) = self.checker.as_deref() else {
            return Ok(i18n::fmt!(project_tests_unauthorized, scope));
        };
        progress(i18n::ui().running_validation_on_a_temporary_copy.into());
        let copy = tempfile::tempdir()?;
        export(repo, writes, copy.path(), self.isolated, c)?;
        run_tool(repo, exe, copy.path(), &[], self.isolated, c)?;
        // A successful generator that truncated or replaced a candidate
        // checked different bytes from those offered for application.
        // Text-only project checks are allowed to modify their scratch
        // files. Re-read just the proposed artifacts produced by exporters.
        for w in writes.iter().filter(|w| w.preview.is_some()) {
            let path = safe_path(copy.path(), &w.name)?;
            let meta = path
                .symlink_metadata()
                .context(i18n::ui().validation_failed)?;
            ensure!(
                meta.is_file() && meta.len() == w.new.len() as u64 && fs::read(path)? == w.new,
                i18n::ui().validation_failed
            );
        }
        Ok(i18n::fmt!(project_validation_passed, scope))
    }
}

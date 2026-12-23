//! Prepare all output first. Stage the exact eligible paths with one Git index update.
use super::*;
use git_model::{Change, Side};
use ring::digest::{SHA256, digest};
use std::path::Path;

fn prepared(path: &Path, data: &[u8], create: bool) -> Result<tempfile::NamedTempFile> {
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().context(i18n::ui().ai_snapshot_changed)?)?;
    if !create {
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file() && !meta.permissions().readonly(),
            i18n::ui().ai_snapshot_changed
        );
        tmp.as_file().set_permissions(meta.permissions())?;
    }
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}
fn matches(repo: &Repository, w: &WriteFile, before: bool) -> Result<bool> {
    let path = safe_path(repo.path(), &w.name)?;
    if (before && w.edit == EditKind::Create) || (!before && w.edit == EditKind::Delete) {
        return Ok(!path.try_exists()?);
    }
    Ok(path.symlink_metadata()?.is_file()
        && &fs::read(path)? == if before { &w.old } else { &w.new })
}
fn replace(path: &Path, tmp: Option<tempfile::NamedTempFile>, create: bool) -> Result<()> {
    match tmp {
        Some(t) if create => {
            t.persist_noclobber(path)?;
        }
        Some(t) => {
            t.persist(path)?;
        }
        None => fs::remove_file(path)?,
    }
    Ok(())
}
fn restore(repo: &Repository, done: &[WriteFile]) -> Result<()> {
    for w in done.iter().rev() {
        let path = safe_path(repo.path(), &w.name)?;
        let tmp = if w.edit == EditKind::Create {
            None
        } else {
            Some(prepared(&path, &w.old, w.edit == EditKind::Delete)?)
        };
        ensure!(
            matches(repo, w, false)?,
            i18n::ui().another_program_changed_the_file
        );
        replace(&path, tmp, w.edit == EditKind::Delete)?;
    }
    Ok(())
}
fn snapshot(
    repo: &Repository,
    writes: &[WriteFile],
    state: Option<&Pull>,
) -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix("gitflux-ai-backup-")
        .tempdir_in(repo.git.git_dir())?;
    let mut manifest = vec![];
    for (i, w) in writes.iter().enumerate() {
        let mut file = fs::File::create_new(dir.path().join(i.to_string()))?;
        file.write_all(&w.old)?;
        file.sync_all()?;
        manifest.push(serde_json::json!({"path":w.name,"original":i,"created":w.edit==EditKind::Create,"deleted":w.edit==EditKind::Delete,"sha256_after":format!("{:?}",digest(&SHA256,&w.new))}));
    }
    let mut file = fs::File::create_new(dir.path().join("files.json"))?;
    file.write_all(&serde_json::to_vec(
        &serde_json::json!({"pull":state.map(|s| &s.id),"files":manifest}),
    )?)?;
    file.sync_all()?;
    Ok(dir)
}

pub(super) fn apply(
    repo: &Repository,
    round: &Round,
    writes: &[WriteFile],
    library: &lookup::Library<'_>,
    c: &Cancel,
) -> Result<Status> {
    ensure!(!writes.is_empty(), i18n::ui().no_safe_result_to_write);
    let staging = writes
        .iter()
        .filter(|w| {
            w.conflict || (!w.worktree_only && !round.pull.as_ref().is_some_and(Pull::restoring))
        })
        .map(|w| Change::from_path(w.name.clone(), 'M', Side::Worktree))
        .collect::<Vec<_>>();
    ensure!(!staging.is_empty(), i18n::ui().related_conflict_unresolved);
    let names = staging
        .iter()
        .map(|f| f.path.as_str())
        .collect::<BTreeSet<_>>();
    let all = writes
        .iter()
        .map(|w| w.name.clone())
        .collect::<BTreeSet<_>>();
    ensure!(all.len() == writes.len(), i18n::ui().duplicate_edit_target);
    let other_staged = |s: &Status| {
        s.staged
            .iter()
            .zip(&s.index_entries)
            .filter(|(f, _)| !names.contains(f.path.as_str()))
            .map(|(f, id)| (f.clone(), id.clone()))
            .collect::<Vec<_>>()
    };
    let mut pending = vec![];
    for w in writes {
        ensure!(
            !c.cancelled() && matches(repo, w, true)?,
            i18n::ui().ai_snapshot_changed
        );
        let path = safe_path(repo.path(), &w.name)?;
        if w.edit == EditKind::Create {
            fs::create_dir_all(path.parent().context(i18n::ui().invalid_destination)?)?;
        }
        pending.push(if w.edit == EditKind::Delete {
            None
        } else {
            Some(prepared(&path, &w.new, w.edit == EditKind::Create)?)
        });
    }
    let backup = snapshot(repo, writes, round.pull.as_ref())?;
    let mut count = 0;
    let mut staged = false;
    let run = (|| -> Result<Status> {
        round.check_operation(repo)?;
        ensure!(
            repo.tracked()? == round.status,
            i18n::ui().ai_snapshot_changed
        );
        library.check(&BTreeSet::new())?;
        for (w, tmp) in writes.iter().zip(pending) {
            ensure!(
                !c.cancelled(),
                i18n::ui().stopped_restoring_files_for_this_round
            );
            let path = safe_path(repo.path(), &w.name)?;
            ensure!(matches(repo, w, true)?, i18n::ui().ai_snapshot_changed);
            replace(&path, tmp, w.edit == EditKind::Create)?;
            count += 1;
        }
        let now = repo.tracked()?;
        ensure!(
            now.branch == round.status.branch
                && now.head == round.status.head
                && now.operation == round.status.operation
                && now.unmerged == round.status.unmerged
                && Repository::staged_keys(&now) == Repository::staged_keys(&round.status),
            i18n::ui().ai_snapshot_changed
        );
        round.check_operation(repo)?;
        library.check(&all)?;
        for w in writes {
            ensure!(matches(repo, w, false)?, i18n::ui().ai_snapshot_changed)
        }
        ensure!(
            !c.cancelled(),
            i18n::ui().stopped_restoring_files_for_this_round
        );
        repo.git.apply(&Action::Stage(staging.clone()))?;
        staged = true;
        let after = repo.tracked()?;
        let remaining = round
            .status
            .unmerged
            .iter()
            .filter(|f| !names.contains(f.path.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        ensure!(
            after.unmerged == remaining
                && after.operation == now.operation
                && after.head == now.head
                && after.branch == now.branch
                && other_staged(&after) == other_staged(&round.status)
                && !after
                    .unstaged
                    .iter()
                    .any(|f| names.contains(f.path.as_str())),
            i18n::ui().ai_snapshot_changed
        );
        for w in writes {
            ensure!(matches(repo, w, false)?, i18n::ui().ai_snapshot_changed)
        }
        library.check(&all)?;
        round.check_operation(repo)?;
        if let Some(mut saved) = round.pull.clone() {
            saved.staged = Repository::staged_keys(&after);
            repo.log_pull(&saved, false)?;
        }
        Ok(after)
    })();
    repo.clear_previews();
    if run.is_err() && count > 0 && (staged || restore(repo, &writes[..count]).is_err()) {
        let path = backup.keep();
        return run.with_context(|| i18n::fmt!(conflict_write_interrupted, path.display()));
    }
    run
}

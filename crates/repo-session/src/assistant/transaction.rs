//! Prepare all output first. Stage the exact eligible paths with one Git index update.
use super::*;
use git_model::{Change, Side};
use ring::digest::{SHA256, digest};
use std::path::Path;

fn prepared(path: &Path, data: &str) -> Result<tempfile::NamedTempFile> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context(CHANGED)?)?;
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && !meta.permissions().readonly(),
        "{CHANGED}"
    );
    tmp.as_file().set_permissions(meta.permissions())?;
    tmp.write_all(data.as_bytes())?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}
fn matches(repo: &Repository, w: &WriteFile, text: &str) -> Result<bool> {
    Ok(fs::read(safe_path(repo.path(), &w.name)?)? == text.as_bytes())
}
fn restore(repo: &Repository, done: &[WriteFile]) -> Result<()> {
    for w in done.iter().rev() {
        let path = safe_path(repo.path(), &w.name)?;
        let tmp = prepared(&path, &w.old)?;
        ensure!(matches(repo, w, &w.new)?, "文件已被其他程序改动");
        tmp.persist(path)?;
    }
    Ok(())
}
fn snapshot(repo: &Repository, writes: &[WriteFile], state: &Pull) -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix("gitflux-ai-backup-")
        .tempdir_in(repo.git.git_dir())?;
    let mut manifest = vec![];
    for (i, w) in writes.iter().enumerate() {
        let mut file = fs::File::create_new(dir.path().join(i.to_string()))?;
        file.write_all(w.old.as_bytes())?;
        file.sync_all()?;
        manifest.push(serde_json::json!({"path":w.name,"original":i,"sha256_after":format!("{:?}",digest(&SHA256,w.new.as_bytes()))}));
    }
    let mut file = fs::File::create_new(dir.path().join("files.json"))?;
    file.write_all(&serde_json::to_vec(
        &serde_json::json!({"pull":state.id,"files":manifest}),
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
    ensure!(!writes.is_empty(), "没有可安全写入的结果");
    let staging = writes
        .iter()
        .filter(|w| w.conflict || !round.state.restoring())
        .map(|w| Change::from_path(w.name.clone(), 'M', Side::Worktree))
        .collect::<Vec<_>>();
    ensure!(!staging.is_empty(), "未解决关联冲突");
    let names = staging
        .iter()
        .map(|f| f.path.as_str())
        .collect::<BTreeSet<_>>();
    let all = writes
        .iter()
        .map(|w| w.name.clone())
        .collect::<BTreeSet<_>>();
    ensure!(all.len() == writes.len(), "重复的修改目标");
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
        ensure!(!c.cancelled() && matches(repo, w, &w.old)?, "{CHANGED}");
        let path = safe_path(repo.path(), &w.name)?;
        pending.push(prepared(&path, &w.new)?);
    }
    let backup = snapshot(repo, writes, &round.state)?;
    let mut count = 0;
    let mut staged = false;
    let run = (|| -> Result<Status> {
        ensure!(
            repo.tracked()? == round.status && repo.pull_state()? == round.state,
            "{CHANGED}"
        );
        library.check(&BTreeSet::new())?;
        for (w, tmp) in writes.iter().zip(pending) {
            ensure!(!c.cancelled(), "已停止，正在恢复本轮文件");
            let path = safe_path(repo.path(), &w.name)?;
            ensure!(matches(repo, w, &w.old)?, "{CHANGED}");
            tmp.persist(path)?;
            count += 1;
        }
        let now = repo.tracked()?;
        ensure!(
            now.branch == round.status.branch
                && now.head == round.status.head
                && now.operation == round.status.operation
                && now.unmerged == round.status.unmerged
                && Repository::staged_keys(&now) == round.state.staged
                && repo.pull_state()? == round.state,
            "{CHANGED}"
        );
        library.check(&all)?;
        for w in writes {
            ensure!(matches(repo, w, &w.new)?, "{CHANGED}")
        }
        ensure!(!c.cancelled(), "已停止，正在恢复本轮文件");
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
            "{CHANGED}"
        );
        for w in writes {
            ensure!(matches(repo, w, &w.new)?, "{CHANGED}")
        }
        library.check(&all)?;
        ensure!(repo.pull_state()? == round.state, "{CHANGED}");
        let mut saved = round.state.clone();
        saved.staged = Repository::staged_keys(&after);
        repo.log_pull(&saved, false)?;
        Ok(after)
    })();
    repo.clear_previews();
    if run.is_err() && count > 0 && (staged || restore(repo, &writes[..count]).is_err()) {
        let path = backup.keep();
        return run.with_context(|| {
            format!(
                "写入期间仓库发生变化，请核对暂存区和备份 {}",
                path.display()
            )
        });
    }
    run
}

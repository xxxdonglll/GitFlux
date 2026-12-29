//! Capture proposals only after the local agent releases its workspace.
//! Recreate intervening Git operations on a second copy, never by moving
//! refs or copying an agent-owned index back into the user's repository.
use super::*;
mod report;
use std::collections::BTreeMap;

pub struct NativePreviewOptions<'a> {
    pub workspace: &'a Path,
    pub access: RepoAccess,
    pub cancel: &'a Cancel,
    pub observer: &'a dyn Fn(ConflictActivity),
    pub checks: &'a Verification,
    pub resume: bool,
}
const LIST: usize = 128 * 1024 * 1024;
type Index = BTreeMap<String, String>;
fn index(repo: &Repository, c: &Cancel) -> Result<Index> {
    let mut out = Index::new();
    let data = repo.git.query(&["ls-files", "--stage", "-z"], c, LIST)?;
    for line in std::str::from_utf8(&data)?.split_terminator('\0') {
        let (info, path) = line.split_once('\t').context(i18n::ui().unsupported_path)?;
        let stages = out.entry(path.to_owned()).or_default();
        stages.push_str(info);
        stages.push('\0');
    }
    Ok(out)
}
fn bytes(root: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    let path = safe_path(root, name)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(
        path.symlink_metadata()?.is_file(),
        i18n::ui().unsupported_path
    );
    Ok(Some(fs::read(path)?))
}
fn extra(repo: &Repository, access: RepoAccess, c: &Cancel) -> Result<Vec<String>> {
    if access == RepoAccess::Git {
        return Ok(vec![]);
    }
    let mut args = vec!["ls-files", "--others", "-z"];
    if access == RepoAccess::Workspace {
        args.push("--exclude-standard");
    }
    let data = repo.git.query(&args, c, LIST)?;
    Ok(std::str::from_utf8(&data)?
        .split_terminator('\0')
        .map(str::to_owned)
        .collect())
}
fn context_files(
    from: &Repository,
    to: &Repository,
    access: RepoAccess,
    c: &Cancel,
    protected: &protected::Paths,
) -> Result<()> {
    if access == RepoAccess::Git {
        let dirty = from.git.query(
            &["diff-files", "--diff-filter=MDT", "--name-only", "-z"],
            c,
            LIST,
        )?;
        let names = std::str::from_utf8(&dirty)?
            .split_terminator('\0')
            .collect::<Vec<_>>();
        let conflicts = from.tracked()?.unmerged;
        for group in names.chunks(16) {
            let mut args = vec!["--literal-pathspecs", "checkout-index", "-f", "--"];
            for &name in group {
                if !protected.contains(name) && !conflicts.iter().any(|u| u.path == name) {
                    safe_path(to.path(), name)?;
                    args.push(name);
                }
            }
            if args.len() > 4 {
                to.git.query(&args, c, LIST)?;
            }
        }
    }
    for path in extra(from, access, c)? {
        ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
        if protected.overlaps(&path)
            || crate::links::leaf(from.path(), &path)?
                .symlink_metadata()?
                .is_symlink()
        {
            continue;
        }
        let src = safe_path(from.path(), &path)?;
        let dest = safe_path(to.path(), &path)?;
        ensure!(
            src.symlink_metadata()?.is_file(),
            i18n::ui().unsupported_path
        );
        fs::create_dir_all(dest.parent().context(i18n::ui().unsupported_path)?)?;
        fs::copy(src, dest)?;
    }
    Ok(())
}
fn rev(repo: &Repository, expr: &str) -> Result<String> {
    let s = repo.git.text(&["rev-parse", "--verify", expr])?;
    let oid = s.trim();
    ensure!(
        matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()),
        i18n::ui().agent_stale
    );
    Ok(oid.to_owned())
}
fn commits(repo: &Repository, from: &str, to: &str) -> Result<Vec<String>> {
    if from == to {
        return Ok(vec![]);
    }
    repo.git.text(&["merge-base", "--is-ancestor", from, to])?;
    let list = repo.git.text(&[
        "rev-list",
        "--reverse",
        "--first-parent",
        &format!("{from}..{to}"),
    ])?;
    Ok(list.lines().map(str::to_owned).collect())
}
fn changed_paths(
    verify: &Repository,
    work: &Repository,
    commit: Option<&str>,
    c: &Cancel,
) -> Result<BTreeSet<String>> {
    if let Some(oid) = commit {
        let list = verify.git.query(
            &[
                "diff",
                "--cached",
                "--no-ext-diff",
                "--no-renames",
                "--name-only",
                "-z",
                oid,
                "--",
            ],
            c,
            LIST,
        )?;
        return Ok(std::str::from_utf8(&list)?
            .split_terminator('\0')
            .map(str::to_owned)
            .collect());
    }
    let a = index(verify, c)?;
    let b = index(work, c)?;
    Ok(a.keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect())
}
fn edit(
    verify: &Repository,
    work: &Repository,
    commit: Option<&str>,
    name: &str,
    conflict: bool,
    record: Option<&report::File>,
    c: &Cancel,
) -> Result<Option<WriteFile>> {
    let old = bytes(verify.path(), name)?;
    let new = if let Some(hash) = commit {
        let info = verify.git.query(
            &["--literal-pathspecs", "ls-tree", "-z", hash, "--", name],
            c,
            LIST,
        )?;
        if info.is_empty() {
            None
        } else {
            ensure!(
                info.starts_with(b"100644 ") || info.starts_with(b"100755 "),
                i18n::ui().manual_type_conflict
            );
            Some(verify.git.query(
                &[
                    "cat-file",
                    "--filters",
                    &format!("--path={name}"),
                    &format!("{hash}:{name}"),
                ],
                c,
                isize::MAX as usize,
            )?)
        }
    } else {
        let item = work.git.query(
            &["--literal-pathspecs", "ls-files", "-s", "-z", "--", name],
            c,
            LIST,
        )?;
        if item.is_empty() {
            ensure!(bytes(work.path(), name)?.is_none(), i18n::ui().agent_stale);
            None
        } else {
            ensure!(
                item.starts_with(b"100644 ") || item.starts_with(b"100755 "),
                i18n::ui().manual_type_conflict
            );
            work.git.query(
                &["--literal-pathspecs", "diff-files", "--quiet", "--", name],
                c,
                LIST,
            )?;
            Some(bytes(work.path(), name)?.context(i18n::ui().agent_stale)?)
        }
    };
    let edit = match (&old, &new) {
        (None, Some(_)) => EditKind::Create,
        (Some(_), None) => EditKind::Delete,
        (Some(_), Some(_)) => EditKind::Modify,
        _ => bail!(i18n::ui().unsupported_path),
    };
    let old = old.unwrap_or_default();
    let new = new.unwrap_or_default();
    let mut preview = None;
    let (note, outcomes) = if conflict {
        let Some(decisions) = record.and_then(|f| f.decisions(&old)) else {
            return Ok(None);
        };
        decisions
    } else {
        let note = record
            .and_then(report::File::note)
            .unwrap_or_else(|| i18n::ui().agent_no_note.into());
        (note, vec![])
    };
    let reason = match edit {
        EditKind::Create => format!("{} · {note}", i18n::ui().agent_added),
        EditKind::Delete => format!("{} · {note}", i18n::ui().agent_deleted),
        EditKind::Modify => note,
    };
    if [&old, &new]
        .iter()
        .any(|b| b.contains(&0) || std::str::from_utf8(b).is_err())
    {
        preview = Some(format!(
            "{} · {} → {} bytes\n{}\n{:?}",
            name,
            old.len(),
            new.len(),
            reason,
            ring::digest::digest(&SHA256, &new)
        ));
    }
    Ok(Some(WriteFile {
        edit,
        name: name.to_owned(),
        conflict,
        old,
        new,
        preview,
        worktree_only: false,
        explanation: reason,
        outcomes,
    }))
}
impl Repository {
    /// A local Agent can read every file in its rehearsal. Bind visible
    /// working changes as well as the staged Git objects to the task.
    pub fn native_stamp(&self, access: RepoAccess, c: &Cancel) -> Result<ai_core::ConflictStamp> {
        let (mut stamp, protected) = self.stamp_and_paths(c)?;
        if access != RepoAccess::Git {
            let mut names = extra(self, access, c)?;
            let changes = self
                .git
                .query(&["diff-files", "--name-only", "-z"], c, LIST)?;
            names.extend(
                std::str::from_utf8(&changes)?
                    .split_terminator('\0')
                    .map(str::to_owned),
            );
            names.sort();
            names.dedup();
            let mut hash = Hash::new(&SHA256);
            hash.update(&stamp.files);
            for name in names {
                ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
                hash.update(name.as_bytes());
                hash.update(&[0]);
                if protected.overlaps(&name) {
                    continue;
                }
                let leaf = crate::links::leaf(self.path(), &name)?;
                if let Some(meta) = crate::links::metadata(&leaf)?
                    && meta.is_symlink()
                {
                    hash.update(&serde_json::to_vec(&crate::links::Link::read(
                        &leaf, &meta,
                    )?)?);
                    continue;
                }
                let file = safe_path(self.path(), &name)?;
                if !file.try_exists()? {
                    hash.update(&u64::MAX.to_be_bytes());
                    continue;
                }
                let meta = file.symlink_metadata()?;
                ensure!(meta.is_file(), i18n::ui().unsupported_path);
                protected::hash_file(&file, &mut hash, c)?;
            }
            stamp.files = hash.finish().as_ref().to_vec();
        }
        Ok(stamp)
    }
    pub fn preview_native(
        &self,
        expected: &Status,
        pull: Option<&str>,
        opts: NativePreviewOptions<'_>,
        run: impl FnOnce(&Path) -> Result<String>,
    ) -> Result<ConflictPreview> {
        self.preview_native_with_policy(expected, pull, opts, CommitPolicy::ContinuePull, run)
    }
    pub fn preview_native_with_policy(
        &self,
        expected: &Status,
        pull: Option<&str>,
        opts: NativePreviewOptions<'_>,
        policy: CommitPolicy,
        run: impl FnOnce(&Path) -> Result<String>,
    ) -> Result<ConflictPreview> {
        let NativePreviewOptions {
            workspace,
            access,
            cancel: c,
            observer,
            checks,
            resume,
        } = opts;
        let stale = i18n::ui().ai_stale_preview;
        observer(ConflictActivity::Status(i18n::ui().agent_preparing.into()));
        let mut session = SolveSession {
            expected: Some(expected),
            pull,
            draft: vec![],
            trial: None,
        };
        let baseline = self.native_stamp(access, c)?;
        let initial = self.capture_round(&session, c, Some(access), true)?;
        session.expected = None;
        let temp = tempfile::Builder::new()
            .prefix("gitflux-verify-")
            .tempdir()?;
        ensure!(
            workspace.is_absolute()
                && !workspace.starts_with(self.path())
                && !temp.path().starts_with(self.path()),
            stale
        );
        let verify = Self::wrap(self.git.rehearsal(temp.path())?)?;
        let (stamp, mut protected) = inspect(self, Some(verify.git.git_dir()), c)?;
        context_files(self, &verify, access, c, &protected)?;
        let work = if resume {
            ensure!(workspace.join(".git").symlink_metadata()?.is_dir(), stale);
            Self::wrap(git_cli::Git::new(workspace, self.git.executable()))?
        } else {
            fs::create_dir(workspace)?;
            let work = Self::wrap(self.git.rehearsal(workspace)?)?;
            ensure!(
                operation(self, Some(work.git.git_dir()), c)? == stamp,
                stale
            );
            context_files(self, &work, access, c, &protected)?;
            work
        };
        let start = rev(&verify, "HEAD")?;
        let config = fs::read(verify.git.git_dir().join("config"))?;
        let original = fs::read(work.git.git_dir().join("config"))?;
        ensure!(operation(self, None, c)? == stamp, stale);
        observer(ConflictActivity::Round(
            1,
            initial.status.conflicts,
            initial.phase().0,
        ));
        baseline.verify(&self.native_stamp(access, c)?)?;
        let report = if initial
            .status
            .unmerged
            .iter()
            .all(|u| protected::reason(u).is_some())
        {
            report::Notes::default()
        } else {
            report::Notes::parse(&run(workspace)?)
        };
        ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
        observer(ConflictActivity::Status(i18n::ui().agent_review.into()));
        ensure!(
            original == fs::read(safe_path(work.git.git_dir(), "config")?)?
                && config == fs::read(verify.git.git_dir().join("config"))?,
            stale
        );
        let objects = safe_path(work.git.git_dir(), "objects")?;
        let alt = verify.git.git_dir().join("objects/info/alternates");
        writeln!(
            fs::OpenOptions::new().append(true).open(alt)?,
            "{}",
            objects.to_str().context(stale)?
        )?;
        let tip = rev(&work, "HEAD")?;
        let lineage = commits(&verify, &start, &tip);
        let chain = lineage.as_ref().map(Vec::as_slice).unwrap_or_default();
        let pending = work.tracked()?.unmerged;
        let mut rounds = vec![];
        let mut pos = 0;
        let mut history = vec![];
        loop {
            ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
            let round = verify.capture_round(&session, c, Some(access), true)?;
            let conflict_paths = round
                .status
                .unmerged
                .iter()
                .map(|f| f.path.clone())
                .collect::<BTreeSet<_>>();
            let commit = chain.get(pos).map(String::as_str);
            let mut skipped = vec![];
            let mut writes = vec![];
            let mut notes = vec![];
            let mut more = false;
            let attempt = (|| -> Result<()> {
                ensure!(lineage.is_ok(), stale);
                if let Some(commit) = commit {
                    ensure!(
                        rev(&verify, &format!("{commit}^1"))?
                            == if pos == 0 {
                                start.clone()
                            } else {
                                chain[pos - 1].clone()
                            },
                        stale
                    );
                    if round.status.operation.as_deref() == Some("rebase") {
                        let identity = |reference: &str| {
                            verify.git.text(&[
                                "show",
                                "-s",
                                "--format=%an%x00%ae%x00%at%x00%s",
                                reference,
                            ])
                        };
                        ensure!(identity("REBASE_HEAD")? == identity(commit)?, stale);
                    } else {
                        ensure!(pos + 1 == chain.len(), stale);
                    }
                }
                let mut paths = changed_paths(&verify, &work, commit, c)?;
                for name in &paths {
                    protected.allow(name)?;
                }
                if commit.is_none() {
                    protected.verify_copy(&verify, &work, c)?;
                }
                paths.extend(conflict_paths.iter().cloned());
                for name in paths {
                    let conflict = conflict_paths.contains(&name);
                    if let Some(reason) = round
                        .status
                        .unmerged
                        .iter()
                        .find(|u| u.path == name)
                        .and_then(protected::reason)
                    {
                        skipped.push((name, reason.into()));
                        continue;
                    }
                    let record = report.get(rounds.len() + 1, &name);
                    if commit.is_none() && pending.iter().any(|u| u.path == name) {
                        if conflict {
                            let note = record
                                .and_then(report::File::note)
                                .unwrap_or_else(|| i18n::ui().agent_handover.into());
                            skipped.push((name, note));
                        }
                        continue;
                    }
                    let Some(mut item) = edit(&verify, &work, commit, &name, conflict, record, c)?
                    else {
                        skipped.push((name, i18n::ui().agent_missing_decisions.into()));
                        continue;
                    };
                    if !conflict && item.old == item.new && item.edit == EditKind::Modify {
                        continue;
                    }
                    if !conflict && access == RepoAccess::Git && rounds.is_empty() {
                        ensure!(
                            bytes(self.path(), &name)? == bytes(verify.path(), &name)?,
                            stale
                        );
                    }
                    if !conflict && item.edit != EditKind::Create {
                        let tracked = verify.git.query(
                            &[
                                "--literal-pathspecs",
                                "ls-files",
                                "--stage",
                                "-z",
                                "--",
                                &name,
                            ],
                            c,
                            LIST,
                        )?;
                        let local = tracked.is_empty()
                            || round.status.unstaged.iter().any(|f| f.path == name);
                        if local {
                            ensure!(round.pull.is_none() && !manual_rebase(&round), stale);
                            item.worktree_only = true;
                        }
                    }
                    if conflict
                        && let Ok(text) = std::str::from_utf8(&item.new)
                        && text.lines().any(|line| line.starts_with("<<<<<<< "))
                        && text.lines().any(|line| line.starts_with(">>>>>>> "))
                    {
                        ensure!(commit.is_none(), stale);
                        skipped.push((name, i18n::ui().agent_markers.to_owned()));
                        continue;
                    }
                    writes.push(item);
                }
                if !writes.iter().any(|w| w.conflict) {
                    writes.clear();
                }
                if checks.checker.is_some() && !writes.is_empty() {
                    notes.push(checks.run(&verify, &writes, true, false, c, &|msg| {
                        observer(ConflictActivity::Status(msg))
                    })?);
                }

                if skipped.is_empty() && !writes.is_empty() {
                    let library = lookup::Library::new(&verify, &round, c);
                    let from = rev(&verify, "HEAD")?;
                    more = verify
                        .apply_round(
                            &round,
                            policy,
                            &writes,
                            &library,
                            &notes,
                            &mut session.draft,
                            c,
                            || Ok(()),
                        )?
                        .0;
                    if manual_rebase(&round) {
                        more = verify.advance_preview_rebase()?;
                    }
                    if commit.is_some() && round.status.operation.as_deref() == Some("rebase") {
                        let advanced = commits(&verify, &from, &rev(&verify, "HEAD")?)?;
                        ensure!(!advanced.is_empty(), stale);
                        for id in advanced {
                            let expected = chain.get(pos).context(stale)?;
                            ensure!(
                                rev(&verify, &format!("{id}^{{tree}}"))?
                                    == rev(&verify, &format!("{expected}^{{tree}}"))?,
                                stale
                            );
                            pos += 1;
                        }
                    } else if commit.is_some() {
                        pos += 1;
                    }
                }
                if !more && commit.is_some() && skipped.is_empty() {
                    ensure!(pos == chain.len(), stale);
                }
                Ok(())
            })();
            if let Err(e) = attempt {
                if c.cancelled() {
                    return Err(e);
                }
                more = false;
                skipped = conflict_paths
                    .iter()
                    .map(|n| (n.clone(), e.to_string()))
                    .collect();
                writes.clear();
                notes.clear();
            }
            for w in &writes {
                observer(if w.conflict {
                    ConflictActivity::File(ai::FileProgress::Solved(
                        w.name.clone(),
                        w.explanation.clone(),
                    ))
                } else {
                    ConflictActivity::Related(w.name.clone())
                });
            }
            for (name, why) in &skipped {
                observer(ConflictActivity::Skipped(name.clone(), why.clone()));
            }
            history.push(format!(
                "{} · {} / {}",
                round.phase().0,
                writes.iter().filter(|w| w.conflict).count(),
                conflict_paths.len()
            ));
            rounds.push(PlannedRound::new(&round, writes, notes, vec![], skipped));
            if !more {
                break;
            }
            protected = protected::Paths::read(&verify, c)?;
            observer(ConflictActivity::Round(
                rounds.len() + 1,
                verify.tracked()?.conflicts,
                round.phase().0,
            ));
            if commit.is_none() || pos == chain.len() && pending.is_empty() {
                let next = verify.capture_round(&session, c, Some(access), true)?;
                let handover = next
                    .status
                    .unmerged
                    .iter()
                    .map(|u| (u.path.clone(), i18n::ui().agent_handover.to_owned()))
                    .collect();
                rounds.push(PlannedRound::new(&next, vec![], vec![], vec![], handover));
                break;
            }
        }
        let preview = ConflictPreview {
            policy,
            root: self.path().to_owned(),
            initial,
            access,
            operation: stamp,
            native: Some(baseline),
            summary: history.join("\n"),
            rounds,
        };
        preview.validate(self, c)?;
        Ok(preview)
    }
}

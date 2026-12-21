use super::{Cancel, Change, Git, MB, Side, Status};
use anyhow::{Context, Result, ensure};

/// Porcelain v2 includes HEAD and the staged blob IDs in one read. The worktree
/// mode and unstaged edits deliberately do not participate in commit checks.
pub fn parse_status(data: &[u8]) -> Result<Status> {
    let mut records = std::str::from_utf8(data)?.split_terminator('\0');
    let mut s = Status::default();
    while let Some(line) = records.next() {
        if let Some(header) = line.strip_prefix("# ") {
            if let Some(id) = header.strip_prefix("branch.oid ") {
                if id != "(initial)" {
                    ensure!(
                        matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()),
                        i18n::ui().cannot_read_current_commit_id
                    );
                    s.head = Some(id.to_owned());
                }
            } else if let Some(name) = header.strip_prefix("branch.head ") {
                s.branch = if name == "(detached)" {
                    "HEAD (detached)"
                } else {
                    name
                }
                .into();
            } else if let Some(name) = header.strip_prefix("branch.upstream ") {
                s.upstream = name.to_owned();
            } else if let Some(ab) = header.strip_prefix("branch.ab +") {
                let (ahead, behind) = ab
                    .split_once(" -")
                    .context(i18n::ui().invalid_branch_count)?;
                s.ahead = ahead.parse()?;
                s.behind = behind.parse()?;
            }
            continue;
        }
        if line.starts_with("! ") {
            continue;
        }
        s.changed_paths += 1;
        if let Some(path) = line.strip_prefix("? ") {
            s.unstaged
                .push(Change::from_path(path.into(), '?', Side::Worktree));
            continue;
        }
        if line.starts_with("u ") {
            let fields: Vec<_> = line.splitn(11, ' ').collect();
            let path = *fields.get(10).context(i18n::ui().invalid_conflict_path)?;
            s.unmerged.push(git_model::Unmerged {
                path: path.into(),
                modes: [fields[3].into(), fields[4].into(), fields[5].into()],
                stages: [fields[7].into(), fields[8].into(), fields[9].into()],
            });
            s.conflicts += 1;
            s.unstaged
                .push(Change::from_path(path.into(), 'U', Side::Worktree));
            continue;
        }
        let renamed = line.starts_with("2 ");
        ensure!(
            renamed || line.starts_with("1 "),
            i18n::ui().unsupported_git_status_record
        );
        let mut fields = line.splitn(if renamed { 10 } else { 9 }, ' ');
        let xy = fields
            .nth(1)
            .context(i18n::ui().missing_file_status)?
            .as_bytes();
        ensure!(xy.len() == 2, i18n::ui().invalid_status_code);
        let mode = fields.nth(2).context(i18n::ui().missing_index_mode)?;
        let oid = fields.nth(2).context(i18n::ui().missing_index_object)?;
        let path = fields
            .nth(usize::from(renamed))
            .context(i18n::ui().missing_path)?;
        let mut old_path = if renamed {
            Some(
                records
                    .next()
                    .context(i18n::ui().missing_original_name)?
                    .to_owned(),
            )
        } else {
            None
        };
        if xy[0] != b'.' {
            let mut f = Change::from_path(path.into(), xy[0] as char, Side::Index);
            if matches!(xy[0], b'R' | b'C') {
                f.old_path = old_path.take();
            }
            s.staged.push(f);
            s.index_entries.push(format!("{mode} {oid}"));
        }
        if xy[1] != b'.' {
            let mut f = Change::from_path(path.into(), xy[1] as char, Side::Worktree);
            f.old_path = old_path;
            s.unstaged.push(f);
        }
    }
    ensure!(!s.branch.is_empty(), i18n::ui().cannot_read_current_branch);
    Ok(s)
}

pub fn status(g: &Git, c: &Cancel) -> Result<Status> {
    read_status(g, c, "--untracked-files=all", None)
}

pub fn verify_commit(g: &Git, expected: &Status) -> Result<()> {
    let current = read_status(g, &Cancel::default(), "--untracked-files=no", None)?;
    ensure!(
        current.operation.is_none() && expected.same_commit_target(&current),
        i18n::ui().commit_state_changed
    );
    Ok(())
}
pub fn tracked_status(g: &Git, c: &Cancel) -> Result<Status> {
    read_status(g, c, "--untracked-files=no", None)
}

/// Re-read an entire directory, including untracked files. The caller must
/// have observed only modifications below that directory since the last snapshot.
pub fn status_folder(g: &Git, c: &Cancel, old: &Status, folder: &str) -> Result<Option<Status>> {
    let simple = |s: &Status| {
        !s.branch.is_empty()
            && s.conflicts == 0
            && s.operation.is_none()
            && s.staged.is_empty()
            && s.unstaged.iter().all(|f| f.old_path.is_none())
    };
    if !simple(old)
        || folder
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.'))
    {
        return Ok(None);
    }
    let mut s = read_status(g, c, "--untracked-files=all", Some(folder))?;
    let prefix = format!("{folder}/");
    if !simple(&s)
        || s.head != old.head
        || s.branch != old.branch
        || s.upstream != old.upstream
        || (s.ahead, s.behind) != (old.ahead, old.behind)
        || s.unstaged.iter().any(|f| !f.path.starts_with(&prefix))
    {
        return Ok(None);
    }
    for f in &old.unstaged {
        if f.path.starts_with(&prefix) {
            continue;
        }
        // A parent submodule or a case mismatch makes a scoped merge ambiguous.
        if folder == f.path
            || folder
                .strip_prefix(&f.path)
                .is_some_and(|p| p.starts_with('/'))
            || f.path
                .get(..prefix.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
        {
            return Ok(None);
        }
        s.unstaged.push(f.clone());
    }
    s.unstaged
        .sort_unstable_by(|a, b| (a.code == '?', &a.path).cmp(&(b.code == '?', &b.path)));
    s.changed_paths = s.unstaged.len();
    Ok(Some(s))
}
fn read_status(g: &Git, c: &Cancel, untracked: &str, folder: Option<&str>) -> Result<Status> {
    read_paths(g, c, untracked, folder.as_slice())
}
pub(super) fn read_paths(g: &Git, c: &Cancel, untracked: &str, paths: &[&str]) -> Result<Status> {
    let mut args = vec!["status", "--porcelain=v2", "--branch", "-z", untracked];
    if !paths.is_empty() {
        args.push("--");
        args.extend_from_slice(paths);
    }
    let mut s = parse_status(&g.query(&args, c, 64 * MB)?)?;
    let root = g.git_dir();
    for (flag, operation) in [
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
    ] {
        if root.join(flag).exists()
            && !(flag == "rebase-apply" && root.join("rebase-apply/applying").exists())
        {
            s.operation = Some(operation.into());
            if operation == "rebase" {
                let number = |file: &str| {
                    std::fs::read_to_string(root.join(flag).join(file))
                        .ok()?
                        .trim()
                        .parse::<usize>()
                        .ok()
                };
                s.progress = number("msgnum")
                    .zip(number("end"))
                    .or_else(|| number("next").zip(number("last")));
            }
            break;
        }
    }
    Ok(s)
}

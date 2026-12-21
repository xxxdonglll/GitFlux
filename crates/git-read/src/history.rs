//! A single query contract for the timeline, search, and file history.
use super::{Cancel, Commit, Git, HistoryPage, MB, Query};
use anyhow::{Context, Result, ensure};
use git_cli::validate_ref;

pub fn resolve_commit(g: &Git, key: &str, c: &Cancel) -> Result<String> {
    let key = key.trim().to_ascii_lowercase();
    ensure!(
        (4..=64).contains(&key.len()) && key.bytes().all(|ch| ch.is_ascii_hexdigit()),
        i18n::ui().enter_at_least_four_sha_characters
    );
    let data = g.query(&["rev-parse", &format!("--disambiguate={key}")], c, 4 * MB)?;
    let mut ids = std::str::from_utf8(&data)?.lines();
    let id = ids.next().context(i18n::ui().git_object_not_found)?;
    ensure!(
        ids.next().is_none(),
        i18n::ui().ambiguous_sha_enter_more_characters
    );
    ensure!(
        matches!(id.len(), 40 | 64)
            && id.starts_with(&key)
            && id.bytes().all(|ch| ch.is_ascii_hexdigit()),
        i18n::ui().invalid_commit_identifier
    );
    ensure!(
        g.query(&["cat-file", "-t", id], c, 128)? == b"commit\n",
        i18n::ui().sha_does_not_identify_a_commit
    );
    Ok(id.into())
}

pub fn history(git: &Git, q: &Query, c: &Cancel) -> Result<HistoryPage> {
    let count = q.limit.clamp(1, git_model::limits::HISTORY_PAGE);
    read_log(git, q, c, count)
}

/// Refresh already loaded pages in one bounded walk instead of restarting
/// git log and walking the same prefix for each page. Keep the byte limit.
pub fn history_batch(git: &Git, q: &Query, count: usize, c: &Cancel) -> Result<HistoryPage> {
    let size = git_model::limits::HISTORY_PAGE;
    if q.follow || count <= size {
        return history(git, q, c);
    }
    let count = count.div_ceil(size).min(10) * size;
    match read_log(git, q, c, count) {
        // Long subjects may fill the output buffer before the batch ends.
        Err(e) if !c.cancelled() && e.is::<git_cli::OutputTooLarge>() => history(git, q, c),
        other => other,
    }
}

fn read_log(git: &Git, q: &Query, c: &Cancel, count: usize) -> Result<HistoryPage> {
    // With --follow Git must see renames in skipped commits as well.
    let drop = if q.follow { q.skip } else { 0 };
    let skip = format!("--skip={}", q.skip - drop);
    let limit = format!("-n{}", drop.saturating_add(count + 1));
    let prefixes = if q.literal_message { "" } else { &q.search };
    let author = prefixes.strip_prefix("author:");
    let id = prefixes
        .strip_prefix("id:")
        .map(|s| resolve_commit(git, s, c))
        .transpose()?;
    let message = format!("--grep={}", q.search);
    let by = format!("--author={}", author.unwrap_or(&q.author));
    let since = format!("--since-as-filter={} 00:00:00", q.since);
    let until = format!("--until={} 23:59:59", q.until);
    let mut args = vec![
        "log",
        "--decorate=short",
        "--date=format-local:%Y-%m-%d %H:%M",
        "--format=%x00%H%x00%P%x00%D%x00%an%x00%ae%x00%ad%x00%s",
        "-z",
        &skip,
        &limit,
    ];
    if let Some(id) = &id {
        args.extend(["--no-walk", id]);
    } else {
        if q.topological {
            args.push("--topo-order")
        }
        if q.first_parent {
            args.push("--first-parent")
        }
        if q.follow {
            ensure!(
                q.path.as_deref().is_some_and(|p| !p.is_empty()) && !q.revision.is_empty(),
                i18n::ui().follow_rename_requirements
            );
            args.extend([
                "--follow",
                "--find-renames",
                "--name-status",
                "--no-textconv",
                "--no-ext-diff",
            ]);
        }
        if !q.search.is_empty() || !q.author.is_empty() {
            args.extend(["--fixed-strings", "--regexp-ignore-case"]);
            if author.is_none() && !q.search.is_empty() {
                args.push(&message)
            }
            if author.is_some() || !q.author.is_empty() {
                args.push(&by)
            }
        }
        if !q.since.is_empty() {
            args.push(&since)
        }
        if !q.until.is_empty() {
            args.push(&until)
        }
        if q.revision.is_empty() && q.local_only {
            args.extend(["--branches", "--tags"]);
        } else if q.revision.is_empty() {
            args.extend(["--exclude=refs/gitflux/*", "--all"])
        } else {
            validate_ref(&q.revision)?;
            args.push(&q.revision)
        }
    }
    args.push("--");
    if let Some(p) = &q.path {
        args.push(p)
    }
    let data = git.query(&args, c, if q.follow { 32 * MB } else { 16 * MB })?;
    if data.is_empty() {
        return Ok(HistoryPage {
            commits: vec![],
            more: false,
        });
    }
    let mut fields = data
        .strip_suffix(&[0])
        .unwrap_or(&data)
        .split(|ch| *ch == 0)
        .peekable();
    let mut commits = Vec::with_capacity(count + 1);
    let mut n = 0usize;
    while let Some(marker) = fields.next() {
        if n.is_multiple_of(128) {
            ensure!(!c.cancelled(), i18n::ui().read_canceled);
        }
        ensure!(marker.is_empty(), i18n::ui().unknown_history_delimiter);
        let mut next = || fields.next().context(i18n::ui().incomplete_commit_record);
        let oid = std::str::from_utf8(next()?)?;
        ensure!(
            matches!(oid.len(), 40 | 64) && oid.bytes().all(|ch| ch.is_ascii_hexdigit()),
            i18n::ui().invalid_commit_hash
        );
        let mut field = || next().map(|s| String::from_utf8_lossy(s));
        let parents = field()?;
        let refs = field()?;
        let author = field()?;
        let email = field()?;
        let date = field()?;
        let subject = field()?;
        let mut path = None;
        while q.follow && fields.peek().is_some_and(|v| !v.is_empty()) {
            let code = std::str::from_utf8(fields.next().unwrap())?.trim_start();
            if code.starts_with(['R', 'C']) {
                fields
                    .next()
                    .context(i18n::ui().original_filename_missing)?;
            }
            let name = fields
                .next()
                .context(i18n::ui().historical_filename_missing)?;
            path = Some(std::str::from_utf8(name)?.to_owned());
        }
        n += 1;
        if n <= drop {
            continue;
        }
        commits.push(Commit {
            id: oid.into(),
            parents: parents
                .split_whitespace()
                .take(if q.first_parent { 1 } else { usize::MAX })
                .map(String::from)
                .collect(),
            refs: refs.into_owned(),
            author: author.into_owned(),
            email: email.into_owned(),
            date: date.into_owned(),
            subject: subject.into_owned(),
            matched_path: path,
        });
    }
    let more = commits.len() > count;
    commits.truncate(count);
    Ok(HistoryPage { commits, more })
}

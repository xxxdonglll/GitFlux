//! A single query contract for the timeline, search, and file history.
use super::{Cancel, Commit, Git, HistoryPage, MB, Query};
use anyhow::{Context, Result, ensure};
use git_cli::validate_ref;

pub fn resolve_commit(g: &Git, key: &str, c: &Cancel) -> Result<String> {
    let key = key.trim().to_ascii_lowercase();
    ensure!(
        (4..=64).contains(&key.len()) && key.bytes().all(|ch| ch.is_ascii_hexdigit()),
        "请输入至少 4 位的提交 SHA"
    );
    let data = g.query(&["rev-parse", &format!("--disambiguate={key}")], c, 4 * MB)?;
    let mut ids = std::str::from_utf8(&data)?.lines();
    let id = ids.next().context("未找到对应的 Git 对象")?;
    ensure!(ids.next().is_none(), "短 SHA 对应多个对象，请输入更多位");
    ensure!(
        matches!(id.len(), 40 | 64)
            && id.starts_with(&key)
            && id.bytes().all(|ch| ch.is_ascii_hexdigit()),
        "提交编号无效"
    );
    ensure!(
        g.query(&["cat-file", "-t", id], c, 128)? == b"commit\n",
        "该 SHA 不属于提交"
    );
    Ok(id.into())
}

pub fn history(git: &Git, q: &Query, c: &Cancel) -> Result<HistoryPage> {
    let count = q.limit.clamp(1, 2000);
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
                "跟随重命名需要指定一个起点和文件"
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
    let mut n = 0;
    while let Some(marker) = fields.next() {
        ensure!(marker.is_empty(), "无法识别历史记录分隔符");
        let mut next = || fields.next().context("提交记录不完整");
        let oid = std::str::from_utf8(next()?)?;
        ensure!(
            matches!(oid.len(), 40 | 64) && oid.bytes().all(|ch| ch.is_ascii_hexdigit()),
            "无效提交编号"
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
                fields.next().context("缺少原始文件名")?;
            }
            let name = fields.next().context("缺少历史文件名")?;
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

//! Machine-readable, NUL-separated Git output. Paths never pass through shell quoting.
use anyhow::{Context, Result, ensure};
use git_cli::{Cancel, Git};
use git_model::{Change, Commit, Details, HistoryPage, Query, Refs, Side, Status};
const MB: usize = 1024 * 1024;
mod blame;
pub use blame::blame;

mod history;
mod packed_page;
pub use history::{history, resolve_commit};
pub use packed_page::packed_first_page;
pub fn details(g: &Git, id: &str, c: &Cancel) -> Result<Details> {
    ensure!(
        id.len() >= 7 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "无效提交"
    );
    let data = g.query(
        &[
            "show",
            "--diff-merges=first-parent",
            "--root",
            "--find-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--no-show-signature",
            "--no-notes",
            "--format=%cn%x00%B%x00",
            "--name-status",
            "-z",
            id,
            "--",
        ],
        c,
        32 * MB,
    )?;
    let mut chunks = data.split(|b| *b == 0);
    let committer =
        String::from_utf8_lossy(chunks.next().context("提交中缺少提交者")?).into_owned();
    let message = String::from_utf8_lossy(chunks.next().context("提交中缺少说明")?)
        .trim_end()
        .to_string();
    changes(message, committer, chunks)
}

pub fn compare(g: &Git, base: &str, head: &str, c: &Cancel) -> Result<Details> {
    ensure!(
        [base, head]
            .into_iter()
            .all(|id| matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())),
        "无效的提交编号"
    );
    let data = g.query(
        &[
            "diff",
            "--find-renames",
            "--no-relative",
            "--no-ext-diff",
            "--no-textconv",
            "--name-status",
            "-z",
            base,
            head,
            "--",
        ],
        c,
        32 * MB,
    )?;
    changes(
        format!("比较提交    {} → {}", &base[..8], &head[..8]),
        String::new(),
        data.split(|b| *b == 0),
    )
}
fn changes<'a>(
    message: String,
    committer: String,
    mut chunks: impl Iterator<Item = &'a [u8]>,
) -> Result<Details> {
    let mut files = vec![];
    while let Some(code) = chunks.find(|f| !f.is_empty()) {
        let code = std::str::from_utf8(code)?
            .trim()
            .chars()
            .next()
            .context("缺少文件状态")?;
        let mut name = || -> Result<String> {
            let path = chunks.next().context("提交中缺少文件路径")?;
            ensure!(!path.is_empty(), "文件路径为空");
            Ok(std::str::from_utf8(path)?.to_owned())
        };
        let old_path = if matches!(code, 'R' | 'C') {
            Some(name()?)
        } else {
            None
        };
        files.push(Change {
            path: name()?,
            old_path,
            code,
            side: Side::Commit,
        });
    }
    Ok(Details {
        message,
        committer,
        files,
    })
}

#[cfg(windows)]
mod windows_scan;
#[cfg(windows)]
pub use windows_scan::FullScan;
mod status;
pub use status::{parse_status, status, status_folder, tracked_status, verify_commit};
pub fn refs(g: &Git, c: &Cancel) -> Result<Refs> {
    let mut refs = Refs::default();
    let bytes = g.query(
        &[
            "for-each-ref",
            "--format=%(refname)%00%(objectname)%00%(upstream:short)%00%(worktreepath)",
            "refs/heads",
            "refs/tags",
            "refs/remotes",
            "refs/stash",
            "refs/gitflux/undo",
        ],
        c,
        8 * MB,
    )?;
    let mut stash = false;
    for row in std::str::from_utf8(&bytes)?.lines() {
        let mut fields = row.splitn(4, '\0');
        let name = fields.next().context("无效引用")?;
        let target = fields.next().context("引用缺少目标")?;
        let upstream = fields.next().unwrap_or_default();
        let location = fields.next().unwrap_or_default();
        stash |= name == "refs/stash";
        if let Some(old) = name.strip_prefix("refs/gitflux/undo/")
            && old == target
            && matches!(old.len(), 40 | 64)
        {
            refs.backups.push(old.to_string());
        }
        if let Some(n) = name.strip_prefix("refs/heads/") {
            refs.branch_info.insert(
                n.into(),
                git_model::BranchInfo {
                    tip: target.into(),
                    upstream: upstream.into(),
                    worktree: location.into(),
                },
            );
            refs.branches.push(n.into())
        }
        if let Some(n) = name.strip_prefix("refs/tags/") {
            refs.tag_targets.insert(n.into(), target.into());
            refs.tags.push(n.into())
        }
        if let Some(n) = name.strip_prefix("refs/remotes/") {
            refs.remotes.push(n.into())
        }
    }
    refs.remote_names = String::from_utf8(g.query(&["remote"], c, MB)?)?
        .lines()
        .map(String::from)
        .collect();
    if stash {
        let list = g.query(&["stash", "list", "--format=%H%x00%P%x00%gs"], c, 8 * MB)?;
        for (slot, line) in String::from_utf8_lossy(&list).lines().enumerate() {
            let mut fields = line.splitn(3, '\0');
            let oid = fields.next().context("贮藏编号缺失")?.to_owned();
            ensure!(
                matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()),
                "贮藏编号无效"
            );
            let parents = fields.next().context("贮藏父提交缺失")?;
            let label = fields.next().context("贮藏说明缺失")?.to_owned();
            refs.stashes.push(git_model::StashEntry {
                slot,
                oid,
                label,
                untracked: parents.split_whitespace().nth(2).map(String::from),
            });
        }
    }
    Ok(refs)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_sides_and_rename() {
        let s=parse_status(concat!(
            "# branch.oid 0123456789012345678901234567890123456789\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -3\0",
            "1 MM N... 100644 100644 100644 aaa bbb 有 空格.txt\0",
            "2 RM N... 100644 100755 100755 ccc ddd R100 新\0旧\0",
            "u UU N... 100644 100644 100644 100644 aaa bbb ccc conflict\0? new\0"
        ).as_bytes()).unwrap();
        assert_eq!(
            s.head.as_deref(),
            Some("0123456789012345678901234567890123456789")
        );
        assert_eq!(s.index_entries, ["100644 bbb", "100755 ddd"]);
        assert_eq!(s.unstaged[0].path, "有 空格.txt");
        assert_eq!(s.unstaged[2].path, "conflict");
        assert_eq!(s.conflicts, 1);
        assert_eq!(
            (s.staged.len(), s.unstaged.len(), s.ahead, s.behind),
            (2, 4, 2, 3)
        );
        assert_eq!(s.staged[1].old_path.as_deref(), Some("旧"));
        assert!(s.unstaged[1].old_path.is_none());
        assert_eq!(s.unstaged[2].code, 'U');
        assert_eq!(s.changed_paths, 4);
    }
}

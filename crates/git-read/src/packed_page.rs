//! Narrow read-only path for the first page of ordinary, date-ordered histories.
//! No pack or ref is written. Ambiguous decorations and ordering use Git.
use super::{Cancel, Commit, Git, HistoryPage, Query};
use gix_hash::{Kind::Sha1, ObjectId};
use gix_object::{CommitRef, Find, FindHeader, Kind};
use jiff::{Timestamp, tz::TimeZone};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
};

const BUDGET: usize = 16 * 1024 * 1024;
struct Walker<'a> {
    db: gix_odb::Handle,
    pending: BTreeMap<i64, Commit>,
    labels: HashMap<ObjectId, String>,
    seen: HashSet<ObjectId>,
    zone: TimeZone,
    buf: Vec<u8>,
    remaining: usize,
    first_parent: bool,
    cancel: &'a Cancel,
}

impl Walker<'_> {
    fn enqueue(&mut self, id: ObjectId) -> Option<()> {
        if !self.seen.insert(id) {
            return Some(());
        }
        if self.cancel.cancelled() || self.seen.len() > 1024 {
            return None;
        }
        let header = self.db.try_header(&id).ok()??;
        if header.kind != Kind::Commit || header.size > 1024 * 1024 {
            return None;
        }
        self.remaining = self.remaining.checked_sub(header.size as usize)?;
        let data = self.db.try_find(&id, &mut self.buf).ok()??;
        if data.kind != Kind::Commit || data.data.len() != header.size as usize {
            return None;
        }
        let commit = CommitRef::from_bytes(data.data, Sha1).ok()?;
        if commit.encoding.is_some() || commit.parents.len() > 16 {
            return None;
        }
        let time = commit.committer().ok()?.time().ok()?.seconds;
        if time < 0 || self.pending.contains_key(&time) {
            return None;
        }
        let author = commit.author().ok()?;
        let date = self
            .zone
            .to_datetime(Timestamp::from_second(author.time().ok()?.seconds).ok()?);
        // Git folds the first paragraph. Delegate all non-trivial subjects.
        let body = std::str::from_utf8(commit.message).ok()?;
        let subject = body.lines().next()?;
        if subject.is_empty()
            || subject.trim() != subject
            || subject.contains('\0')
            || body.lines().nth(1).is_some_and(|second| !second.is_empty())
        {
            return None;
        }
        let parents = commit
            .parents()
            .take(if self.first_parent { 1 } else { usize::MAX })
            .map(|v| v.to_string())
            .collect();
        self.pending.insert(
            time,
            Commit {
                id: id.to_string(),
                parents,
                refs: self.labels.get(&id).cloned().unwrap_or_default(),
                author: std::str::from_utf8(author.name).ok()?.to_owned(),
                email: std::str::from_utf8(author.email).ok()?.to_owned(),
                date: format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}",
                    date.year(),
                    date.month(),
                    date.day(),
                    date.hour(),
                    date.minute()
                ),
                subject: subject.into(),
                matched_path: None,
            },
        );
        Some(())
    }
}

/// The caller must hold a before/after ref snapshot and verify effective config.
pub fn packed_first_page(
    g: &Git,
    q: &Query,
    files: &BTreeMap<PathBuf, Vec<u8>>,
    cancel: &Cancel,
) -> Option<HistoryPage> {
    if q.topological
        || q.skip != 0
        || q.limit > 400
        || q.follow
        || q.path.is_some()
        || !q.since.is_empty()
        || !q.until.is_empty()
        || !q.search.is_empty()
        || !q.author.is_empty()
        || !matches!(q.revision.as_str(), "" | "HEAD")
        || cancel.cancelled()
    {
        return None;
    }
    let root = g.git_dir();
    let head = std::str::from_utf8(files.get(&root.join("HEAD"))?)
        .ok()?
        .trim_end()
        .strip_prefix("ref: refs/heads/")?;
    let mut labels = HashMap::new();
    let mut tips = Vec::new();
    let mut current = None;
    for (path, value) in files {
        let name = path.strip_prefix(root).ok()?.to_str()?.replace('\\', "/");
        if matches!(name.as_str(), "HEAD" | "config") {
            continue;
        }
        if labels.len() >= 64 {
            return None;
        }
        let id = ObjectId::from_hex(std::str::from_utf8(value).ok()?.trim_end().as_bytes()).ok()?;
        if id.kind() != Sha1 {
            return None;
        }
        let label = if let Some(branch) = name.strip_prefix("refs/heads/") {
            if branch == head {
                current = Some(id);
                format!("HEAD -> {branch}")
            } else {
                branch.to_owned()
            }
        } else {
            let tag = name.strip_prefix("refs/tags/")?;
            format!("tag: {tag}")
        };
        if labels.insert(id, label).is_some() {
            return None;
        }
        tips.push(id);
    }
    let head_id = current?;
    let db = gix_odb::at_opts(
        root.join("objects"),
        Sha1,
        None,
        gix_odb::store::init::Options {
            alloc_limit_bytes: Some(BUDGET),
            ..Default::default()
        },
    )
    .ok()?;
    let mut walk = Walker {
        db,
        pending: BTreeMap::new(),
        labels,
        seen: HashSet::new(),
        zone: TimeZone::try_system().ok()?,
        buf: Vec::new(),
        remaining: BUDGET,
        first_parent: q.first_parent,
        cancel,
    };
    for id in tips {
        // A tag object requires Git's peeling and decoration rules, even
        // if its target is reachable only through another branch.
        if q.revision.is_empty() || id == head_id {
            walk.enqueue(id)?
        } else if walk.db.try_header(&id).ok()??.kind != Kind::Commit {
            return None;
        }
    }
    let count = q.limit.max(1);
    let mut commits = Vec::with_capacity(count);
    while let Some((_, commit)) = walk.pending.pop_last() {
        if cancel.cancelled() {
            return None;
        }
        if commits.len() == count {
            return Some(HistoryPage {
                commits,
                more: true,
            });
        }
        for parent in &commit.parents {
            walk.enqueue(ObjectId::from_hex(parent.as_bytes()).ok()?)?;
        }
        commits.push(commit);
    }
    Some(HistoryPage {
        commits,
        more: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn packed_merge_respects_ancestry_and_delegates_ambiguous_inputs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let git = |when: &str, args: &[&str]| {
            let result = Command::new("git")
                .args(args)
                .current_dir(root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", root.join("empty"))
                .env("GIT_AUTHOR_DATE", when)
                .env("GIT_COMMITTER_DATE", when)
                .env("GIT_AUTHOR_NAME", "小明")
                .env("GIT_COMMITTER_NAME", "小明")
                .env("GIT_AUTHOR_EMAIL", "dev@example.invalid")
                .env("GIT_COMMITTER_EMAIL", "dev@example.invalid")
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{args:?} {}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        let a = "2024-01-01T01:00:00+08:00";
        let b = "2024-01-01T02:00:00+08:00";
        let c = "2024-01-01T03:00:00+08:00";
        let d = "2024-01-01T04:00:00+08:00";
        git(a, &["init", "-b", "main"]);
        git(a, &["commit", "--allow-empty", "-m", "起点"]);
        git(a, &["tag", "start"]);
        git(b, &["switch", "-c", "topic"]);
        git(b, &["commit", "--allow-empty", "-m", "分支"]);
        git(c, &["switch", "main"]);
        git(c, &["commit", "--allow-empty", "-m", "主线"]);
        git(d, &["merge", "--no-ff", "topic", "-m", "合并"]);
        git(d, &["repack", "-ad"]);
        let g = Git::open(root, std::path::Path::new("git")).unwrap();
        let mut files = BTreeMap::new();
        for key in [
            "HEAD",
            "config",
            "refs/heads/topic",
            "refs/heads/main",
            "refs/tags/start",
        ] {
            let p = g.git_dir().join(key);
            files.insert(p.clone(), fs::read(p).unwrap());
        }
        let cancel = Cancel::default();
        for first_parent in [true, false] {
            for limit in [1, 20] {
                for revision in ["", "HEAD"] {
                    let q = Query {
                        limit,
                        first_parent,
                        revision: revision.into(),
                        ..Default::default()
                    };
                    let native = packed_first_page(&g, &q, &files, &cancel).expect("packed merge");
                    assert_eq!(native, crate::history(&g, &q, &cancel).unwrap());
                }
            }
        }
        let q = Query {
            limit: 20,
            ..Default::default()
        };
        assert!(
            packed_first_page(
                &g,
                &Query {
                    topological: true,
                    ..q.clone()
                },
                &files,
                &cancel
            )
            .is_none()
        );
        let label = g.git_dir().join("refs/heads/main");
        let other = g.git_dir().join("refs/heads/other");
        files.insert(other.clone(), files[&label].clone());
        assert!(packed_first_page(&g, &q, &files, &cancel).is_none());
        git(d, &["switch", "-c", "other"]);
        git(d, &["commit", "--allow-empty", "-m", "相同时间"]);
        git(d, &["switch", "main"]);
        files.insert(other.clone(), fs::read(&other).unwrap());
        assert!(packed_first_page(&g, &q, &files, &cancel).is_none());
        files.remove(&other);
        git(d, &["tag", "-a", "info", "-m", "说明"]);
        let tag = g.git_dir().join("refs/tags/info");
        files.insert(tag.clone(), fs::read(tag).unwrap());
        assert!(packed_first_page(&g, &q, &files, &cancel).is_none());
    }
}

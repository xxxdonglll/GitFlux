use super::*;
use ring::digest::{Context as Hasher, SHA1_FOR_LEGACY_USE_ONLY};
use std::io::Read;
mod reader;

const STATE: &[&str] = &[
    "ORIG_HEAD",
    "MERGE_HEAD",
    "MERGE_MSG",
    "MERGE_MODE",
    "MERGE_RR",
    "AUTO_MERGE",
    "REBASE_HEAD",
    "SQUASH_MSG",
];
const MAX_LIST: usize = 512 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct File {
    pub id: String,
    pub(super) private: bool,
    crlf: bool,
    executable: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub head: String,
    pub tip: String,
    pub detached: bool,
    pub index: String,
    pub files: BTreeMap<String, File>,
    pub state: BTreeMap<String, Vec<u8>>,
    pub pull: Option<Pull>,
    pub draft: String,
}
fn hex(d: ring::digest::Digest) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(d.as_ref().len() * 2);
    for b in d.as_ref() {
        let _ = write!(out, "{b:02x}");
    }
    out
}
fn blob_hash(bytes: &[u8], len: usize) -> String {
    let mut h = Hasher::new(if len == 40 {
        &SHA1_FOR_LEGACY_USE_ONLY
    } else {
        &SHA256
    });
    h.update(format!("blob {}\0", bytes.len()).as_bytes());
    h.update(bytes);
    hex(h.finish())
}
fn valid_meta(name: &str) -> bool {
    STATE.contains(&name)
        || name.strip_prefix("rebase-merge/").is_some_and(|item| {
            !item.is_empty()
                && item
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        })
}
pub(super) fn index_rows(listing: &str) -> Result<BTreeMap<&str, Vec<&str>>> {
    let mut entries = BTreeMap::new();
    for row in listing.split_terminator('\0') {
        let (meta, name) = row
            .split_once('\t')
            .context(i18n::ui().invalid_pull_record)?;
        let mut parts = meta.split(' ');
        ensure!(
            matches!(
                parts.next(),
                Some("100644" | "100755" | "160000" | "120000")
            ),
            "{} · {name}",
            i18n::ui().recovery_locked
        );
        ensure!(
            parts.next().is_some_and(oid)
                && matches!(parts.next(), Some("0" | "1" | "2" | "3"))
                && parts.next().is_none(),
            i18n::ui().invalid_pull_record
        );
        entries.entry(name).or_insert_with(Vec::new).push(meta);
    }
    Ok(entries)
}
fn normalize_crlf(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.contains(&0) || !raw.contains(&b'\n') {
        return None;
    }
    let mut normal = Vec::with_capacity(raw.len());
    for &b in raw {
        if b == b'\n' && normal.pop() != Some(b'\r') {
            return None;
        }
        normal.push(b);
    }
    Some(normal)
}

impl File {
    pub(super) fn capture(path: &Path, stage: Option<&str>, dir: Option<&Path>) -> Result<Self> {
        Self::capture_open(fs::File::open(path)?, stage, dir, &mut Vec::new(), None)
    }

    fn capture_open(
        mut src: fs::File,
        stage: Option<&str>,
        dir: Option<&Path>,
        buf: &mut Vec<u8>,
        task: Option<&Transfer>,
    ) -> Result<Self> {
        use std::io::Seek;
        let meta = src.metadata()?;
        ensure!(meta.is_file(), i18n::ui().recovery_locked);
        #[cfg(unix)]
        let executable = {
            use std::os::unix::fs::PermissionsExt;
            meta.permissions().mode() & 0o111 != 0
        };
        #[cfg(not(unix))]
        let executable = false;
        let tracked = |id: &str, crlf| Self {
            id: id.into(),
            private: false,
            crlf,
            executable,
        };
        let report = |bytes: usize| -> Result<()> {
            if let Some(t) = task {
                t.check_pull()?;
                t.snapshot_progress(0, bytes as u64);
            }
            Ok(())
        };
        // Buffer ordinary files once. Keep the original bytes for CRLF checks
        // and private backups. Never infer equality from Git status or timestamps.
        let buffered = meta.len() <= 16 * 1024 * 1024;
        let id = if buffered {
            buf.resize(meta.len() as usize, 0);
            for chunk in buf.chunks_mut(256 * 1024) {
                src.read_exact(chunk)?;
                report(chunk.len())?;
            }
            ensure!(
                src.metadata()?.len() == meta.len(),
                i18n::ui().repository_changed_before_write
            );
            if let Some(id) = stage {
                if blob_hash(buf, id.len()) == id {
                    return Ok(tracked(id, false));
                }
                if let Some(normal) = normalize_crlf(buf)
                    && blob_hash(&normal, id.len()) == id
                {
                    return Ok(tracked(id, true));
                }
            }
            hex(digest(&SHA256, buf))
        } else {
            let mut sha = Hasher::new(&SHA256);
            let mut blob = stage.map(|id| {
                let mut h = Hasher::new(if id.len() == 40 {
                    &SHA1_FOR_LEGACY_USE_ONLY
                } else {
                    &SHA256
                });
                h.update(format!("blob {}\0", meta.len()).as_bytes());
                h
            });
            buf.resize(256 * 1024, 0);
            let mut total = 0u64;
            loop {
                let n = src.read(buf)?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                report(n)?;
                sha.update(&buf[..n]);
                if let Some(h) = &mut blob {
                    h.update(&buf[..n]);
                }
            }
            ensure!(
                total == meta.len(),
                i18n::ui().repository_changed_before_write
            );
            if let (Some(h), Some(id)) = (blob, stage)
                && hex(h.finish()) == id
            {
                return Ok(tracked(id, false));
            }
            hex(sha.finish())
        };
        if let Some(dir) = dir {
            let dst = safe_path(dir, &id)?;
            if !dst.try_exists()? {
                let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
                if buffered {
                    for chunk in buf.chunks(256 * 1024) {
                        if let Some(t) = task {
                            t.check_pull()?;
                        }
                        tmp.write_all(chunk)?;
                    }
                } else {
                    src.rewind()?;
                    loop {
                        if let Some(t) = task {
                            t.check_pull()?;
                        }
                        let n = src.read(buf)?;
                        if n == 0 {
                            break;
                        }
                        tmp.write_all(&buf[..n])?;
                    }
                }
                tmp.as_file_mut().sync_all()?;
                if let Err(e) = tmp.persist_noclobber(&dst)
                    && e.error.kind() != std::io::ErrorKind::AlreadyExists
                {
                    return Err(e.into());
                }
            }
            // Verify persisted data, including a concurrent writer's deduplicated copy.
            let mut saved = fs::File::open(&dst)?;
            let mut sha = Hasher::new(&SHA256);
            buf.resize(256 * 1024, 0);
            loop {
                if let Some(t) = task {
                    t.check_pull()?;
                }
                let n = saved.read(buf)?;
                if n == 0 {
                    break;
                }
                sha.update(&buf[..n]);
            }
            ensure!(hex(sha.finish()) == id, i18n::ui().invalid_pull_record);
        }
        Ok(Self {
            id,
            private: true,
            crlf: false,
            executable,
        })
    }
    pub(super) fn bytes(&self, repo: &Repository, dir: &Path) -> Result<Vec<u8>> {
        if self.private {
            let raw = fs::read(safe_path(dir, &self.id)?)?;
            ensure!(hash(&raw) == self.id, i18n::ui().invalid_pull_record);
            return Ok(raw);
        }
        let mut raw = repo
            .git
            .local_blob(&self.id, usize::MAX - 1, &Cancel::default())?;
        ensure!(
            blob_hash(&raw, self.id.len()) == self.id,
            i18n::ui().invalid_pull_record
        );
        if self.crlf {
            let mut out = Vec::with_capacity(raw.len());
            for b in raw {
                if b == b'\n' {
                    out.push(b'\r');
                }
                out.push(b);
            }
            raw = out;
        }
        Ok(raw)
    }
    pub(super) fn write(&self, path: &Path, data: &[u8]) -> Result<()> {
        store(path, data)?;
        #[cfg(unix)]
        if self.executable {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    }
}
impl Snapshot {
    pub(super) fn validate(&self, branch: &str) -> Result<()> {
        ensure!(
            oid(&self.head) && oid(&self.tip) && (self.detached || self.head == self.tip),
            i18n::ui().invalid_pull_record
        );
        if let Some(t) = &self.pull {
            ensure!(
                valid_id(&t.id)
                    && t.branch == branch
                    && oid(&t.original)
                    && oid(&t.target)
                    && t.stash.as_deref().is_none_or(oid),
                i18n::ui().invalid_pull_record
            );
        }
        for (key, data) in &self.state {
            ensure!(valid_meta(key), i18n::ui().invalid_pull_record);
            if key == "rebase-merge/git-rebase-todo" {
                ensure!(
                    std::str::from_utf8(data)?.lines().all(|line| {
                        let l = line.trim();
                        l.is_empty()
                            || l.starts_with('#')
                            || matches!(
                                l.split_whitespace().next(),
                                Some("pick" | "p" | "drop" | "d" | "noop")
                            )
                    }),
                    i18n::ui().ai_rehearse_unsupported
                );
            }
        }
        ensure!(
            self.files.values().all(|f| oid(&f.id)),
            i18n::ui().invalid_pull_record
        );
        index_rows(&self.index)?;
        Ok(())
    }
    pub(super) fn pin(&self, repo: &Repository, group: &str, n: usize, target: &str) -> Result<()> {
        let blobs = index_rows(&self.index)?
            .into_values()
            .flatten()
            .filter(|s| !s.starts_with("160000 "))
            .filter_map(|s| s.split(' ').nth(1))
            .collect();
        let mut commits = vec![self.head.as_str(), self.tip.as_str(), target];
        if let Some(t) = &self.pull {
            commits.extend([t.original.as_str(), t.target.as_str()]);
            commits.extend(t.stash.as_deref());
        }
        let auto = self
            .state
            .get("AUTO_MERGE")
            .map(|v| std::str::from_utf8(v))
            .transpose()?
            .map(str::trim);
        repo.git.pin_recovery(group, n, &blobs, auto, &commits)
    }
}
impl Repository {
    pub(super) fn snapshot(
        &self,
        branch: &str,
        dir: Option<&Path>,
        draft: &str,
    ) -> Result<Snapshot> {
        self.snapshot_observed(branch, dir, draft, None)
    }
    pub(super) fn snapshot_observed(
        &self,
        branch: &str,
        dir: Option<&Path>,
        draft: &str,
        task: Option<&Transfer>,
    ) -> Result<Snapshot> {
        if let Some(t) = task {
            t.check_pull()?;
        }
        let git = &self.git;
        let root = git.git_dir();
        let pull = if self.pull_pending() {
            Some(self.pull_state()?)
        } else {
            None
        };
        let current = git.text(&["rev-parse", "--abbrev-ref", "HEAD"])?;
        let detached = current.trim() == "HEAD";
        ensure!(
            current.trim() == branch
                || detached
                    && pull
                        .as_ref()
                        .is_some_and(|p| p.rebase && p.branch == branch),
            i18n::ui().recovery_other
        );
        let tip = git
            .text(&["rev-parse", "--verify", &format!("refs/heads/{branch}")])?
            .trim()
            .to_owned();
        let head = git
            .text(&["rev-parse", "--verify", "HEAD"])?
            .trim()
            .to_owned();
        let mut state = BTreeMap::new();
        let mut names: Vec<String> = STATE.iter().map(|s| s.to_string()).collect();
        let rb = safe_path(root, "rebase-merge")?;
        if rb.try_exists()? {
            ensure!(
                pull.as_ref().is_some_and(|p| p.rebase),
                i18n::ui().recovery_other
            );
            for entry in fs::read_dir(rb)? {
                let name = entry?
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!(i18n::ui().unsupported_path))?;
                names.push(format!("rebase-merge/{name}"));
            }
        }
        for name in [
            "rebase-apply",
            "sequencer",
            "REVERT_HEAD",
            "CHERRY_PICK_HEAD",
            "BISECT_START",
            "MERGE_AUTOSTASH",
        ] {
            ensure!(
                !safe_path(root, name)?.try_exists()?,
                i18n::ui().recovery_other
            );
        }
        for name in names {
            let path = safe_path(root, &name)?;
            if path.try_exists()? {
                ensure!(
                    path.is_file() && path.metadata()?.len() <= 64 * 1024 * 1024,
                    i18n::ui().recovery_locked
                );
                state.insert(name, fs::read(path)?);
            }
        }
        ensure!(
            pull.is_some() || !state.contains_key("MERGE_HEAD"),
            i18n::ui().recovery_other
        );
        let query = |args: &[&str]| match task {
            Some(t) => t.query(git, args, MAX_LIST),
            None => git.query(args, &Cancel::default(), MAX_LIST),
        };
        let index = String::from_utf8(query(&["ls-files", "--stage", "-z"])?)?;
        let others = String::from_utf8(query(&[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
        ])?)?;
        let mut rows = index_rows(&index)?;
        for name in others.split_terminator('\0') {
            rows.entry(name).or_default();
        }
        let files = reader::scan(self.path(), rows, dir, task);
        if let Some(t) = task {
            t.check_pull()?;
        }
        let s = Snapshot {
            head,
            tip,
            detached,
            index,
            files: files?,
            state,
            pull,
            draft: draft.into(),
        };
        s.validate(branch)?;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_exact_reuse_and_private_fallback() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let src = tmp.path().join("a.cs");
        let dst = tmp.path().join("backup");
        fs::create_dir(&dst)?;
        for width in [40, 64] {
            let expected = blob_hash(b"x\ny\n", width);
            for (raw, private, crlf) in [
                (b"x\ny\n".as_slice(), false, false),
                (b"x\r\ny\r\n", false, true),
                (b"x\r\ny\n", true, false),
                (b"w\ny\n", true, false),
                (b"x\0\ny\n", true, false),
                (b"smudged filter output", true, false),
            ] {
                fs::write(&src, raw)?;
                let item = File::capture(&src, Some(&expected), Some(&dst))?;
                assert_eq!((item.private, item.crlf), (private, crlf));
                if private {
                    assert_eq!(fs::read(dst.join(&item.id))?, raw);
                } else {
                    assert_eq!(item.id, expected);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn snapshot_listing_reports_deleted_and_skips_gitlinks() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::create_dir(root.join("dir"))?;
        fs::write(root.join("dir/a"), "local")?;
        let rows = BTreeMap::from([
            ("dir/a", Vec::new()),
            ("dir/missing", vec!["100644 1234 0"]),
            ("module", vec!["160000 1234 0"]),
        ]);
        let task = Transfer::default();
        let files = reader::scan(root, rows, None, Some(&task))?;
        assert_eq!(files.len(), 1);
        assert!(files.contains_key("dir/a"));
        let state = task.progress();
        assert_eq!(state.files, Some((2, 2)));
        assert_eq!(state.percent, Some(100));
        assert_eq!(state.bytes_read, 5);
        let outside = BTreeMap::from([("../outside", Vec::new())]);
        assert!(reader::scan(root, outside, None, None).is_err());
        Ok(())
    }
}

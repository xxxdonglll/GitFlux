//! Full Windows worktree scan. Cache the index, never the previous porcelain result.
//! Only omit files whose fresh directory metadata matches Git's ordinary v2 entries.
//! Unknown formats, staged edits and ambiguous walks use ordinary Git status.
use super::{Cancel, Git, Status, status::read_paths};
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    os::windows::fs::MetadataExt,
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

mod directory;
use directory::{Entry, Reader};

const MIN_INDEX: u64 = if cfg!(test) { 12 } else { 4 * 1024 * 1024 };
const MAX_INDEX: u64 = 48 * 1024 * 1024;
const PATH_LIMIT: usize = 16;

#[derive(Default)]
pub struct FullScan(Mutex<Option<Arc<Snapshot>>>);

#[derive(Default)]
struct Dir {
    children: BTreeSet<String>,
    entries: Vec<u32>,
}
struct Index {
    bytes: Vec<u8>,
    dirs: Vec<(String, Dir)>,
}
struct Snapshot {
    stamp: (u64, u64, u64),
    head: String,
    index: Index,
    hint: Mutex<Vec<String>>,
}
fn number(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn filetime(b: &[u8], at: usize) -> Option<u64> {
    Some((number(b, at)? as u64 + 11_644_473_600) * 10_000_000 + number(b, at + 4)? as u64 / 100)
}

impl Index {
    // https://git-scm.com/docs/gitformat-index. Only SHA-1, regular files,
    // stage 0, short paths, no extended flags, no split/sparse index.
    fn parse(bytes: Vec<u8>) -> Option<Self> {
        if bytes.get(..8)? != b"DIRC\0\0\0\x02" {
            return None;
        }
        let count = number(&bytes, 8)? as usize;
        let mut dirs: BTreeMap<String, Dir> = BTreeMap::new();
        let mut off = 12;
        let mut last = "";
        let mut dir = dirs.entry(String::new()).or_default();
        for _ in 0..count {
            let n = u16::from_be_bytes(bytes.get(off + 60..off + 62)?.try_into().ok()?) as usize;
            if n == 0
                || n >= 4095
                || number(&bytes, off + 24)? != 0o100644
                || number(&bytes, off + 16)? != 0
                || number(&bytes, off + 20)? != 0
                || number(&bytes, off + 28)? != 0
                || number(&bytes, off + 32)? != 0
            {
                return None;
            }
            let path = std::str::from_utf8(bytes.get(off + 62..off + 62 + n)?).ok()?;
            if bytes.get(off + 62 + n) != Some(&0) || path.contains(['\0', '\\', ':']) {
                return None;
            }
            let (prefix, name) = path.rsplit_once('/').unwrap_or(("", path));
            if path.starts_with('/')
                || name.is_empty()
                || name.eq_ignore_ascii_case(".git")
                || name.ends_with([' ', '.'])
            {
                return None;
            }
            if prefix != last {
                if !prefix.is_empty()
                    && prefix.split('/').any(|v| {
                        matches!(v, "" | "." | "..")
                            || v.eq_ignore_ascii_case(".git")
                            || v.ends_with(['.', ' '])
                    })
                {
                    return None;
                }
                if dirs.len() > 32768 || prefix.matches('/').count() > 96 {
                    return None;
                }
                dir = dirs.entry(prefix.to_owned()).or_default();
                last = prefix;
            }
            dir.entries.push(off as u32);
            off += (63 + n).next_multiple_of(8);
        }
        let end = bytes.len().checked_sub(20)?;
        while off < end {
            if !bytes.get(off)?.is_ascii_uppercase() {
                return None;
            }
            off += 8 + number(&bytes, off + 4)? as usize;
        }
        if off != end {
            return None;
        }
        for path in dirs.keys().cloned().collect::<Vec<_>>() {
            let mut prefix = path.as_str();
            while !prefix.is_empty() {
                let (parent, child) = prefix.rsplit_once('/').unwrap_or(("", prefix));
                if !dirs
                    .entry(parent.into())
                    .or_default()
                    .children
                    .insert(child.into())
                {
                    break;
                }
                prefix = parent;
            }
        }
        Some(Self {
            bytes,
            dirs: dirs.into_iter().collect(),
        })
    }
    fn name(&self, off: u32, prefix: &str) -> &[u8] {
        let off = off as usize;
        let n = u16::from_be_bytes([self.bytes[off + 60], self.bytes[off + 61]]) as usize;
        let start = off + 62;
        &self.bytes[start + prefix.len() + usize::from(!prefix.is_empty())..start + n]
    }
    fn matches(&self, off: u32, meta: &Entry, index_time: u64) -> bool {
        let o = off as usize;
        !meta.directory
            && meta.size < u32::MAX as u64
            && number(&self.bytes, o + 36) == Some(meta.size as u32)
            && meta.modified / 10_000_000 < index_time / 10_000_000
            && filetime(&self.bytes, o + 8) == Some(meta.modified)
            && filetime(&self.bytes, o) == Some(meta.created)
    }
    fn directory(
        &self,
        reader: &mut Reader,
        prefix: &str,
        dir: &Dir,
        time: u64,
        out: &mut Vec<String>,
        c: &Cancel,
    ) -> Option<()> {
        let mut seen = 0;
        let mut children = 0;
        let mut dirty = false;
        reader.walk(prefix, |name, m| {
            if c.cancelled() {
                return None;
            }
            if prefix.is_empty() && name == ".git" {
                return Some(true);
            }
            if m.directory && dir.children.contains(name) {
                children += 1;
                return Some(true);
            }
            let tracked = dir
                .entries
                .get(seen)
                .filter(|&&o| self.name(o, prefix) == name.as_bytes())
                .or_else(|| {
                    let i = dir
                        .entries
                        .binary_search_by(|&o| self.name(o, prefix).cmp(name.as_bytes()))
                        .ok()?;
                    dir.entries.get(i)
                });
            if let Some(&off) = tracked {
                seen += 1;
                if self.matches(off, &m, time) {
                    return Some(true);
                }
            }
            if prefix.is_empty() {
                out.push(name.into());
                if out.len() > PATH_LIMIT {
                    return None;
                }
            } else {
                dirty = true;
                return Some(false);
            }
            Some(true)
        })?;
        if dirty || seen != dir.entries.len() || children != dir.children.len() {
            if prefix.is_empty() {
                return None;
            }
            out.push(prefix.into());
        }
        Some(())
    }
    // Compare every byte (including extensions), without allocating a second
    // 20–48 MiB index on each refresh. A changed index must be reparsed.
    fn unchanged(&self, path: &Path, c: &Cancel) -> Option<bool> {
        let mut f = fs::File::open(path).ok()?;
        let mut buf = vec![0u8; 256 * 1024];
        for chunk in self.bytes.chunks(buf.len()) {
            if c.cancelled() {
                return None;
            }
            let dst = &mut buf[..chunk.len()];
            f.read_exact(dst).ok()?;
            if dst != chunk {
                return Some(false);
            }
        }
        Some(f.read(&mut buf[..1]).ok()? == 0)
    }
    fn scan(&self, root: &Path, time: u64, c: &Cancel) -> Option<Vec<String>> {
        let threads = thread::available_parallelism()
            .ok()?
            .get()
            .min(6)
            .min(self.dirs.len());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let mut paths = thread::scope(|scope| {
            let workers = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut out = vec![];
                        let mut reader = Reader::new(root);
                        while let Some((path, dir)) = self
                            .dirs
                            .get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                        {
                            if c.cancelled() || out.len() > PATH_LIMIT {
                                return None;
                            }
                            self.directory(&mut reader, path, dir, time, &mut out, c)?;
                        }
                        Some(out)
                    })
                })
                .collect::<Vec<_>>();
            let mut all = vec![];
            for worker in workers {
                all.extend(worker.join().ok()??)
            }
            Some(all)
        })?;
        if paths.len() > PATH_LIMIT || paths.iter().map(String::len).sum::<usize>() > 8192 {
            return None;
        }
        // Even clean trees require a live branch/upstream and operation read.
        if paths.is_empty() {
            paths.push(
                self.dirs
                    .iter()
                    .find(|(p, d)| !p.is_empty() && d.children.is_empty())?
                    .0
                    .clone(),
            )
        }
        paths.sort_unstable();
        Some(paths)
    }
}
fn stamp(path: &Path) -> Option<(u64, u64, u64)> {
    let m = path.symlink_metadata().ok()?;
    if !m.is_file() || !(MIN_INDEX..=MAX_INDEX).contains(&m.len()) {
        return None;
    }
    Some((m.creation_time(), m.last_write_time(), m.len()))
}
fn eligible(s: &Status) -> bool {
    s.head.as_ref().is_some_and(|head| head.len() == 40)
        && s.operation.is_none()
        && s.staged.is_empty()
        && s.conflicts == 0
}

impl Snapshot {
    fn new(index: Index, status: &Status, stamp: (u64, u64, u64)) -> Option<Arc<Self>> {
        let mut paths = BTreeSet::new();
        for file in &status.unstaged {
            let path = file
                .path
                .rsplit_once('/')
                .map_or(file.path.as_str(), |(p, _)| p);
            paths.insert(path);
            if paths.len() > PATH_LIMIT {
                break;
            }
        }
        let hint =
            if paths.len() <= PATH_LIMIT && paths.iter().map(|p| p.len()).sum::<usize>() <= 8192 {
                paths.into_iter().map(String::from).collect()
            } else {
                Vec::new()
            };
        Some(Arc::new(Self {
            stamp,
            head: status.head.clone()?,
            index,
            hint: Mutex::new(hint),
        }))
    }
}

impl FullScan {
    pub fn read(&self, g: &Git, c: &Cancel) -> Result<Status> {
        ensure!(!c.cancelled(), i18n::ui().read_canceled);
        let path = g.git_dir().join("index");
        let Some(before) = stamp(&path) else {
            return super::status(g, c);
        };
        // A replaced index cannot use the speculative path query. Drop its
        // snapshot before allocating another large index. Matching metadata
        // never proves equality: the warm path still verifies every byte.
        let cached = {
            let mut slot = self.0.lock().unwrap();
            if slot.as_ref().is_some_and(|s| s.stamp != before) {
                *slot = None;
            }
            slot.clone()
        };
        let Some(snapshot) = cached else {
            // On first open, overlap parsing with Git's authoritative full read.
            // Never use the parsed entries to answer this first request.
            let (status, parsed) = thread::scope(|scope| {
                let worker = scope.spawn(|| Index::parse(fs::read(&path).ok()?));
                let status = super::status(g, c);
                (status, worker.join().ok().flatten())
            });
            let status = status?;
            if let Some(index) = parsed
                && eligible(&status)
                && stamp(&path) == Some(before)
                && !c.cancelled()
            {
                let fresh = Snapshot::new(index, &status, before);
                *self.0.lock().unwrap() = fresh;
            }
            return Ok(status);
        };
        let query = |paths: &[String]| {
            read_paths(
                g,
                c,
                "--untracked-files=all",
                &paths.iter().map(String::as_str).collect::<Vec<_>>(),
            )
        };
        // The previous path set predicts which fresh query to start. Reuse the
        // answer only if both the index bytes and the new directory walk agree.
        let profile = std::env::var_os("GITFLUX_SCAN_TIMINGS").map(|_| std::time::Instant::now());
        let mark = |event: &str| {
            if let Some(t) = profile {
                eprintln!("{event} {:.2}", t.elapsed().as_secs_f64() * 1000.)
            }
        };
        let (unchanged, answer) = thread::scope(|scope| {
            let hint = snapshot.hint.lock().unwrap().clone();
            let early = (!hint.is_empty()).then(|| {
                scope.spawn(move || {
                    let result = query(&hint);
                    mark("git");
                    (hint, result)
                })
            });
            // Walking tracked directories and comparing the index are independent.
            // Discard the walk if the snapshot no longer describes this index.
            let verifier = scope.spawn(|| {
                let matches = snapshot.index.unchanged(&path, c);
                mark("index");
                matches
            });
            let walked = snapshot.index.scan(g.dir(), before.1, c);
            mark("walk");
            let unchanged = verifier.join().ok().flatten() == Some(true);
            let found = walked.filter(|_| unchanged);
            let early = early.and_then(|worker| worker.join().ok());
            let answer = found.and_then(|paths| {
                let result = match early {
                    Some((hint, result)) if hint == paths => result,
                    _ => query(&paths),
                };
                result.ok().map(|s| (s, paths))
            });
            (unchanged, answer)
        });
        if let Some((s, paths)) = answer
            && eligible(&s)
            && s.head.as_ref() == Some(&snapshot.head)
            && stamp(&path) == Some(before)
            && !c.cancelled()
        {
            *snapshot.hint.lock().unwrap() = paths;
            return Ok(s);
        }
        let status = super::status(g, c)?;
        if eligible(&status) && stamp(&path) == Some(before) {
            if status.head.as_ref() != Some(&snapshot.head) || !unchanged {
                let fresh = fs::read(&path)
                    .ok()
                    .filter(|_| stamp(&path) == Some(before))
                    .and_then(Index::parse)
                    .and_then(|index| Snapshot::new(index, &status, before));
                *self.0.lock().unwrap() = fresh;
            }
        } else {
            *self.0.lock().unwrap() = None
        }
        Ok(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streaming_comparison_checks_length_and_chunk_boundaries() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("index");
        let mut bytes = vec![3; 256 * 1024 + 1];
        let index = Index {
            bytes: bytes.clone(),
            dirs: Vec::new(),
        };
        let token = Cancel::default();
        fs::write(&path, &bytes).unwrap();
        assert_eq!(index.unchanged(&path, &token), Some(true));
        bytes[256 * 1024] = 4;
        fs::write(&path, &bytes).unwrap();
        assert_eq!(index.unchanged(&path, &token), Some(false));
        bytes[256 * 1024] = 3;
        bytes.push(1);
        fs::write(&path, &bytes).unwrap();
        assert_eq!(index.unchanged(&path, &token), Some(false));
        token.cancel();
        assert_eq!(index.unchanged(&path, &token), None);
    }
    #[test]
    fn invalid_index_never_drives_a_scan() {
        for b in [
            vec![],
            b"DIRC\0\0\0\x04".to_vec(),
            b"DIRC\0\0\0\x02\0\0\0\x01".to_vec(),
        ] {
            assert!(Index::parse(b).is_none())
        }
    }
    #[test]
    fn verified_scan_never_reuses_status() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let git = Git::create(&root.join("tree"), Path::new("git"), None).unwrap();
        let root = git.dir();
        let run = |args: &[&str]| {
            let result = std::process::Command::new("git")
                .current_dir(root)
                .args([
                    "-c",
                    "user.name=QA",
                    "-c",
                    "user.email=qa@example.invalid",
                    "-c",
                    "core.hooksPath=no-hooks",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "index.version=2",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(result.status.success(), "{:?}", result.stderr)
        };
        let write = |path: &str, text: &str| fs::write(root.join(path), text).unwrap();
        for name in ["x[1]", "x1", "根目录", "nested/a"] {
            fs::create_dir_all(root.join(name)).unwrap();
            write(&format!("{name}/f"), "abc");
            let f = fs::File::options()
                .write(true)
                .open(root.join(name).join("f"))
                .unwrap();
            f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(5))
                .unwrap();
        }
        run(&["add", "."]);
        run(&["commit", "-m", "original"]);
        let scan = FullScan::default();
        let c = Cancel::default();
        let check = || {
            let a = scan.read(&git, &c).unwrap();
            let b = crate::status(&git, &c).unwrap();
            assert_eq!(a, b);
        };
        check();
        assert!(scan.0.lock().unwrap().is_some());
        check();
        assert!(
            scan.0.lock().unwrap().as_ref().is_some_and(|index| !index
                .hint
                .lock()
                .unwrap()
                .is_empty())
        );
        write("x[1]/f", "edited");
        check();
        write("x[1]/f", "abc");
        write("x1/f", "xyz");
        check();
        write("根目录/另一个 [a]", "data");
        check();
        write(".gitignore", "*.log\n");
        write("nested/a/i.log", "ignored");
        check();
        fs::create_dir(root.join("new")).unwrap();
        write("new/file", "new");
        check();
        fs::remove_file(root.join("x1/f")).unwrap();
        check();
        write(".gitignore", "");
        check();
        run(&["add", "--all"]);
        check();
        assert!(scan.0.lock().unwrap().is_none());
        run(&["commit", "-m", "new state"]);
        check();
        check();
        run(&["update-index", "--index-version=4"]);
        check();
        assert!(scan.0.lock().unwrap().is_none());
        c.cancel();
        assert!(scan.read(&git, &c).is_err());
    }
}

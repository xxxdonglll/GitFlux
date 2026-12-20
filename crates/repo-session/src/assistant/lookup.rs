//! Lazily expose only ordinary tracked files matching the index of this pull round.
use super::*;
use ai::{Edit, Query, Related};
use std::collections::BTreeMap;
use std::path::Path;

pub(super) fn ignored(repo: &Repository, names: &[&str], c: &Cancel) -> Result<BTreeSet<String>> {
    let mut args = vec!["ls-files", "-ci", "--exclude-standard", "-z", "--"];
    args.extend_from_slice(names);
    let data = repo.git.query(&args, c, 16 * 1024 * 1024)?;
    Ok(String::from_utf8(data)?
        .split_terminator('\0')
        .map(str::to_owned)
        .collect())
}
pub(super) fn allowed(path: &str) -> bool {
    !ai::sensitive(path)
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|p| {
            p.eq_ignore_ascii_case(".git")
                || p.eq_ignore_ascii_case(".gitmodules")
                || p.eq_ignore_ascii_case(".gitattributes")
        })
}
struct Document {
    name: String,
    raw: String,
    normalized: String,
    editable: bool,
}
pub(super) struct Library<'a> {
    repo: &'a Repository,
    round: &'a Round,
    c: &'a Cancel,
    paths: BTreeMap<String, String>,
    cache: BTreeMap<usize, Document>,
    bytes: usize,
    loaded: bool,
}
fn code(path: &str) -> bool {
    matches!(
        Path::new(path).extension().and_then(|v| v.to_str()),
        Some(
            "cs" | "rs"
                | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "java"
                | "kt"
                | "py"
                | "cpp"
                | "c"
                | "h"
                | "hpp"
                | "go"
                | "swift"
                | "lua"
                | "vue"
                | "dart"
                | "rb"
                | "php"
        )
    ) && !path.starts_with('.')
        && !path.ends_with("build.rs")
        && !path.contains("/.")
}
impl<'a> Library<'a> {
    pub fn new(repo: &'a Repository, round: &'a Round, c: &'a Cancel) -> Self {
        Self {
            repo,
            round,
            c,
            paths: BTreeMap::new(),
            cache: BTreeMap::new(),
            bytes: 0,
            loaded: false,
        }
    }
    fn catalog(&mut self) -> Result<()> {
        if self.loaded {
            return Ok(());
        }
        let ignored = ignored(self.repo, &[], self.c)?;
        let data = self
            .repo
            .git
            .query(&["ls-files", "-sz"], self.c, 64 * 1024 * 1024)?;
        for entry in data.split(|b| *b == 0) {
            let Some((meta, name)) = std::str::from_utf8(entry)
                .ok()
                .and_then(|s| s.split_once('\t'))
            else {
                continue;
            };
            let mut fields = meta.split_whitespace();
            if matches!(fields.next(), Some("100644" | "100755"))
                && let Some(oid) = fields.next()
                && fields.next() == Some("0")
                && !ignored.contains(name)
                && allowed(name)
            {
                self.paths.insert(name.to_owned(), oid.to_owned());
            }
        }
        self.loaded = true;
        Ok(())
    }
    fn load(&mut self, name: &str) -> Result<usize> {
        if let Some((&id, _)) = self.cache.iter().find(|(_, d)| d.name == name) {
            return Ok(id);
        }
        let path = safe_path(self.repo.path(), name)?;
        let meta = path.symlink_metadata()?;
        let size = meta.len() as usize;
        ensure!(
            meta.is_file() && size <= 2 * 1024 * 1024 && self.bytes + size <= 12 * 1024 * 1024,
            "文件过大"
        );
        let oid = self.paths.get(name).context(CHANGED)?;
        let index = String::from_utf8(self.repo.git.query(
            &["cat-file", "blob", oid],
            self.c,
            2 * 1024 * 1024,
        )?)?;
        let raw = fs::read_to_string(&path)?;
        let normalized = raw.replace("\r\n", "\n");
        ensure!(
            normalized == index.replace("\r\n", "\n")
                && !ai::sensitive(&raw)
                && !normalized.contains('\r')
                && !normalized.starts_with("version https://git-lfs."),
            "文件不可用"
        );
        let id = self.round.inputs.len() + 1 + self.cache.len();
        self.bytes += raw.len();
        let editable = code(name) && !meta.permissions().readonly();
        self.cache.insert(
            id,
            Document {
                name: name.into(),
                raw,
                normalized,
                editable,
            },
        );
        Ok(id)
    }
    fn excerpt(
        &self,
        id: usize,
        start: usize,
        query: Option<&str>,
        limit: usize,
    ) -> Result<Related> {
        let doc = self.cache.get(&id).context("关联文件编号无效")?;
        let text = &doc.normalized;
        let at = if start > 0 {
            start - 1
        } else {
            query.and_then(|q| text.find(q)).map_or(0, |n| {
                text[..n]
                    .bytes()
                    .filter(|b| *b == b'\n')
                    .count()
                    .saturating_sub(5)
            })
        };
        let offset = if at == 0 {
            0
        } else {
            text.match_indices('\n')
                .nth(at - 1)
                .context("读取范围无效")?
                .0
                + 1
        };
        let s = &text[offset..];
        let mut end = s.floor_char_boundary(s.len().min(limit));
        if end < s.len() {
            end = s[..end].rfind('\n').context("关联文件单行过长")? + 1;
        }
        Ok(Related {
            file: id,
            path: doc.name.clone(),
            start: at + 1,
            text: s[..end].to_string(),
            more: end < s.len(),
            editable: doc.editable,
        })
    }
    pub fn query(&mut self, q: &Query) -> Result<Vec<Related>> {
        ensure!(
            !self.c.cancelled()
                && self.repo.tracked()? == self.round.status
                && self.repo.pull_state()? == self.round.state,
            "{CHANGED}"
        );
        if let Some(id) = q.read {
            return Ok(vec![self.excerpt(id, q.start, None, 8192)?]);
        }
        self.catalog()?;
        let key = q.search.as_deref().context("请输入检索内容")?;
        let hits = self.repo.git.query(
            &[
                "grep",
                "--cached",
                "--no-textconv",
                "-I",
                "-l",
                "-z",
                "-F",
                "-e",
                key,
                "--",
            ],
            self.c,
            8 * 1024 * 1024,
        )?;
        let mut seen = BTreeSet::new();
        let names = self
            .paths
            .keys()
            .map(String::as_str)
            .filter(|n| n.contains(key))
            .chain(
                hits.split(|c| *c == 0)
                    .filter_map(|s| std::str::from_utf8(s).ok()),
            )
            .filter(|n| self.paths.contains_key(*n) && seen.insert(*n))
            .skip(q.start.saturating_sub(1))
            .take(24)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut out = Vec::new();
        for name in names {
            ensure!(!self.c.cancelled(), "已停止检索");
            if let Ok(id) = self.load(&name)
                && let Ok(doc) = self.excerpt(id, 0, Some(key), 2304)
            {
                out.push(doc);
                if out.len() == 5 {
                    break;
                }
            }
        }
        Ok(out)
    }
    pub fn check(&self, skip: &BTreeSet<String>) -> Result<()> {
        for doc in self.cache.values().filter(|d| !skip.contains(&d.name)) {
            ensure!(
                fs::read(safe_path(self.repo.path(), &doc.name)?)? == doc.raw.as_bytes(),
                "{CHANGED}"
            );
        }
        Ok(())
    }
    pub fn repairs(&self, edits: &[Edit]) -> Result<Vec<WriteFile>> {
        let mut changes: BTreeMap<usize, Vec<(usize, usize, &str)>> = BTreeMap::new();
        ensure!(edits.len() <= 48, "额外修改范围过大");
        for e in edits {
            let doc = self
                .cache
                .get(&e.file)
                .filter(|d| d.editable)
                .context(CHANGED)?;
            let text = &doc.normalized;
            let pos = text.find(&e.old).context(CHANGED)?;
            ensure!(
                text.rfind(&e.old) == Some(pos),
                "{} 中关联修改位置不唯一",
                doc.name
            );
            let item = (pos, pos + e.old.len(), e.new.as_str());
            let list = changes.entry(e.file).or_default();
            if !list.contains(&item) {
                list.push(item)
            }
        }
        let mut writes = vec![];
        for (id, mut spans) in changes {
            let doc = &self.cache[&id];
            let mut next = doc.normalized.clone();
            spans.sort_unstable();
            let mut end = next.len();
            for (a, b, new) in spans.into_iter().rev() {
                ensure!(b <= end, "{} 中多个关联修改重叠", doc.name);
                next.replace_range(a..b, new);
                end = a;
            }
            ai::validate_candidate(&doc.name, &next)?;
            if doc.raw.contains("\r\n") {
                ensure!(
                    doc.normalized.replace('\n', "\r\n") == doc.raw,
                    "关联文件混合换行符，保留冲突"
                );
                next = next.replace('\n', "\r\n");
            }
            writes.push(WriteFile {
                name: doc.name.clone(),
                old: doc.raw.clone(),
                new: next,
                conflict: false,
            })
        }
        Ok(writes)
    }
}

//! Lazily expose only ordinary tracked files matching the index of this conflict round.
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
            meta.is_file()
                && size <= super::limits::LOOKUP_FILE_BYTES
                && self.bytes + size <= super::limits::LOOKUP_TOTAL_BYTES,
            i18n::ui().file_too_large
        );
        let oid = self
            .paths
            .get(name)
            .context(i18n::ui().ai_snapshot_changed)?;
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
            i18n::ui().file_unavailable
        );
        let id = self.round.inputs.len() + 1 + self.cache.len();
        self.bytes += raw.len();
        let editable = code(name)
            && !meta.permissions().readonly()
            && !self.round.status.staged.iter().any(|s| s.path == name);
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
        let doc = self
            .cache
            .get(&id)
            .context(i18n::ui().invalid_related_file_id)?;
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
                .context(i18n::ui().invalid_read_range)?
                .0
                + 1
        };
        let s = &text[offset..];
        let mut end = s.floor_char_boundary(s.len().min(limit));
        if end < s.len() {
            end = s[..end]
                .rfind('\n')
                .context(i18n::ui().line_too_long_in_related_file)?
                + 1;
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
        self.round.check_operation(self.repo)?;
        ensure!(
            !self.c.cancelled() && self.repo.tracked()? == self.round.status,
            i18n::ui().ai_snapshot_changed
        );
        if let Some(id) = q.read {
            return Ok(vec![self.excerpt(id, q.start, None, 8192)?]);
        }
        self.catalog()?;
        let key = q.search.as_deref().context(i18n::ui().enter_search_text)?;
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
            ensure!(!self.c.cancelled(), i18n::ui().search_stopped);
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
                i18n::ui().ai_snapshot_changed
            );
        }
        Ok(())
    }
    pub fn repairs(&self, edits: &[Edit]) -> Result<Vec<WriteFile>> {
        let mut changes: BTreeMap<usize, Vec<(usize, usize, &str)>> = BTreeMap::new();
        ensure!(edits.len() <= 48, i18n::ui().extra_edits_too_extensive);
        for e in edits {
            let doc = self
                .cache
                .get(&e.file)
                .filter(|d| d.editable)
                .context(i18n::ui().ai_snapshot_changed)?;
            let text = &doc.normalized;
            let pos = text.find(&e.old).context(i18n::ui().ai_snapshot_changed)?;
            ensure!(
                text.rfind(&e.old) == Some(pos),
                i18n::fmt!(ambiguous_edit_location_in, doc.name)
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
                ensure!(b <= end, i18n::fmt!(overlapping_edits_in, doc.name));
                next.replace_range(a..b, new);
                end = a;
            }
            ai::validate_candidate(&doc.name, &next)?;
            if doc.raw.contains("\r\n") {
                ensure!(
                    doc.normalized.replace('\n', "\r\n") == doc.raw,
                    i18n::ui().mixed_line_endings
                );
                next = next.replace('\n', "\r\n");
            }
            writes.push(WriteFile {
                name: doc.name.clone(),
                old: doc.raw.clone(),
                new: next,
                conflict: false,
                explanation: format!(
                    "{} {}",
                    i18n::output_language().catalog().ai_output_related,
                    edits
                        .iter()
                        .filter(|e| e.file == id)
                        .map(|e| e.symbol.as_str())
                        .collect::<Vec<_>>()
                        .join(i18n::output_language().catalog().ai_output_list)
                ),
            })
        }
        Ok(writes)
    }
}

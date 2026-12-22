//! Screen the entire change before exposing any part of it to a model.
use super::limits;
use std::{collections::BTreeSet, sync::Arc};
mod analysis;
use ai_core::{
    ModelProvider, Stop, check,
    rules::{Action, CommitRules},
};
pub use analysis::{Analysis, AnalysisPhase, AnalysisProgress};
use anyhow::{Result, ensure};
use limits::CHUNK;
use regex::Regex;
mod excel;
pub use excel::WORKBOOK_BYTES;
mod input;
mod policy;
use policy::Policy;
pub use policy::validate_rules;

/// Apply the same exclusions to background evidence as to staged patches.
pub struct ContextPolicy {
    policy: Policy,
    // A deleted line or the old name can match a rule even when the current
    // file does not. Keep both paths out of subsequent background lookups.
    restricted: BTreeSet<String>,
}
impl ContextPolicy {
    pub fn permits(&self, path: &str, text: &str) -> bool {
        !self.restricted.contains(path)
            && !text.contains('\0')
            && matches!(self.policy.find([path, path], text).0, Action::Balance)
    }
}
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    Full,
    Partial,
    Summary,
    Listed,
    Pending,
    Skipped,
}
impl Coverage {
    pub const ALL: [Self; 6] = [
        Self::Full,
        Self::Partial,
        Self::Summary,
        Self::Listed,
        Self::Pending,
        Self::Skipped,
    ];
    pub fn label(self) -> &'static str {
        let t = i18n::ui();
        match self {
            Self::Full => t.ai_full,
            Self::Partial => t.ai_part,
            Self::Summary => t.ai_stats,
            Self::Pending => t.ai_pending_file,
            Self::Listed => t.ai_listed,
            Self::Skipped => t.ai_skip,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    pub path: String,
    pub coverage: Coverage,
    pub reason: String,
    pub rule: Option<usize>,
}
pub struct Summary {
    pub message: String,
    pub requests: usize,
    pub tokens: Option<u64>,
    pub report: Vec<Detail>,
}
struct File {
    parts: std::ops::Range<usize>,
    info: String,
}
pub struct Prepared {
    // Indexed pieces of screened input. Material are assembled on demand.
    pieces: Vec<String>,
    files: Vec<File>,
    capacity: Option<usize>,
    context: Arc<ContextPolicy>,
    pub report: Vec<Detail>,
}
impl Prepared {
    pub fn generate(self, model: &dyn ModelProvider, stop: &Stop<'_>) -> Result<Summary> {
        Analysis::new(self)?.run(model, stop, &mut |_| {})
    }
}
pub fn summarize(model: &dyn ModelProvider, patch: &[u8], stop: &Stop<'_>) -> Result<Summary> {
    prepare(patch, &CommitRules::default(), |_| None, stop)?.generate(model, stop)
}

fn source(path: &str) -> bool {
    matches!(
        path.rsplit('.').next(),
        Some(
            "cs" | "cpp"
                | "h"
                | "hpp"
                | "c"
                | "rs"
                | "go"
                | "java"
                | "kt"
                | "swift"
                | "ts"
                | "js"
                | "tsx"
                | "jsx"
                | "py"
                | "lua"
                | "proto"
                | "vue"
                | "xml"
                | "sql"
                | "rb"
                | "php"
                | "gd"
                | "shader"
                | "dart"
                | "sh"
                | "ps1"
        )
    )
}
#[derive(Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
enum Priority {
    Source,
    Workbook,
    Text,
    Compact,
    Metadata,
    Excluded,
}
struct Item<'a> {
    path: String,
    rule: Option<usize>,
    rank: Priority,
    text: Option<&'a str>,
    info: String,
    summary: String,
    reason: &'static str,
}
impl Item<'_> {
    fn detail(self, coverage: Coverage, reason: &str) -> Detail {
        let reason = match self.rule {
            Some(n) => format!("{} · {reason}", i18n::fmt!(ai_rule_match, n)),
            None => reason.into(),
        };
        Detail {
            path: self.path,
            coverage,
            reason,
            rule: self.rule,
        }
    }
}

fn classify<'a>(
    file: input::Change<'a>,
    policy: &Policy,
    read: &mut impl FnMut(&str) -> Option<Vec<u8>>,
) -> Item<'a> {
    let t = i18n::ui();
    let [a, b] = file.paths;
    let path = if a == b {
        b.into()
    } else {
        format!("{a} → {b}")
    };
    let mut item = Item {
        path,
        rule: None,
        rank: Priority::Excluded,
        text: None,
        info: String::new(),
        summary: String::new(),
        reason: t.ai_special,
    };
    if file.special || item.path.chars().any(char::is_control) {
        return item;
    }
    let raw = String::from_utf8_lossy(file.patch);
    let (action, rule) = policy.find(file.paths, &raw);
    item.rule = rule;
    if action == Action::Exclude {
        item.reason = if rule.is_some_and(|n| policy.is_content(n)) {
            t.ai_content_blocked
        } else {
            t.ai_path_blocked
        };
        return item;
    }
    let names = file.paths.map(str::to_lowercase);
    let kind = match file.kind {
        "A" => "added",
        "D" => "deleted",
        "R" => "renamed",
        "C" => "copied",
        _ => "modified",
    };
    item.info = format!("[{kind}] {}", item.path);
    item.rank = Priority::Metadata;
    if names.iter().any(|s| s.ends_with(".xlsx")) {
        item.rank = Priority::Workbook;
        if let Some(data) = excel::summary(file.ids, read, policy, action == Action::Stats) {
            item.reason = t.ai_excel_count;
            item.summary = data;
        } else {
            item.reason = t.ai_excel_error
        }
        return item;
    }
    let Ok(text) = std::str::from_utf8(file.patch) else {
        item.reason = t.ai_binary_path;
        return item;
    };
    if text.contains('\0')
        || text.lines().any(|l| {
            l.starts_with("Binary files ")
                || l == "GIT binary patch"
                || l == "+version https://git-lfs.github.com/spec/v1"
        })
        || names.iter().any(|s| {
            matches!(
                s.rsplit('.').next(),
                Some(
                    "xlsx"
                        | "xls"
                        | "xlsb"
                        | "xlsm"
                        | "ods"
                        | "png"
                        | "jpg"
                        | "jpeg"
                        | "gif"
                        | "mp3"
                        | "mp4"
                        | "wav"
                        | "ogg"
                        | "zip"
                        | "dll"
                        | "exe"
                        | "pdf"
                )
            )
        })
    {
        item.reason = t.ai_binary_path;
        return item;
    }
    let (mut add, mut del) = (0, 0);
    for line in changed_lines(text) {
        if line.starts_with('+') {
            add += 1
        } else if line.starts_with('-') {
            del += 1
        }
    }
    item.summary = format!("lines +{add} -{del}");
    item.reason = t.ai_line_count;
    if action != Action::Stats {
        item.text = Some(text);
        item.rank = if action == Action::Compact {
            Priority::Compact
        } else if source(&names[1]) {
            Priority::Source
        } else {
            Priority::Text
        };
    }
    item
}

// Metadata lines (--- and +++) precede the first hunk. A changed line
// within a hunk can legitimately start with the same characters.
fn changed_lines(text: &str) -> impl Iterator<Item = &str> {
    let has_hunks = text.contains("\n@@ ");
    text.split_inclusive('\n')
        .skip_while(move |s| has_hunks && !s.starts_with("@@ "))
        .filter(|s| s.starts_with(['+', '-']) || s.starts_with("@@ "))
}
fn definition(line: &str) -> bool {
    [
        "class ",
        "enum ",
        "interface ",
        "struct ",
        "public ",
        "private ",
        "fn ",
        "function ",
        "m_",
        "MonoBehaviour:",
        "GameObject:",
        "propertyPath:",
        "--- !u!",
    ]
    .iter()
    .any(|s| line.contains(s))
}

// Reserve space for declarations and component changes. Spend the rest on
// surrounding changes in source order, retaining the nearest hunk header.
fn excerpt(text: &str, limit: usize, compact: bool) -> String {
    let fits = |l: &str| l.len() <= limit.min(CHUNK / 2);
    let mut priority = changed_lines(text)
        .filter(|l| fits(l) && (l.starts_with("@@ ") || definition(l)))
        .map(str::len)
        .sum::<usize>();
    let mut result = String::new();
    let mut hunk = "";
    for line in changed_lines(text) {
        if !fits(line) {
            continue;
        }
        let header = line.starts_with("@@ ");
        let important = header || definition(line);
        if important {
            priority -= line.len();
        }
        if header {
            hunk = line;
            continue;
        }
        let left = limit - result.len();
        let size = hunk.len() + line.len();
        if size > left || (!important && size + priority > left) {
            continue;
        }
        if compact && !important && line.len() > 512 {
            continue;
        }
        result.push_str(hunk);
        hunk = "";
        result.push_str(line);
        if result.len() == limit {
            break;
        }
    }
    result
}

// Leave space for the catalog, references and the latest evidence.
const PIECE: usize = 41_000;
fn full_parts(
    mut text: &str,
    path: &str,
    limit: usize,
    full: bool,
) -> Result<Vec<String>, &'static str> {
    let t = i18n::ui();
    if text.len() > limit {
        return Err(t.ai_overflow);
    }
    let mut parts = Vec::new();
    let mut left = limit;
    while !text.is_empty() {
        let mut part = if parts.is_empty() {
            String::new()
        } else {
            format!("[continued] {path}\n")
        };
        let segment = if full { PIECE } else { PIECE.min(limit / 2) };
        let cap = segment.checked_sub(part.len()).ok_or(t.ai_overflow)?;
        let end = if text.len() <= cap {
            text.len()
        } else {
            let max = text.floor_char_boundary(cap);
            match text[..max].rfind('\n') {
                Some(n) => n + 1,
                None if full => max,
                None => return Err(t.ai_line_overflow),
            }
        };
        if end == 0 {
            return Err(t.ai_overflow);
        }
        part.push_str(&text[..end]);
        left = left.checked_sub(part.len()).ok_or(t.ai_overflow)?;
        parts.push(part);
        text = &text[end..];
    }
    Ok(parts)
}

#[derive(Default)]
struct Material {
    pieces: Vec<String>,
    full: bool,
}
impl Material {
    fn push(&mut self, parts: Vec<String>) -> bool {
        if !self.full && parts.len() > limits::SUMMARY_GROUPS {
            return false;
        }
        self.pieces.extend(parts);
        true
    }

    fn include(&mut self, item: Item<'_>, budget: usize) -> Detail {
        let t = i18n::ui();
        if item.info.is_empty() {
            let reason = item.reason;
            return item.detail(Coverage::Skipped, reason);
        }
        let compact = item.rank == Priority::Compact;
        let mut reason = t.ai_overflow;
        if let Some(text) = item.text {
            if !compact {
                reason = match full_parts(text, &item.path, budget, self.full) {
                    Ok(parts) => {
                        if self.push(parts) {
                            return item.detail(Coverage::Full, t.ai_all_diff);
                        }
                        t.ai_piece_overflow
                    }
                    Err(why) => why,
                };
            }
            let head = format!("[excerpt] {} {}\n", item.info, item.summary);
            // An excerpt that still spans too many segments would fall all the
            // way back to counts even when most of the code fits.
            let limit = if compact {
                budget.min(4096)
            } else {
                budget.min(PIECE * limits::SUMMARY_GROUPS)
            };
            // A chunk boundary may require repeating the path and hunk context.
            let overhead = (limit / PIECE) * 2 * (item.path.len() + 20);
            let cap = limit.saturating_sub(head.len() + 1 + overhead + 2 * (item.path.len() + 16));
            if cap > 0 {
                let lines = excerpt(text, cap, compact);
                if !lines.is_empty()
                    && let Ok(parts) =
                        full_parts(&format!("{head}{lines}\n"), &item.path, limit, self.full)
                    && self.push(parts)
                {
                    return item.detail(
                        Coverage::Partial,
                        if compact { t.ai_excerpt } else { reason },
                    );
                }
            }
        }
        let info = format!("[file] {}\n", item.info);
        let summary = format!("[summary] {} {}\n", item.info, item.summary);
        if !item.summary.is_empty()
            && summary.len() <= budget.min(CHUNK)
            && self.push(vec![summary])
        {
            let reason = if item.text.is_some() {
                format!(
                    "{} · {}",
                    if compact { t.ai_no_excerpt } else { reason },
                    item.reason
                )
            } else {
                item.reason.into()
            };
            return item.detail(Coverage::Summary, &reason);
        }
        if info.len() <= budget.min(CHUNK) && self.push(vec![info]) {
            let reason = if item.summary.is_empty() {
                item.reason.into()
            } else {
                format!("{} · {}", reason, t.ai_just_path)
            };
            return item.detail(Coverage::Summary, &reason);
        }
        item.detail(Coverage::Skipped, reason)
    }
}

struct Builder<'a> {
    context: ContextPolicy,
    settings: &'a CommitRules,
    // The local preview represents eligibility. Successful replies determine actual coverage.
    files: Vec<(Priority, Detail, File)>,
    out: Material,
}
impl<'a> Builder<'a> {
    fn new(settings: &'a CommitRules) -> Result<Self> {
        Ok(Self {
            context: ContextPolicy {
                policy: Policy::new(settings)?,
                restricted: BTreeSet::new(),
            },
            settings,
            files: vec![],
            out: Material {
                full: settings.full_analysis,
                ..Default::default()
            },
        })
    }
    fn add(
        &mut self,
        file: input::Change<'_>,
        read: &mut impl FnMut(&str) -> Option<Vec<u8>>,
    ) -> Result<()> {
        let full = self.settings.full_analysis;
        let paths = file.paths;
        let item = classify(file, &self.context.policy, read);
        if item.text.is_none() || item.rank == Priority::Compact {
            self.context.restricted.extend(paths.map(str::to_owned));
        }
        let required = full && item.text.is_some() && item.rank != Priority::Compact;
        let rank = item.rank;
        let start = self.out.pieces.len();
        let info = if item.text.is_some() {
            format!("{} {}", item.info, item.summary)
        } else {
            item.info.clone()
        };
        let budget = if full {
            usize::MAX
        } else {
            self.settings.capacity_kb * 1000
        };
        let detail = self.out.include(item, budget);
        ensure!(
            !required || detail.coverage == Coverage::Full,
            "{} · {}",
            detail.path,
            i18n::ui().ai_incomplete
        );
        let parts = start..self.out.pieces.len();
        self.files.push((rank, detail, File { parts, info }));
        Ok(())
    }
    fn finish(mut self) -> Prepared {
        self.files.sort_by_key(|(rank, _, _)| *rank);
        let (report, files) = self.files.into_iter().map(|(_, d, f)| (d, f)).unzip();
        Prepared {
            pieces: self.out.pieces,
            context: Arc::new(self.context),
            files,
            report,
            capacity: (!self.settings.full_analysis).then_some(self.settings.capacity_kb * 1000),
        }
    }
}

pub fn prepare_stream(
    input: impl std::io::BufRead,
    settings: &CommitRules,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
    stop: &Stop<'_>,
) -> Result<Prepared> {
    let mut builder = Builder::new(settings)?;
    input::stream(input, stop, |file| builder.add(file, &mut read))?;
    check(stop)?;
    Ok(builder.finish())
}
pub fn prepare(
    patch: &[u8],
    settings: &CommitRules,
    mut read: impl FnMut(&str) -> Option<Vec<u8>>,
    stop: &Stop<'_>,
) -> Result<Prepared> {
    let mut builder = Builder::new(settings)?;
    for file in input::changes(patch)? {
        check(stop)?;
        builder.add(file, &mut read)?;
    }
    check(stop)?;
    Ok(builder.finish())
}

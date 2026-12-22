//! Read only embedded, ordinary Open XML parts. Never evaluate formulas,
//! resolve external references, infer a header from row 1, or serialize cells.
use super::policy::Policy;
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read},
};
use zip::ZipArchive;

pub const WORKBOOK_BYTES: usize = 8 * 1024 * 1024;
type Address = (u16, u32);
#[derive(PartialEq)]
struct Cell {
    value: String,
    formula: Option<String>,
    text: bool,
}
#[derive(Default)]
struct Sheet {
    cells: BTreeMap<Address, Cell>,
    headers: BTreeMap<u16, String>,
}
type Book = BTreeMap<String, Sheet>;
struct Parts<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    remaining: usize,
}

impl Parts<'_> {
    fn read(&mut self, path: &str) -> Option<String> {
        let file = self.zip.by_name(path).ok()?;
        let n = usize::try_from(file.size()).ok()?;
        self.remaining = self.remaining.checked_sub(n)?;
        let mut xml = String::new();
        file.take(n as u64 + 1).read_to_string(&mut xml).ok()?;
        (xml.len() == n).then_some(xml)
    }
}
fn parse(xml: &str) -> Option<Document<'_>> {
    Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 500_000,
            ..Default::default()
        },
    )
    .ok()
}
fn tagged<'a, 'b>(root: Node<'a, 'b>, name: &'static str) -> impl Iterator<Item = Node<'a, 'b>> {
    root.descendants()
        .filter(move |n| n.tag_name().name() == name)
}
fn string(n: Node<'_, '_>) -> String {
    tagged(n, "t").filter_map(|t| t.text()).collect()
}
fn address(s: &str) -> Option<Address> {
    let mut col = 0u16;
    let mut row = 0u32;
    for b in s.bytes() {
        match b {
            b'$' => (),
            b'A'..=b'Z' if row == 0 => {
                col = col.checked_mul(26)?.checked_add((b - b'A' + 1) as u16)?
            }
            b'0'..=b'9' => row = row.checked_mul(10)?.checked_add((b - b'0') as u32)?,
            _ => return None,
        }
    }
    (col > 0 && col <= 16384 && row > 0 && row <= 1048576).then_some((col, row))
}
fn workbook(bytes: &[u8]) -> Option<Book> {
    if !bytes.starts_with(b"PK") || bytes.len() > WORKBOOK_BYTES {
        return None;
    }
    let mut parts = Parts {
        zip: ZipArchive::new(Cursor::new(bytes)).ok()?,
        remaining: 16 * 1024 * 1024,
    };
    if parts.zip.len() > 2048 {
        return None;
    }
    let index = parts.read("xl/workbook.xml")?;
    let rels = parts.read("xl/_rels/workbook.xml.rels")?;
    let links = parse(&rels)?;
    let mut shared = vec![];
    if parts.zip.index_for_name("xl/sharedStrings.xml").is_some() {
        let s = parts.read("xl/sharedStrings.xml")?;
        shared = tagged(parse(&s)?.root(), "si").map(string).collect();
    }
    let mut book = Book::new();
    let mut left = 200_000usize;
    let mut text_left = 16usize * 1024 * 1024;
    for sheet in tagged(parse(&index)?.root(), "sheet") {
        if book.len() >= 128 {
            return None;
        }
        let id = sheet.attributes().find(|a| a.name() == "id")?.value();
        let link = tagged(links.root(), "Relationship").find(|r| r.attribute("Id") == Some(id))?;
        let path = link.attribute("Target")?;
        let path = path.strip_prefix("/xl/").unwrap_or(path);
        if link.attribute("TargetMode") == Some("External")
            || !path.starts_with("worksheets/")
            || path.contains("..")
        {
            return None;
        }
        let s = parts.read(&format!("xl/{path}"))?;
        let doc = parse(&s)?;
        let mut tab = Sheet::default();
        for c in tagged(doc.root(), "c") {
            left = left.checked_sub(1)?;
            let addr = address(c.attribute("r")?)?;
            let ty = c.attribute("t").unwrap_or("n");
            let formula = c
                .children()
                .find(|n| n.has_tag_name("f"))
                .map(|n| n.text().unwrap_or("").to_owned());
            let raw = c
                .children()
                .find(|n| n.has_tag_name("v"))
                .and_then(|n| n.text())
                .unwrap_or("");
            let value = match ty {
                "s" => {
                    let item = shared.get(raw.parse::<usize>().ok()?)?;
                    text_left = text_left.checked_sub(item.len())?;
                    item.clone()
                }
                "inlineStr" => string(c),
                _ => raw.to_owned(),
            };
            if value.is_empty() && formula.is_none() {
                continue;
            }
            let cell = Cell {
                value,
                formula,
                text: matches!(ty, "s" | "inlineStr"),
            };
            if tab.cells.insert(addr, cell).is_some() {
                return None;
            }
        }
        // An explicit filter range designates its header row. A plain sheet
        // has no such guarantee, so it gets counts without field labels.
        if let Some(range) = doc
            .root_element()
            .children()
            .find(|n| n.has_tag_name("autoFilter"))
            .and_then(|n| n.attribute("ref"))
            && let Some((first, last)) = range.split_once(':')
            && let (Some((a, r)), Some((b, _))) = (address(first), address(last))
        {
            for col in a..=b {
                if let Some(c) = tab.cells.get(&(col, r))
                    && c.text
                    && c.formula.is_none()
                {
                    tab.headers.insert(col, c.value.clone());
                }
            }
        }
        if book.insert(sheet.attribute("name")?.into(), tab).is_some() {
            return None;
        }
    }
    (!book.is_empty()).then_some(book)
}

fn label(s: &str, policy: &Policy) -> bool {
    !s.is_empty()
        && s.chars().count() <= 64
        && s.chars().any(char::is_alphabetic)
        && s.chars()
            .all(|c| c.is_alphanumeric() || " _-()（）".contains(c))
        && !policy.blocked_name(s)
}

pub(super) fn summary(
    ids: [&str; 2],
    read: &mut impl FnMut(&str) -> Option<Vec<u8>>,
    policy: &Policy,
    counts_only: bool,
) -> Option<String> {
    let mut get = |id: &str| {
        if id.is_empty() {
            return None;
        }
        if id.bytes().all(|b| b == b'0') {
            Some(Book::new())
        } else {
            workbook(&read(id)?)
        }
    };
    let old = get(ids[0])?;
    let new = get(ids[1])?;
    let empty = Sheet::default();
    let mut lines = String::new();
    let mut total = 0;
    let names = old.keys().chain(new.keys()).collect::<BTreeSet<_>>();
    for name in names {
        let before = old.get(name).unwrap_or(&empty);
        let after = new.get(name).unwrap_or(&empty);
        let mut counts = BTreeMap::new();
        for (&addr, v) in &before.cells {
            if after.cells.get(&addr) != Some(v) {
                *counts.entry(addr.0).or_insert(0) += 1;
            }
        }
        for &addr in after.cells.keys() {
            if !before.cells.contains_key(&addr) {
                *counts.entry(addr.0).or_insert(0) += 1;
            }
        }
        let count: usize = counts.values().sum();
        total += count;
        if counts_only
            || lines.len() > 3800
            || (count == 0 && old.contains_key(name) && new.contains_key(name))
        {
            continue;
        }
        let sheet = if label(name, policy) {
            name.as_str()
        } else {
            "?"
        };
        let kind = if !old.contains_key(name) {
            "added"
        } else if !new.contains_key(name) {
            "deleted"
        } else {
            "changed"
        };
        lines.push_str(&format!("\nsheet {sheet} ({kind}), changed cells={count}"));
        for (col, n) in counts {
            if lines.len() > 3800 {
                break;
            }
            if let Some(field) = after.headers.get(&col).or_else(|| before.headers.get(&col))
                && label(field, policy)
            {
                lines.push_str(&format!(", {field}={n}"));
            }
        }
    }
    Some(format!(
        "xlsx changed cells={total} (selected counts){lines}"
    ))
}

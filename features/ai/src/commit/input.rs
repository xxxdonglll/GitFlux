//! --raw -z --no-abbrev --patch keeps names (including spaces and Unicode),
//! modes, object identities and diff text in the same Git snapshot.
use super::*;
use anyhow::Context;

pub(super) struct Change<'a> {
    pub paths: [&'a str; 2],
    pub ids: [&'a str; 2],
    pub kind: &'a str,
    pub special: bool,
    pub patch: &'a [u8],
}

fn sections(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = vec![];
    let mut pos = 0;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        if line.starts_with(b"diff --git ") {
            at.push(pos)
        }
        pos += line.len();
    }
    at.push(bytes.len());
    (1..at.len()).map(move |i| &bytes[at[i - 1]..at[i]])
}

pub(super) fn changes(data: &[u8]) -> Result<Vec<Change<'_>>> {
    let bad = i18n::ui().ai_diff_invalid;
    if data.is_empty() {
        return Ok(vec![]);
    }
    if data.starts_with(b"diff --git ") {
        // Plain unified patches for non-repository callers.
        return sections(data)
            .map(|patch| {
                let line = patch.split(|&b| b == b'\n').next().context(bad)?;
                let (a, b) = std::str::from_utf8(line)?
                    .strip_prefix("diff --git a/")
                    .and_then(|s| s.split_once(" b/"))
                    .context(bad)?;
                let special = patch
                    .split(|&b| b == b'\n')
                    .take_while(|l| !l.starts_with(b"@@"))
                    .any(|l| {
                        [
                            b"index ".as_slice(),
                            b"new file mode ",
                            b"deleted file mode ",
                            b"old mode ",
                            b"new mode ",
                        ]
                        .iter()
                        .any(|m| l.starts_with(m))
                            && (l.ends_with(b" 120000") || l.ends_with(b" 160000"))
                    });
                Ok(Change {
                    paths: [a, b],
                    ids: ["", ""],
                    kind: "M",
                    special,
                    patch,
                })
            })
            .collect();
    }
    let split = data.windows(2).position(|s| s == b"\0\0").context(bad)?;
    let mut result = records(&data[..split])?;
    let mut patches = sections(&data[split + 2..]);
    for file in &mut result {
        file.patch = patches.next().context(bad)?;
        if file.kind == "T" {
            patches.next().context(bad)?;
        }
    }
    ensure!(patches.next().is_none(), bad);
    Ok(result)
}

fn records(data: &[u8]) -> Result<Vec<Change<'_>>> {
    let bad = i18n::ui().ai_diff_invalid;
    let mut raw = data.split(|&b| b == 0);
    let mut result = Vec::new();
    while let Some(header) = raw.next() {
        let fields: Vec<_> = std::str::from_utf8(header)?
            .strip_prefix(':')
            .context(bad)?
            .split_ascii_whitespace()
            .collect();
        let [old, new, a, b, status] = fields[..] else {
            anyhow::bail!(bad)
        };
        let kind = status.get(..1).context(bad)?;
        let path = std::str::from_utf8(raw.next().context(bad)?).context(bad)?;
        let other = if matches!(kind, "R" | "C") {
            std::str::from_utf8(raw.next().context(bad)?).context(bad)?
        } else {
            path
        };
        let special = !matches!(kind, "M" | "A" | "D" | "R" | "C")
            || [old, new]
                .iter()
                .any(|m| !matches!(*m, "000000" | "100644" | "100755"));
        result.push(Change {
            paths: [path, other],
            ids: [a, b],
            kind,
            special,
            patch: &[],
        });
    }
    Ok(result)
}

/// Git writes all raw records first, then an empty field and a patch per
/// record. Buffer a complete file for exclusion checks, never the entire diff.
pub(super) fn stream(
    mut input: impl std::io::BufRead,
    stop: &Stop<'_>,
    mut visit: impl FnMut(Change<'_>) -> Result<()>,
) -> Result<()> {
    let bad = i18n::ui().ai_diff_invalid;
    let mut raw = Vec::new();
    loop {
        check(stop)?;
        let n = input.read_until(0, &mut raw)?;
        if raw.is_empty() {
            return Ok(());
        }
        ensure!(n > 0 && raw.last() == Some(&0), bad);
        if raw.ends_with(b"\0\0") {
            break;
        }
    }
    let files = records(&raw[..raw.len() - 2])?;
    let mut line = Vec::new();
    let mut patch = Vec::new();
    input.read_until(b'\n', &mut line)?;
    for mut file in files {
        check(stop)?;
        // A type change produces a deletion and an addition.
        for _ in 0..if file.kind == "T" { 2 } else { 1 } {
            ensure!(line.starts_with(b"diff --git "), bad);
            patch.clear();
            loop {
                patch.extend_from_slice(&line);
                line.clear();
                if input.read_until(b'\n', &mut line)? == 0 || line.starts_with(b"diff --git ") {
                    break;
                }
                check(stop)?;
            }
        }
        file.patch = &patch;
        visit(file)?;
    }
    ensure!(line.is_empty(), bad);
    Ok(())
}

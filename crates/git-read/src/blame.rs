use super::MB;
use anyhow::{Context, Result, ensure};
use git_cli::{Cancel, Git};
use git_model::BlameLine;
use std::{collections::HashMap, sync::Arc};

pub fn blame(g: &Git, id: &str, path: &str, c: &Cancel) -> Result<Vec<BlameLine>> {
    ensure!(
        id == "HEAD" || (matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())),
        i18n::ui().invalid_commit_id
    );
    ensure!(
        !path.is_empty() && !path.contains('\0'),
        i18n::ui().invalid_file_path
    );
    let bytes = g.query(
        &["blame", "--porcelain", "--no-textconv", id, "--", path],
        c,
        12 * MB,
    )?;
    ensure!(
        !bytes.contains(&0),
        i18n::ui().blame_unavailable_for_binary_files
    );
    let text = std::str::from_utf8(&bytes).context(i18n::ui().blame_requires_utf_8)?;
    let mut rows = Vec::new();
    let mut commits = HashMap::new();
    let mut lines = text.lines();
    while let Some(header) = lines.next() {
        ensure!(rows.len() < 100_000, i18n::ui().blame_line_limit);
        let mut fields = header.split_whitespace();
        let oid = fields.next().context(i18n::ui().missing_commit_id)?;
        let original_line = fields
            .next()
            .context(i18n::ui().missing_original_line_number)?
            .parse()?;
        ensure!(
            matches!(oid.len(), 40 | 64) && oid.bytes().all(|c| c.is_ascii_hexdigit()),
            i18n::ui().invalid_blame_format
        );
        let mut author = "";
        let mut summary = "";
        let mut filename = None;
        let code = loop {
            let line = lines.next().context(i18n::ui().missing_source_line)?;
            if let Some(content) = line.strip_prefix('\t') {
                break content;
            }
            if let Some(value) = line.strip_prefix("author ") {
                author = value
            }
            if let Some(value) = line.strip_prefix("filename ")
                && !value.starts_with('"')
            {
                filename = Some(value)
            }
            if let Some(value) = line.strip_prefix("summary ") {
                summary = value
            }
        };
        let (hash, author, subject, origin) = commits.entry(oid).or_insert_with(|| {
            (
                Arc::from(oid),
                Arc::from(author),
                Arc::from(summary),
                Arc::<str>::from(filename.unwrap_or(path)),
            )
        });
        if let Some(name) = filename
            && origin.as_ref() != name
        {
            *origin = Arc::from(name)
        }
        rows.push(BlameLine {
            oid: Arc::clone(hash),
            author: Arc::clone(author),
            summary: Arc::clone(subject),
            original_line,
            original_path: Arc::clone(origin),
            text: code.to_owned(),
        });
    }
    Ok(rows)
}

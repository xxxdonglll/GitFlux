use super::MB;
use anyhow::{Context, Result, ensure};
use git_cli::{Cancel, Git};
use git_model::BlameLine;
use std::{collections::HashMap, sync::Arc};

pub fn blame(g: &Git, id: &str, path: &str, c: &Cancel) -> Result<Vec<BlameLine>> {
    ensure!(
        id == "HEAD" || (matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit())),
        "无效的提交编号"
    );
    ensure!(!path.is_empty() && !path.contains('\0'), "无效的文件路径");
    let bytes = g.query(
        &["blame", "--porcelain", "--no-textconv", id, "--", path],
        c,
        12 * MB,
    )?;
    ensure!(!bytes.contains(&0), "二进制文件不支持按行审阅");
    let text = std::str::from_utf8(&bytes).context("按行审阅只支持 UTF-8 文本")?;
    let mut rows = Vec::new();
    let mut commits = HashMap::new();
    let mut lines = text.lines();
    while let Some(header) = lines.next() {
        ensure!(rows.len() < 100_000, "文件超过 10 万行，请使用外部工具");
        let mut fields = header.split_whitespace();
        let oid = fields.next().context("缺少提交编号")?;
        let original_line = fields.next().context("缺少原始行号")?.parse()?;
        ensure!(
            matches!(oid.len(), 40 | 64) && oid.bytes().all(|c| c.is_ascii_hexdigit()),
            "审阅格式无效"
        );
        let mut author = "";
        let mut summary = "";
        let mut filename = None;
        let code = loop {
            let line = lines.next().context("缺少源代码行")?;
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

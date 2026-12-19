//! Build a partial patch against the index. Keep context bytes (including CR) intact.
use anyhow::{Context, Result, ensure};
use git_model::{Change, Line};
use std::borrow::Cow;

/// Use only the current index path for -R on renames. Git must not reverse the
/// rename or chmod when undoing a subset of the text.
pub(super) fn content_patch<'a>(source: &'a str, file: &Change) -> Result<Cow<'a, str>> {
    let boundary = source.find("\n@@ ").context("缺少文本差异")? + 1;
    let header = &source[..boundary];
    ensure!(
        file.supports_content()
            && git_model::regular_patch_header(header)
            && !source[boundary..].contains("\ndiff --git "),
        "请选择单个普通文本文件"
    );
    let renamed = header.lines().any(|l| l.starts_with("rename to "));
    ensure!(
        renamed == file.old_path.is_some(),
        "重命名信息已改变，请刷新"
    );
    if !renamed && !header.lines().any(|l| l.starts_with("old mode ")) {
        return Ok(Cow::Borrowed(source));
    }
    ensure!(
        !file.path.chars().any(char::is_control) && !file.path.contains(['\\', '"']),
        "特殊路径请按整个文件操作"
    );
    let name = &file.path;
    Ok(Cow::Owned(format!(
        "diff --git \"a/{name}\" \"b/{name}\"\n--- \"a/{name}\"\n+++ \"b/{name}\"\n{}",
        &source[boundary..]
    )))
}
use std::fmt::Write;

struct Row<'a> {
    text: &'a str,
    old: Option<usize>,
    new: Option<usize>,
    no_eol: bool,
}
impl Row<'_> {
    fn matches(&self, point: Line) -> bool {
        match point {
            Line::Old(n) => self.old == Some(n),
            Line::New(n) => self.new == Some(n),
        }
    }
}
fn first(text: &str) -> Result<usize> {
    Ok(text
        .get(1..)
        .context("区块格式错误")?
        .split(',')
        .next()
        .unwrap_or("")
        .parse()?)
}

pub(super) fn line_patch(source: &str, start: Line, end: Line, reverse: bool) -> Result<String> {
    // Reuse whole-hunk checks, including unsupported file modes.
    super::hunk_patch(source, &[0])?;
    let boundary = source.find("\n@@ ").context("缺少差异区块")? + 1;
    let mut out = source[..boundary].to_owned();
    let mut rows: Vec<Row<'_>> = Vec::new();
    let mut hunks = Vec::new();
    let (mut old, mut new) = (0, 0);
    for text in source[boundary..].split_inclusive('\n') {
        if text.starts_with("@@ ") {
            let mut words = text.split_whitespace().skip(1);
            old = first(words.next().context("缺少原始行号")?)?;
            new = first(words.next().context("缺少新行号")?)?;
            hunks.push((rows.len(), old, new));
            continue;
        }
        let sign = text.as_bytes()[0];
        if sign == b'\\' {
            ensure!(
                text.trim_end() == r"\ No newline at end of file"
                    && hunks.last().is_some_and(|(from, _, _)| *from < rows.len()),
                "无法识别末行标记"
            );
            let row = rows.last_mut().context("末行标记缺少对应行")?;
            ensure!(!row.no_eol, "重复的末行标记");
            row.no_eol = true;
            continue;
        }
        ensure!(matches!(sign, b' ' | b'-' | b'+'), "不支持该补丁格式");
        let row = Row {
            text,
            old: (sign != b'+').then_some(old),
            new: (sign != b'-').then_some(new),
            no_eol: false,
        };
        old += usize::from(row.old.is_some());
        new += usize::from(row.new.is_some());
        rows.push(row);
    }
    let locate = |point| {
        rows.iter()
            .position(|row| row.matches(point))
            .context("选中的行不在当前差异中")
    };
    let (a, b) = (locate(start)?, locate(end)?);
    let span = a.min(b)..=a.max(b);
    let cross = std::mem::discriminant(&start) != std::mem::discriminant(&end);
    let mut delta = 0isize;
    let mut changed = false;
    hunks.push((rows.len(), 0, 0));
    for chunk in hunks.windows(2) {
        let (from, old_start, new_start) = chunk[0];
        let mut body = String::new();
        let (mut left, mut right) = (0usize, 0usize);
        let mut edited = false;
        let (mut old_end, mut new_end) = (false, false);
        for (offset, row) in rows[from..chunk[1].0].iter().enumerate() {
            let sign = row.text.as_bytes()[0];
            let on_side = match start {
                Line::Old(_) => row.old.is_some(),
                Line::New(_) => row.new.is_some(),
            };
            let previous = (left, right);
            if sign == b' ' {
                body.push_str(row.text);
                left += 1;
                right += 1;
            } else if span.contains(&(from + offset)) && (cross || on_side) {
                body.push_str(row.text);
                edited = true;
                left += usize::from(sign == b'-');
                right += usize::from(sign == b'+');
            } else if (sign == b'+') == reverse {
                // An unselected deletion still exists in the index. For -R, the converse holds.
                body.push(' ');
                body.push_str(&row.text[1..]);
                left += 1;
                right += 1;
            } else {
                continue;
            }
            ensure!(
                !(old_end && left != previous.0 || new_end && right != previous.1),
                "末行没有换行符，替换时请同时选择新增和删除两侧"
            );
            if row.no_eol {
                body.push_str("\\ No newline at end of file\n");
                old_end |= left != previous.0;
                new_end |= right != previous.1;
            }
        }
        if !edited {
            continue;
        }
        changed = true;
        let base = if reverse {
            new_start.saturating_sub(usize::from(right > 0))
        } else {
            old_start.saturating_sub(usize::from(left > 0))
        };
        let adjusted = base.checked_add_signed(delta).context("区块偏移错误")?;
        let (l, r) = if reverse {
            (adjusted, base)
        } else {
            (base, adjusted)
        };
        writeln!(
            out,
            "@@ -{},{left} +{},{right} @@",
            l + usize::from(left > 0),
            r + usize::from(right > 0)
        )?;
        out.push_str(&body);
        let change = right as isize - left as isize;
        delta += if reverse { -change } else { change };
    }
    ensure!(changed, "请选择包含新增或删除内容的行");
    Ok(out)
}

use super::*;
// A type check alone misses percentage/fraction and seconds/millisecond conversions.
pub(super) fn scale(a: &str, b: &str) -> bool {
    static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[0-9]+(?:\.[0-9]+)?").unwrap());
    let nums = |s: &str| {
        NUM.find_iter(s)
            .filter_map(|v| v.as_str().parse::<f64>().ok())
            .collect::<Vec<_>>()
    };
    nums(a).into_iter().zip(nums(b)).any(|(x, y)| {
        let ratio = x.max(y) / x.min(y);
        (ratio - 100.0).abs() < 1e-7 || (ratio - 1000.0).abs() < 1e-7
    })
}
pub(super) fn conversion(p: &[Part<'_>], a: &[Answer]) -> bool {
    a.iter().any(|ans| {
        p.get(ans.id.wrapping_sub(1)).is_some_and(|part| {
            ans.text.as_str().is_some_and(|new| {
                [part.block.left, part.block.right]
                    .iter()
                    .any(|s| scale(s, new))
            })
        })
    })
}
pub(super) fn detail(s: &str) -> String {
    if sensitive(s) {
        return String::new();
    }
    s.chars().filter(|c| !c.is_control()).take(160).collect()
}
pub(super) fn candidate(path: &str, s: &str) -> Result<()> {
    ensure!(
        !sensitive(s) && !s.lines().any(|l| marker(l.trim_start()).is_some()),
        i18n::fmt!(forbidden_merge_result, path)
    );
    if path.to_ascii_lowercase().ends_with(".json") {
        ensure!(
            serde_json::from_str::<serde_json::Value>(s.trim_start_matches('\u{feff}')).is_ok(),
            i18n::fmt!(invalid_json, path)
        );
    }
    let mut imports = std::collections::HashSet::new();
    for l in s
        .lines()
        .filter(|l| l.starts_with("using ") || l.starts_with("import ") || l.starts_with("use "))
    {
        if l.ends_with(';') && !l.contains(['{', '}']) {
            ensure!(imports.insert(l), i18n::fmt!(duplicate_imports, path))
        }
    }
    Ok(())
}
pub(super) fn risky(p: &[Part<'_>], answers: &[Answer]) -> bool {
    static UNITS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(milliseconds?|seconds\b|timeout|percent(age)?|\bms\b|\bratio\b|百分|毫秒|秒钟|[*/]\s*1000?\b)").unwrap()
    });
    p.iter().any(|v| {
        let b = &v.block;
        [b.left, b.right, b.before]
            .iter()
            .any(|s| UNITS.is_match(s))
    }) || answers
        .iter()
        .any(|a| a.text.as_str().is_some_and(|s| UNITS.is_match(s)))
}
pub(super) fn mentions(s: &str, symbol: &str) -> bool {
    s.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|v| v == symbol)
}
pub(super) fn edit(e: &Edit, src: &str, evidence: &[Related]) -> Result<()> {
    ensure!(
        (3..=128).contains(&e.symbol.len())
            && !matches!(
                e.symbol.as_str(),
                "let"
                    | "int"
                    | "var"
                    | "return"
                    | "pub"
                    | "void"
                    | "true"
                    | "false"
                    | "public"
                    | "private"
                    | "class"
                    | "static"
                    | "self"
                    | "this"
            )
            && mentions(src, &e.symbol)
            && mentions(&e.old, &e.symbol)
            && !e.old.trim().is_empty()
            && !e.new.trim().is_empty()
            && e.old != e.new
            && e.old.len() <= 4096
            && e.new.len() <= 4096
            && !sensitive(&e.new)
            && !e.new.contains('\r')
            && !e.old.contains('\r')
            && evidence
                .iter()
                .any(|r| r.file == e.file && r.editable && r.text.contains(&e.old)),
        i18n::ui().unverified_related_fix
    );
    Ok(())
}

//! Preview and execution render the exact same single line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IgnoreRule {
    Exact,
    Directory(String),
    Extension,
    Pattern(String),
}

fn escape(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        if matches!(c, '?' | '*' | '[' | ']' | ' ') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl IgnoreRule {
    pub fn line(&self, path: &str) -> Result<String, &'static str> {
        if path.chars().any(char::is_control)
            || path.contains(['\\', ':'])
            || path.eq_ignore_ascii_case(".gitignore")
            || path
                .split('/')
                .any(|p| matches!(p, "" | "." | "..") || p.eq_ignore_ascii_case(".git"))
        {
            return Err("请选择仓库中的普通未跟踪文件");
        }
        let name = path.rsplit('/').next().unwrap_or_default();
        match self {
            Self::Exact => Ok(format!("/{}", escape(path))),
            Self::Directory(dir) => {
                if !path.strip_prefix(dir).is_some_and(|p| p.starts_with('/')) {
                    return Err("请选择文件所在的目录");
                }
                Ok(format!("/{}/", escape(dir)))
            }
            Self::Extension => {
                let ext = std::path::Path::new(name)
                    .extension()
                    .and_then(|v| v.to_str())
                    .filter(|e| !e.is_empty())
                    .ok_or("文件没有扩展名")?;
                Ok(format!("*.{}", escape(ext)))
            }
            Self::Pattern(p) => {
                if p.len() > 255
                    || p.trim() != p
                    || p.starts_with(['#', '!'])
                    || p.contains(['/', '\\', '[', ']'])
                    || p.chars().any(char::is_control)
                    || !p.contains(['*', '?'])
                    || !p.chars().any(|c| !matches!(c, '*' | '?'))
                {
                    return Err(
                        "请输入包含固定文字与 * 或 ? 的文件名规则，例如 debug-*.log。不能包含路径或否定规则",
                    );
                }
                if !matches_name(p.as_bytes(), name.as_bytes()) {
                    return Err("规则未匹配所选文件，请检查大小写与通配符");
                }
                Ok(p.clone())
            }
        }
    }
}

// Git's filename wildcards operate on bytes. Only '*' and '?' are exposed.
fn matches_name(pattern: &[u8], name: &[u8]) -> bool {
    let mut valid = vec![false; name.len() + 1];
    valid[0] = true;
    for &p in pattern {
        if p == b'*' {
            for i in 1..=name.len() {
                valid[i] |= valid[i - 1];
            }
        } else {
            for i in (1..=name.len()).rev() {
                valid[i] = valid[i - 1] && (p == b'?' || p == name[i - 1]);
            }
            valid[0] = false;
        }
    }
    valid[name.len()]
}
#[test]
fn ignore_patterns_are_bounded_and_match_the_selected_name() {
    let file = "out [a]/build-12.log";
    assert_eq!(
        IgnoreRule::Directory("out [a]".into()).line(file).unwrap(),
        r"/out\ \[a\]/"
    );
    assert!(IgnoreRule::Directory("out".into()).line(file).is_err());
    assert!(IgnoreRule::Extension.line(".env").is_err());
    for pat in [
        "*",
        "??",
        "!*.log",
        "#*.log",
        "*.txt",
        "*/*.log",
        "*\nother",
        "build-?.log",
    ] {
        assert!(IgnoreRule::Pattern(pat.into()).line(file).is_err(), "{pat}");
    }
    assert_eq!(
        IgnoreRule::Pattern("build-??.*".into()).line(file).unwrap(),
        "build-??.*"
    );
}

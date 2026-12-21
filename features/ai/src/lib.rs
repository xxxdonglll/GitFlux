//! Provider-neutral AI use cases. No repository access, file I/O or commands.
use ai_core::{ModelProvider, Request, Stop, check};
use anyhow::{Result, ensure};
use regex::Regex;
use serde::Deserialize;
use std::sync::LazyLock;
mod conflict;
mod limits;
use limits::CHUNK;
#[cfg(test)]
mod tests;
pub use conflict::*;

static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?ix)
(?:-----BEGIN[^\n]*PRIVATE\sKEY|authorization\s*:|bearer\s+\S+|://[^\s/]+:[^\s/]+@|
(?:api[-_]?key|secret|password|passwd|access[-_]?token|private[-_]?key|token|client[-_]?secret|connectionstring|aws_access_key_id)["']?\s*[:=]|
(?:eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{8,})|
(?:sk-|gh[pousr]_|github_pat_|AKIA|xox[baprs]-)[a-z0-9_-]{8,}|
(?:^|[/\\\s])(?:\.env(?:\b|_)|\.npmrc|\.netrc|\.git-credentials|\.pypirc|id_rsa|id_ed25519|credentials\b|secrets?\b|appsettings\.|\.aws/|\.ssh/)|
\.(?:p12|pem|pfx|key|keystore|kdbx|jks)\b)"#).unwrap()
});
pub fn sensitive(text: &str) -> bool {
    text.contains('\0') || SENSITIVE.is_match(text)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    title: String,
    body: String,
}
fn describe(model: &dyn ModelProvider, input: &str, stop: &Stop<'_>) -> Result<String> {
    check(stop)?;
    let response = model.generate(
        Request {
            instruction: i18n::output_language().catalog().ai_output_draft,
            data: input,
        },
        stop,
    )?;
    check(stop)?;
    let Draft { title, body } = serde_json::from_str(&response.json)
        .map_err(|_| anyhow::anyhow!(i18n::ui().invalid_ai_response))?;
    let title = title.trim();
    let body = body.trim();
    ensure!(
        !title.is_empty()
            && title.chars().count() <= limits::TITLE_CHARS
            && !title.contains(char::is_control)
            && body.len() <= limits::BODY
            && !body.contains('\0')
            && !sensitive(title)
            && !sensitive(body),
        i18n::ui().invalid_ai_response
    );
    Ok(if body.is_empty() {
        title.into()
    } else {
        format!("{title}\n\n{body}")
    })
}
pub struct Summary {
    pub message: String,
    pub omitted: Vec<String>,
}

pub fn summarize(model: &dyn ModelProvider, patch: &[u8], stop: &Stop<'_>) -> Result<Summary> {
    let mut omitted = vec![];
    let mut segments = Vec::new();
    let mut bytes = 0;
    for file in files(patch) {
        let mut lines = file.split(|&b| b == b'\n');
        let label = String::from_utf8_lossy(lines.next().unwrap_or_default())
            .trim_start_matches("diff --git ")
            .chars()
            .take(180)
            .collect::<String>();
        let Some(text) = std::str::from_utf8(file).ok().filter(|s| {
            !sensitive(s)
                && !s.contains("Binary files ")
                && !s.contains("GIT binary patch")
                && !s.contains("Subproject commit ")
                && !s.contains(" 120000")
                && !s.contains(" 160000")
                && s.lines().all(|l| l.len() < CHUNK)
                && bytes + s.len() <= limits::PATCH
        }) else {
            omitted.push(label);
            continue;
        };
        let mut part = String::new();
        for line in text.split_inclusive('\n') {
            if part.len() + line.len() > CHUNK && !part.is_empty() {
                segments.push(part);
                part = format!(
                    "{} {label}\n",
                    i18n::output_language().catalog().ai_output_file
                );
            }
            part.push_str(line)
        }
        if !part.is_empty() {
            bytes += text.len();
            segments.push(part)
        } else {
            omitted.push(label)
        }
    }
    let mut groups = Vec::new();
    let mut buf = String::new();
    for part in segments {
        if buf.len() + part.len() > CHUNK && !buf.is_empty() {
            groups.push(std::mem::take(&mut buf));
        }
        buf.push_str(&part);
    }
    if !buf.is_empty() {
        groups.push(buf)
    }
    ensure!(
        !groups.is_empty(),
        i18n::fmt!(
            no_safe_diff,
            omitted.len(),
            omitted
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("、")
        )
    );
    ensure!(
        groups.len() <= limits::SUMMARY_GROUPS,
        i18n::ui().diff_request_limit
    );
    let mut summaries = Vec::new();
    for group in groups {
        summaries.push(describe(model, &group, stop)?)
    }
    let message = if summaries.len() == 1 {
        summaries.pop().unwrap()
    } else {
        describe(model, &serde_json::to_string(&summaries)?, stop)?
    };
    Ok(Summary { message, omitted })
}
fn files(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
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

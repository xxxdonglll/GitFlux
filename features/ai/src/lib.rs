//! Provider-neutral AI use cases. No repository access, file I/O or commands.
use ai_core::{ModelProvider, Request, Stop, check};
use anyhow::{Result, ensure};
use regex::Regex;
use serde::Deserialize;
use std::sync::LazyLock;
mod commit;
mod conflict;
mod limits;
pub use commit::*;
#[cfg(test)]
use limits::CHUNK;
#[cfg(test)]
mod tests;
pub use conflict::*;

static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?ix)
(?:-----BEGIN[^\n]*PRIVATE\sKEY|authorization\s*:|bearer\s+\S+|://[^\s/]+:[^\s/]+@|
(?:api[-_]?key|secret|password|passwd|access[-_]?token|private[-_]?key|client[-_]?secret|connectionstring|aws_access_key_id)["']?\s*[:=]|
(?:eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{8,})|
(?:sk-|gh[pousr]_|github_pat_|AKIA|xox[baprs]-)[a-z0-9_-]{8,}|
(?:^|[/\\\s])(?:\.env(?:\b|_)|\.npmrc|\.netrc|\.git-credentials|\.pypirc|id_rsa|id_ed25519|credentials\b|secrets?\b|appsettings\.|\.aws/|\.ssh/)|
\.(?:p12|pem|pfx|key|keystore|kdbx|jks)\b)"#).unwrap()
});
// A typed cancellation parameter isn't an authentication token. Only exempt
// ordinary code expressions, never quoted literals or other assignments.
static TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)token["']?\s*(?::|=(?:[^=>]|$))"#).unwrap());
static CANCELLATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\bCancellationToken\s+\w*token\s*=\s*",
        r"(?:default\b|new\s+CancellationToken\b|[\w.]+\.Token\b|CancellationToken\.None\b)"
    ))
    .unwrap()
});
pub fn sensitive(text: &str) -> bool {
    text.contains('\0')
        || SENSITIVE.is_match(text)
        || (TOKEN.is_match(text) && TOKEN.is_match(&CANCELLATION.replace_all(text, "")))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    title: String,
    body: String,
}
fn render_draft(Draft { title, body }: Draft) -> Result<String> {
    let title = title.trim();
    let body = body.trim();
    ensure!(
        !title.is_empty()
            && title.chars().count() <= limits::TITLE_CHARS
            && !title.contains(char::is_control)
            && body.len() <= limits::BODY
            && !body.contains('\0'),
        i18n::ui().invalid_ai_response
    );
    Ok(if body.is_empty() {
        title.into()
    } else {
        format!("{title}\n\n{body}")
    })
}

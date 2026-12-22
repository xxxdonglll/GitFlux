//! Only the adapter can request a credential. A model never receives Git handles.
pub mod limits;
pub mod rules;

/// Independent local digests let an interrupted preview report the first
/// changed input without storing paths, message contents or Git objects.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConflictStamp {
    pub head: Vec<u8>,
    pub operation: Vec<u8>,
    pub index: Vec<u8>,
    pub files: Vec<u8>,
}
impl ConflictStamp {
    pub fn verify(&self, current: &Self) -> Result<()> {
        let t = i18n::ui();
        ensure!(self.head == current.head, t.agent_changed_head);
        ensure!(self.index == current.index, t.agent_changed_index);
        ensure!(self.operation == current.operation, t.agent_changed_message);
        ensure!(self.files == current.files, t.agent_changed_files);
        Ok(())
    }
}

/// Maximum scope of extra evidence for all local repositories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RepoAccess {
    #[default]
    Git,
    Workspace,
    All,
}
use anyhow::{Result, ensure};
use zeroize::Zeroizing;

pub struct Secret(Zeroizing<String>);
impl Secret {
    pub fn new(raw: String) -> Result<Self> {
        let raw = Zeroizing::new(raw);
        ensure!(
            (8..=512).contains(&raw.len()) && raw.bytes().all(|c| c.is_ascii_graphic()),
            i18n::ui().enter_a_valid_api_key_without_whitespace
        );
        Ok(Self(raw))
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Authorization {
    ApiKey,
    Subscription,
}
pub struct Connection<'a> {
    pub service: &'a str,
    pub model: &'a str,
    pub credential: &'a str,
    pub authorization: Authorization,
}
pub trait AuthProvider: Send + Sync {
    fn authorize(&self, c: &Connection<'_>) -> Result<Secret>;
}
/// Each adapter declares its own model IDs, ordered native levels and default.
/// An ID is also the wire value. Aliases are handled only by the originating adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub efforts: Vec<&'static str>,
    pub default_effort: &'static str,
}
impl ModelInfo {
    pub fn selected_effort(
        &self,
        previous_model: &str,
        selected: Option<&str>,
    ) -> Option<&'static str> {
        let id = if previous_model != self.id {
            self.default_effort
        } else {
            selected.unwrap_or(self.default_effort)
        };
        self.efforts.iter().copied().find(|&v| v == id)
    }
}

pub struct Access {
    pub models: Vec<ModelInfo>,
    pub remaining: Option<u64>,
}
impl Access {
    pub fn check_selection(&self, model: &str, effort: &str) -> Result<()> {
        let Some(info) = self.models.iter().find(|m| m.id == model) else {
            anyhow::bail!(i18n::fmt!(model_not_listed, model));
        };
        ensure!(
            info.efforts.contains(&effort),
            i18n::ui().incompatible_effort
        );
        Ok(())
    }
}
pub trait EntitlementProvider {
    fn access(&self, stop: &Stop<'_>) -> Result<Access>;
}
pub type Stop<'a> = dyn Fn() -> bool + Sync + 'a;
pub fn check(stop: &Stop<'_>) -> Result<()> {
    ensure!(!stop(), i18n::ui().ai_task_stopped);
    Ok(())
}
pub struct Request<'a> {
    pub instruction: &'a str,
    pub data: &'a str,
}
pub struct Response {
    pub json: String,
    pub tokens: Option<u64>,
}
pub trait ModelProvider: Send + Sync {
    /// Conservative serialized input allowance, separate from the output token budget.
    fn conflict_input_bytes(&self) -> usize {
        96 * 1024
    }
    fn generate(&self, req: Request<'_>, stop: &Stop<'_>) -> Result<Response>;
    /// Signal the start of a streamed response, without exposing incomplete
    /// JSON, unverified edits or private reasoning to the application.
    fn generate_observed(
        &self,
        req: Request<'_>,
        stop: &Stop<'_>,
        _receiving: &dyn Fn(),
    ) -> Result<Response> {
        self.generate(req, stop)
    }
}

/// Only generation callers opt into retries. Never include response bodies.
#[derive(Debug)]
pub struct TemporaryFailure {
    pub delay: std::time::Duration,
    message: String,
}
impl std::fmt::Display for TemporaryFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for TemporaryFailure {}
impl TemporaryFailure {
    pub fn error(message: impl ToString, seconds: Option<u64>) -> anyhow::Error {
        Self {
            message: message.to_string(),
            delay: std::time::Duration::from_secs(seconds.unwrap_or(2)),
        }
        .into()
    }
    pub fn retry_after(value: &str) -> Option<u64> {
        let value = value.trim();
        if let Ok(n) = value.parse() {
            return Some(n);
        }
        let when = httpdate::parse_http_date(value).ok()?;
        let wait = when
            .duration_since(std::time::SystemTime::now())
            .unwrap_or_default();
        Some(wait.as_secs() + u64::from(wait.subsec_nanos() != 0))
    }
}

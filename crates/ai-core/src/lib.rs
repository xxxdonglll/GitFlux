//! Only the adapter can request a credential. A model never receives Git handles.
use anyhow::{Result, ensure};
use zeroize::Zeroizing;

pub struct Secret(Zeroizing<String>);
impl Secret {
    pub fn new(raw: String) -> Result<Self> {
        let raw = Zeroizing::new(raw);
        ensure!(
            (8..=512).contains(&raw.len()) && raw.bytes().all(|c| c.is_ascii_graphic()),
            "请输入有效的 API Key，不能包含空格或换行"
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
            anyhow::bail!("连接成功，但当前账号未列出所选模型 {model}");
        };
        ensure!(
            info.efforts.contains(&effort),
            "所选模型不支持当前思考强度，请重新选择"
        );
        Ok(())
    }
}
pub trait EntitlementProvider {
    fn access(&self, stop: &Stop<'_>) -> Result<Access>;
}
pub type Stop<'a> = dyn Fn() -> bool + Sync + 'a;
pub fn check(stop: &Stop<'_>) -> Result<()> {
    ensure!(!stop(), "AI 任务已停止");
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
}

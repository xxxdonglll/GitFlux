//! Sign in with ChatGPT for local open-source applications. No API keys,
//! shared Codex state, general-purpose tools or access to the worktree.
use ai_core::{Access, EntitlementProvider, ModelProvider, Request, Response, Stop, check};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

mod auth;
mod browser;
mod http;
mod models;
mod stream;
use http::{Http, run};

pub use auth::{Account, accounts, login, logout};
pub const DEFAULT: &str = "default";
const INVALID: &str = "ChatGPT 响应无效或不完整，未应用结果";
const LOGIN: &str = "请在设置 → AI 中重新登录 ChatGPT";
const NO_PLAN: &str = "尚未授权使用 ChatGPT 套餐，请在设置中重新授权";
const API: &str = "https://api.openai.com/v1";

pub struct ChatGpt {
    dir: PathBuf,
    account: String,
    session: String,
    choice: platform::ModelChoice,
    http: Http,
}

impl ChatGpt {
    pub fn connect(account: &str, choice: platform::ModelChoice, stop: &Stop<'_>) -> Result<Self> {
        let dir = platform::user_data_dir().context(LOGIN)?;
        let session = auth::session(&dir, account, stop)?;
        Ok(Self {
            dir,
            account: account.into(),
            session,
            choice,
            http: Http::new()?,
        })
    }
    fn call<T>(&self, stop: &Stop<'_>, work: impl FnOnce(String) -> Result<T>) -> Result<T> {
        check(stop)?;
        let token = auth::access_token(&self.dir, &self.account, &self.session, &self.http, stop)?;
        check(stop)?;
        work(token)
    }
    fn validate_session(&self, stop: &Stop<'_>) -> Result<()> {
        check(stop)?;
        ensure!(
            auth::session(&self.dir, &self.account, stop)? == self.session,
            "ChatGPT 登录已变更，已丢弃结果"
        );
        Ok(())
    }
}
impl EntitlementProvider for ChatGpt {
    fn access(&self, stop: &Stop<'_>) -> Result<Access> {
        let models = self.call(stop, |token| {
            self.http.json(
                self.http
                    .client
                    .get(self.http.endpoint(&format!("{API}/models")))
                    .bearer_auth(token),
                stop,
            )
        })?;
        self.validate_session(stop)?;
        models::parse(&models)
    }
}

fn payload(choice: &platform::ModelChoice, req: Request<'_>) -> Result<Value> {
    ensure!(
        models::valid_id(&choice.model),
        "请在设置 → AI 中选择 ChatGPT 模型"
    );
    let mut v = json!({
        "model":choice.model,
        "instructions":req.instruction,
        "input":[{"role":"user","content":req.data}],
        "stream":true,"store":false
    });
    if choice.effort != DEFAULT {
        let effort = models::effort(&choice.effort).context("请重新选择 ChatGPT 思考强度")?;
        v["reasoning"] = json!({"effort":effort});
    }
    Ok(v)
}
impl ModelProvider for ChatGpt {
    fn conflict_input_bytes(&self) -> usize {
        96 * 1024
    }
    fn generate(&self, req: Request<'_>, stop: &Stop<'_>) -> Result<Response> {
        let data = payload(&self.choice, req)?;
        let answer = self.call(stop, |token| {
            run(stop, async {
                let builder = self
                    .http
                    .client
                    .post(self.http.endpoint(&format!("{API}/responses")))
                    .timeout(Duration::from_secs(240))
                    .bearer_auth(token)
                    .json(&data);
                let mut res = http::send(builder).await?;
                let mut stream = stream::Stream::default();
                while let Some(chunk) = res.chunk().await.map_err(http::network)? {
                    check(stop)?;
                    stream.feed(&chunk)?;
                    if stream.complete() {
                        break;
                    }
                }
                stream.finish()
            })
        })?;
        self.validate_session(stop)?;
        Ok(answer)
    }
}

fn failure(status: u16, v: &Value) -> anyhow::Error {
    let code = v
        .pointer("/response/error/code")
        .or_else(|| v.pointer("/error/code"))
        .or_else(|| v.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let text = match code {
        "subscription_sharing_usage_limit_exceeded" => "ChatGPT 额度不足",
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            "暂时无法检查 ChatGPT 套餐，请稍后再试"
        }
        "subscription_sharing_user_not_eligible" => "当前账号或工作区暂不支持使用 ChatGPT 套餐",
        "subscription_sharing_unsupported_capability" => {
            "当前模型或思考强度不可用，请在 AI 设置中重新选择"
        }
        "chatpass_v2_scope_not_authorized" | "chatpass_v2_invalid_authorization_context" => NO_PLAN,
        "subscription_sharing_invalid_user" => LOGIN,
        _ => match status {
            401 => LOGIN,
            403 => "ChatGPT 拒绝访问，请检查账号、工作区或地区限制",
            429 => "ChatGPT 请求过于频繁，请稍后再试",
            500..=599 => "ChatGPT 服务暂时不可用，请稍后再试",
            400 => "ChatGPT 不支持此请求，请检查模型和思考强度",
            _ => INVALID,
        },
    };
    anyhow::anyhow!(text)
}
#[cfg(test)]
mod tests;

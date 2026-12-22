//! Sign in with ChatGPT for local open-source applications. No API keys,
//! shared Codex state, general-purpose tools or access to the worktree.
use ai_core::{Access, EntitlementProvider, ModelProvider, Request, Response, Stop, check};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

mod auth;
mod browser;
mod config;
mod http;
mod models;
mod stream;
use http::{Http, run};

pub use auth::{Account, accounts, login, logout};
pub const DEFAULT: &str = "default";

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
        let dir = platform::user_data_dir().context(i18n::ui().sign_in_again_under_settings_ai)?;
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
            i18n::ui().chatgpt_sign_in_changed_result_discarded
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
        i18n::ui().select_a_chatgpt_model_in_settings
    );
    let mut v = json!({
        "model":choice.model,
        "instructions":req.instruction,
        "input":[{"role":"user","content":req.data}],
        "stream":true,"store":false
    });
    if choice.effort != DEFAULT {
        let effort =
            models::effort(&choice.effort).context(i18n::ui().reselect_chatgpt_reasoning_effort)?;
        v["reasoning"] = json!({"effort":effort});
    }
    Ok(v)
}
impl ModelProvider for ChatGpt {
    fn conflict_input_bytes(&self) -> usize {
        96 * 1024
    }
    fn generate(&self, req: Request<'_>, stop: &Stop<'_>) -> Result<Response> {
        self.generate_observed(req, stop, &|| {})
    }
    fn generate_observed(
        &self,
        req: Request<'_>,
        stop: &Stop<'_>,
        receiving: &dyn Fn(),
    ) -> Result<Response> {
        let data = payload(&self.choice, req)?;
        let answer = self.call(stop, |token| {
            run(stop, async {
                let builder = self
                    .http
                    .client
                    .post(self.http.endpoint(&format!("{API}/responses")))
                    .timeout(config::GENERATION_TIMEOUT)
                    .bearer_auth(token)
                    .json(&data);
                let mut res = http::send(builder).await?;
                let mut stream = stream::Stream::default();
                let mut reported = false;
                while let Some(chunk) = res.chunk().await.map_err(http::network)? {
                    check(stop)?;
                    stream.feed(&chunk)?;
                    if !reported && stream.receiving() {
                        receiving();
                        reported = true;
                    }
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
    failure_with_delay(status, v, None)
}
fn failure_with_delay(status: u16, v: &Value, delay: Option<u64>) -> anyhow::Error {
    use ai_core::TemporaryFailure;
    let code = v
        .pointer("/response/error/code")
        .or_else(|| v.pointer("/error/code"))
        .or_else(|| v.get("code"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let text = match code {
        "rate_limit_exceeded" => {
            return TemporaryFailure::error(
                i18n::ui().chatgpt_rate_limit_reached_retry_later,
                delay,
            );
        }
        "server_error" => {
            return TemporaryFailure::error(i18n::ui().chatgpt_unavailable_retry_later, delay);
        }
        "insufficient_quota"
        | "billing_hard_limit_reached"
        | "subscription_sharing_usage_limit_exceeded" => i18n::ui().chatgpt_quota_exhausted,
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            i18n::ui().cannot_check_chatgpt_plan_retry_later
        }
        "subscription_sharing_user_not_eligible" => {
            i18n::ui().chatgpt_plan_unavailable_for_this_account
        }
        "subscription_sharing_unsupported_capability" => i18n::ui().reselect_model_effort,
        "chatpass_v2_scope_not_authorized" | "chatpass_v2_invalid_authorization_context" => {
            i18n::ui().plan_access_missing
        }
        "subscription_sharing_invalid_user" => i18n::ui().sign_in_again_under_settings_ai,
        _ => match status {
            401 => i18n::ui().sign_in_again_under_settings_ai,
            403 => i18n::ui().chatgpt_access_denied,
            429 => {
                return TemporaryFailure::error(
                    i18n::ui().chatgpt_rate_limit_reached_retry_later,
                    delay,
                );
            }
            408 | 500..=599 => {
                return TemporaryFailure::error(i18n::ui().chatgpt_unavailable_retry_later, delay);
            }
            400 => i18n::ui().unsupported_chatgpt_request,
            _ => i18n::ui().invalid_chatgpt_response,
        },
    };
    anyhow::anyhow!(text)
}
#[cfg(test)]
mod tests;

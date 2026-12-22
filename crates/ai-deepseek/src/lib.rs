//! Fixed-origin adapter. Never expose request bodies, headers or provider errors.
use ai_core::*;
use anyhow::{Context, Result, bail, ensure};
use reqwest::{Client, redirect::Policy};
use serde_json::Value;
use std::time::Duration;
mod profile;
pub use profile::Profile;

pub struct DeepSeek {
    key: Secret,
    profile: Profile,
}

fn validate_status(status: u16, retry: Option<u64>) -> Result<()> {
    match status {
        200 => Ok(()),
        401 | 403 => bail!(i18n::ui().deepseek_auth_failed),
        402 => bail!(i18n::ui().insufficient_deepseek_balance),
        429 => Err(TemporaryFailure::error(
            match retry {
                Some(n) => i18n::fmt!(deepseek_rate_limit_retry_in_seconds, n),
                None => i18n::ui().deepseek_rate_limit_retry_later.to_string(),
            },
            retry,
        )),
        408 | 500..=599 => Err(TemporaryFailure::error(
            i18n::ui().deepseek_unavailable_retry_later,
            retry,
        )),
        _ => bail!(i18n::fmt!(deepseek_request_failed_http, status)),
    }
}
impl DeepSeek {
    pub fn new(key: Secret, profile: Profile) -> Self {
        Self { key, profile }
    }
    pub fn connect(auth: &dyn AuthProvider, profile: Profile) -> Result<Self> {
        Ok(Self::new(auth.authorize(&profile.connection())?, profile))
    }
    fn request(&self, request: Option<Request<'_>>, stop: &Stop<'_>) -> Result<Value> {
        check(stop)?;
        let timeout = if request.is_none() {
            15
        } else {
            self.profile.timeout_secs()
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context(i18n::ui().cannot_start_ai_task)?;
        let result = rt.block_on(async {
            let work = async {
                let client = Client::builder()
                    .https_only(true)
                    .redirect(Policy::none())
                    .connect_timeout(ai_core::limits::CONNECT_TIMEOUT)
                    .timeout(Duration::from_secs(timeout))
                    .retry(reqwest::retry::never())
                    .build()
                    .map_err(|_| anyhow::anyhow!(i18n::ui().deepseek_network_error))?;
                let builder = if let Some(req) = request {
                    client
                        .post("https://api.deepseek.com/chat/completions")
                        .json(&self.profile.payload(req))
                } else {
                    client.get("https://api.deepseek.com/models")
                };
                check(stop)?;
                let mut res = builder
                    .bearer_auth(self.key.expose())
                    .send()
                    .await
                    .map_err(request_error)?;
                let delay = res
                    .headers()
                    .get("retry-after")
                    .and_then(|h| TemporaryFailure::retry_after(h.to_str().ok()?));
                validate_status(res.status().as_u16(), delay)?;
                let mut buf = Vec::new();
                while let Some(chunk) = res.chunk().await.map_err(request_error)? {
                    ensure!(
                        buf.len() + chunk.len() <= ai_core::limits::RESPONSE_BYTES,
                        i18n::ui().invalid_deepseek_response
                    );
                    buf.extend_from_slice(&chunk);
                }
                serde_json::from_slice(&buf)
                    .map_err(|_| anyhow::anyhow!(i18n::ui().invalid_deepseek_response))
            };
            let mut task = std::pin::pin!(work);
            loop {
                check(stop)?;
                if let Ok(out) = tokio::time::timeout(Duration::from_millis(80), &mut task).await {
                    break out;
                }
            }
        });
        rt.shutdown_background();
        check(stop)?;
        result
    }
}
impl EntitlementProvider for DeepSeek {
    fn access(&self, stop: &Stop<'_>) -> Result<Access> {
        let response = self.request(None, stop)?;
        Profile::parse_access(&response)
    }
}
fn request_error(e: reqwest::Error) -> anyhow::Error {
    if e.is_timeout() {
        TemporaryFailure::error(i18n::ui().deepseek_timed_out_retry_or_reduce, None)
    } else if e.is_connect() || e.is_body() || e.is_request() || e.is_decode() {
        TemporaryFailure::error(i18n::ui().deepseek_network_error, None)
    } else {
        anyhow::anyhow!(i18n::ui().deepseek_network_error)
    }
}
fn parse(v: &Value) -> Result<Response> {
    let choices = v["choices"]
        .as_array()
        .context(i18n::ui().invalid_deepseek_response)?;
    if choices.len() == 1 && choices[0]["finish_reason"] == "length" {
        bail!(i18n::ui().deepseek_truncated)
    }
    ensure!(
        choices.len() == 1
            && choices[0]["finish_reason"] == "stop"
            && choices[0]["message"]["tool_calls"].is_null(),
        i18n::ui().invalid_deepseek_response
    );
    let json = choices[0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context(i18n::ui().invalid_deepseek_response)?
        .to_string();
    Ok(Response {
        json,
        tokens: v["usage"]["total_tokens"].as_u64(),
    })
}
impl ModelProvider for DeepSeek {
    fn conflict_input_bytes(&self) -> usize {
        128 * 1024
    }
    fn generate(&self, req: Request<'_>, stop: &Stop<'_>) -> Result<Response> {
        parse(&self.request(Some(req), stop)?)
    }
}
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn rejects_invalid_and_truncated() {
        for reason in ["length", "tool_calls", "content_filter"] {
            assert!(
                parse(&json!({"choices":[{"finish_reason":reason,"message":{"content":"{}"}}]}))
                    .is_err()
            );
        }
        for code in [301, 401, 402, 429, 500] {
            assert!(validate_status(code, None).is_err());
        }
        assert!(
            validate_status(429, Some(36))
                .unwrap_err()
                .to_string()
                .contains("36")
        );
        assert!(
            parse(&json!({"choices":[{"finish_reason":"stop","message":{"content":" "}}]}))
                .is_err()
        );
    }
    #[test]
    fn cancelled_before_network() {
        struct Unavailable;
        impl AuthProvider for Unavailable {
            fn authorize(&self, _: &Connection<'_>) -> Result<Secret> {
                bail!("凭据服务不可用")
            }
        }
        assert_eq!(
            DeepSeek::connect(&Unavailable, Profile::default())
                .err()
                .unwrap()
                .to_string(),
            "凭据服务不可用"
        );
        assert!(
            DeepSeek::new(Secret::new("synthetic".into()).unwrap(), Profile::default())
                .access(&|| true)
                .is_err()
        );
    }
}

#[test]
fn retry_only_transient_deepseek_statuses() {
    for status in [408, 429, 502] {
        let e = validate_status(status, Some(3)).unwrap_err();
        assert_eq!(
            e.downcast_ref::<TemporaryFailure>().unwrap().delay,
            Duration::from_secs(3)
        );
    }
    for status in [400, 401, 402, 403] {
        assert!(
            !validate_status(status, None)
                .unwrap_err()
                .is::<TemporaryFailure>()
        );
    }
}

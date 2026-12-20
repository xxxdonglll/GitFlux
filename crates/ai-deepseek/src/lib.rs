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
const INVALID: &str = "DeepSeek 返回内容无效或不完整，已丢弃";
const NETWORK: &str = "无法连接 DeepSeek，请检查网络或代理";
fn validate_status(status: u16, retry: Option<u64>) -> Result<()> {
    match status {
        200 => Ok(()),
        401 | 403 => bail!("DeepSeek 授权失败，请检查 API Key"),
        402 => bail!("DeepSeek 余额不足，请检查账户余额"),
        429 => match retry {
            Some(n) => bail!("DeepSeek 请求受限，请在 {n} 秒后重试"),
            None => bail!("DeepSeek 请求受限，请稍后再试"),
        },
        500..=599 => bail!("DeepSeek 服务暂时不可用，请稍后再试"),
        _ => bail!("DeepSeek 请求失败（HTTP {status}）"),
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
            .context("无法启动 AI 任务")?;
        let result = rt.block_on(async {
            let work = async {
                let client = Client::builder()
                    .https_only(true)
                    .redirect(Policy::none())
                    .connect_timeout(Duration::from_secs(10))
                    .timeout(Duration::from_secs(timeout))
                    .retry(reqwest::retry::never())
                    .build()
                    .map_err(|_| anyhow::anyhow!(NETWORK))?;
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
                    .and_then(|h| h.to_str().ok()?.parse().ok());
                validate_status(res.status().as_u16(), delay)?;
                let mut buf = Vec::new();
                while let Some(chunk) = res.chunk().await.map_err(request_error)? {
                    ensure!(buf.len() + chunk.len() <= 1024 * 1024, "{INVALID}");
                    buf.extend_from_slice(&chunk);
                }
                serde_json::from_slice(&buf).map_err(|_| anyhow::anyhow!(INVALID))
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
        anyhow::anyhow!("DeepSeek 请求超时，请稍后重试或降低思考强度")
    } else {
        anyhow::anyhow!(NETWORK)
    }
}
fn parse(v: &Value) -> Result<Response> {
    let choices = v["choices"].as_array().context(INVALID)?;
    if choices.len() == 1 && choices[0]["finish_reason"] == "length" {
        bail!("DeepSeek 输出被截断，未应用结果。请降低思考强度或缩小输入范围")
    }
    ensure!(
        choices.len() == 1
            && choices[0]["finish_reason"] == "stop"
            && choices[0]["message"]["tool_calls"].is_null(),
        "{INVALID}"
    );
    let json = choices[0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context(INVALID)?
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

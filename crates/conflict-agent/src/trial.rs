//! Trial diagnostics never forward agent output, credentials or server messages.
use super::{Mode, Program, Session, Stop, check, protocol, reply_object};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    fmt, io,
    path::Path,
    sync::{Arc, Mutex},
};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrialStage {
    #[default]
    Login,
    Launch,
    Handshake,
    Account,
    Request,
    Validate,
    Finish,
}
impl TrialStage {
    pub fn label(self) -> &'static str {
        let t = i18n::ui();
        match self {
            Self::Login => t.agent_trial_login,
            Self::Launch => t.agent_trial_launch,
            Self::Handshake => t.agent_trial_init,
            Self::Account => t.agent_trial_account,
            Self::Request => t.agent_trial_model,
            Self::Validate => t.agent_trial_check,
            Self::Finish => t.agent_trial_finish,
        }
    }
}

#[derive(Clone, Default)]
pub struct TrialProgress(Arc<Mutex<TrialStage>>);
impl TrialProgress {
    pub fn stage(&self) -> TrialStage {
        *self.0.lock().unwrap()
    }
    pub(super) fn set(&self, stage: TrialStage) {
        *self.0.lock().unwrap() = stage;
    }
}

impl Program {
    pub fn trial(&self, stop: &Stop<'_>) -> Result<String> {
        self.trial_with_progress(stop, &TrialProgress::default())
    }
    pub fn trial_with_progress(&self, stop: &Stop<'_>, progress: &TrialProgress) -> Result<String> {
        progress.set(TrialStage::Login);
        let account = self.credentials(stop)?.identity()?;
        progress.set(TrialStage::Launch);
        let mut s = Session::start_at(self, Mode::Model(&account), None, stop, Some(progress))?;
        let workspace = s.workspace();
        let result = trial_request(&mut s.rpc, &workspace, stop, progress);
        // Always clean up, without hiding a more useful error from the request.
        let saved = s.save_auth();
        let closed = s.close();
        let model = result?;
        progress.set(TrialStage::Finish);
        closed?;
        saved?;
        check(stop)?;
        ensure!(
            self.credentials(stop)?.identity()? == account && self.unchanged(stop)?,
            i18n::ui().agent_stale
        );
        Ok(model)
    }
}

const TRIAL: &str = "Reply with exactly {\"gitflux\":\"ok\"}. Do not use any tools.";
pub(super) fn trial_request(
    rpc: &mut protocol::Rpc,
    workspace: &Path,
    stop: &Stop<'_>,
    progress: &TrialProgress,
) -> Result<String> {
    progress.set(TrialStage::Request);
    let model = Mutex::new(i18n::ui().agent_default.to_string());
    let answer = rpc.generate(workspace, TRIAL, stop, &|| {}, &|m| {
        *model.lock().unwrap() = m;
        Ok(())
    })?;
    progress.set(TrialStage::Validate);
    ensure!(
        reply_object(&answer)? == serde_json::json!({"gitflux":"ok"}),
        i18n::ui().agent_protocol
    );
    Ok(model.into_inner().unwrap())
}

#[derive(Debug)]
pub struct TrialFailure {
    pub reason: &'static str,
    pub detail: String,
}

impl TrialFailure {
    pub fn diagnose(stage: TrialStage, err: &anyhow::Error) -> Self {
        let t = i18n::ui();
        if let Some(rejected) = err.downcast_ref::<Rejection>() {
            return Self {
                reason: rejected.reason,
                detail: rejected.detail.clone(),
            };
        }
        let mut detail = t.agent_trial_unreported.to_owned();
        let os = err.downcast_ref::<io::Error>();
        if let Some(code) = os.and_then(io::Error::raw_os_error) {
            detail = format!("OS · {code}");
        }
        // Only replay known application messages. OS errors and other contexts
        // can contain sensitive paths or tokens.
        let known = [
            t.agent_home_blocked,
            t.agent_runtime_missing,
            t.agent_acp_incompatible,
            t.agent_native_required,
            t.agent_key_missing,
            t.agent_dsh_auth,
            t.agent_no_auth,
            t.agent_account_models,
            t.agent_invalid,
            t.agent_incompatible,
            t.agent_path_missing,
            t.agent_untrusted,
            t.agent_denied,
            t.agent_isolation,
        ];
        let message = err.to_string();
        let reason = if let Some(&safe) = known.iter().find(|&&s| s == message) {
            safe
        } else if message == t.agent_account_changed || message == t.agent_stale {
            t.agent_trial_changed
        } else if message == t.agent_timeout {
            t.agent_trial_timeout
        } else if err.is::<protocol::Disconnected>() {
            t.agent_trial_disconnected
        } else if os.is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied) {
            t.agent_trial_denied
        } else if os.is_some_and(|e| e.kind() == io::ErrorKind::TimedOut) {
            t.agent_trial_timeout
        } else if message == t.agent_protocol {
            if stage == TrialStage::Validate {
                t.agent_trial_invalid
            } else {
                t.agent_protocol
            }
        } else if message == t.agent_native_launch {
            t.agent_native_launch
        } else {
            match stage {
                TrialStage::Login => t.agent_trial_unavailable,
                TrialStage::Validate => t.agent_trial_invalid,
                _ => t.agent_trial_unknown,
            }
        };
        Self { reason, detail }
    }
}

#[derive(Debug)]
struct Rejection {
    reason: &'static str,
    detail: String,
}
impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.reason, self.detail)
    }
}
impl std::error::Error for Rejection {}

// Only method names from the client, numeric error codes and known protocol
// constants may appear in details. Never echo the agent's free-form text.
pub(super) fn rejection(method: &'static str, error: &Value, stop: Option<&str>) -> anyhow::Error {
    let t = i18n::ui();
    let code = error["code"].as_i64();
    let status = error["statusCode"]
        .as_i64()
        .or_else(|| error["httpStatusCode"].as_i64())
        .or_else(|| error["data"]["httpStatusCode"].as_i64())
        .or_else(|| error["data"]["statusCode"].as_i64())
        .or_else(|| error["status"].as_i64())
        .or_else(|| error["codexErrorInfo"]["httpConnectionFailed"]["httpStatusCode"].as_i64())
        .or(code)
        .filter(|n| (400..600).contains(n));
    let message = error.to_string().to_ascii_lowercase();
    let has = |patterns: &[&str]| patterns.iter().any(|s| message.contains(s));
    let end = match stop {
        Some(
            s @ ("interrupted" | "failed" | "cancelled" | "canceled" | "refusal" | "max_tokens"
            | "max_turn_requests" | "end_turn" | "completed"),
        ) => Some(s),
        _ => None,
    };
    let reason = if status == Some(402)
        || has(&[
            "insufficient_quota",
            "insufficient balance",
            "insufficient_balance",
            "payment required",
            "quota exceeded",
            "quota_exceeded",
            "exceeded your current quota",
            "usage_limit_reached",
            "usagelimitexceeded",
            "http 402",
            "余额不足",
            "额度不足",
        ]) {
        t.agent_trial_quota
    } else if status == Some(401)
        || has(&[
            "account_sign_in_required",
            "unauthorized",
            "not authenticated",
            "not logged in",
            "authentication failed",
            "invalid api key",
            "invalid_api_key",
            "invalid credentials",
            "token expired",
            "token_expired",
            "invalid_token",
            "http 401",
            "登录已过期",
            "未登录",
        ])
    {
        t.agent_trial_auth
    } else if status == Some(403) || has(&["forbidden", "http 403"]) {
        t.agent_trial_permission
    } else if status == Some(429)
        || has(&[
            "rate_limit",
            "rate limit",
            "too many requests",
            "http 429",
            "请求过于频繁",
        ])
    {
        t.agent_trial_rate
    } else if matches!(status, Some(408 | 504))
        || has(&["timed out", "timeout", "http 504", "超时"])
    {
        t.agent_trial_timeout
    } else if has(&[
        "invalid model",
        "unknown model",
        "model_not_found",
        "model not found",
        "unsupported model",
    ]) {
        t.agent_trial_model_missing
    } else if code == Some(-32601)
        || has(&[
            "client_upgrade_required",
            "unsupported protocol",
            "method not found",
        ])
    {
        t.agent_trial_version
    } else if has(&["eacces", "eperm", "access is denied"]) {
        t.agent_trial_denied
    } else if has(&["permission denied"]) {
        t.agent_trial_permission
    } else if matches!(code, Some(-32600 | -32602 | -32700))
        || has(&["invalid params", "invalid request"])
    {
        t.agent_protocol
    } else if status.is_some_and(|s| (500..600).contains(&s))
        || has(&[
            "service unavailable",
            "bad gateway",
            "overloaded",
            "http 500",
            "http 502",
            "http 503",
        ])
    {
        t.agent_trial_busy
    } else if has(&[
        "network",
        "connection",
        "failed to connect",
        "fetch failed",
        "proxy",
        "tls",
        "econnrefused",
        "econnreset",
        "enotfound",
        "网络连接",
    ]) {
        t.agent_trial_network
    } else {
        match end {
            Some("max_tokens" | "max_turn_requests") => t.agent_trial_limit,
            Some("refusal") => t.agent_trial_refused,
            Some("interrupted" | "cancelled" | "canceled") => t.agent_trial_stopped,
            _ => t.agent_trial_unknown,
        }
    };
    let mut detail = method.to_owned();
    // Report only fixed diagnostic terms, never the rest of an error string.
    if let Some(tag) = [
        "unauthorized",
        "insufficient_quota",
        "invalid_api_key",
        "account_sign_in_required",
        "client_upgrade_required",
        "rate_limit",
        "model_not_found",
        "econnrefused",
        "econnreset",
        "enotfound",
        "eacces",
        "eperm",
    ]
    .into_iter()
    .find(|tag| message.contains(tag))
    {
        detail.push_str(" · ");
        detail.push_str(tag);
    }
    if let Some(n) = code {
        detail.push_str(&format!(" · {n}"));
    }
    if let Some(s) = status.filter(|s| Some(*s) != code) {
        detail.push_str(&format!(" · HTTP {s}"));
    }
    if let Some(end) = end {
        detail.push_str(&format!(" · {end}"));
    }
    anyhow::Error::new(Rejection { reason, detail })
}

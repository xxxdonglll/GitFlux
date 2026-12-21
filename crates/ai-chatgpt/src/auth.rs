//! Public client, authorization code with PKCE. Keep the registration even
//! after sign-out, but never retain tokens outside the encrypted user vault.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use platform::subscription::Vault;
use reqwest::Url;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
    signature,
};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::{Zeroize, Zeroizing};

const ISSUER: &str = "https://auth.openai.com";
const TOKEN: &str = "https://auth.openai.com/api/accounts/oauth/token";
const AUTHORIZE: &str = "https://auth.openai.com/api/accounts/authorize";
const SCOPE: &str = "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";

#[derive(Serialize, Deserialize, Default)]
struct Store {
    host: String,
    accounts: Vec<Registration>,
}
#[derive(Serialize, Deserialize)]
struct Registration {
    client: String,
    subject: String,
    email: String,
    id: String,
    credentials: Option<Credentials>,
    welcomed: bool,
}
#[derive(Serialize, Deserialize)]
struct Credentials {
    session: String,
    access: String,
    refresh: String,
    identity: String,
    scope: String,
    expires: u64,
    earliest: u64,
}
impl Drop for Credentials {
    fn drop(&mut self) {
        self.access.zeroize();
        self.refresh.zeroize();
        self.identity.zeroize();
    }
}
impl Credentials {
    fn enabled(&self) -> bool {
        self.scope
            .split_ascii_whitespace()
            .any(|s| s == "chatgpt.tokens.use.direct")
    }
    fn from_response(v: &Value, prior: Option<&Self>) -> Result<Self> {
        let text = |k: &str| v[k].as_str().filter(|s| !s.is_empty());
        ensure!(
            text("token_type").is_some_and(|s| s.eq_ignore_ascii_case("bearer")),
            i18n::ui().chatgpt_credentials_missing
        );
        let ttl = v["expires_in"]
            .as_u64()
            .filter(|t| *t > 0)
            .context(i18n::ui().chatgpt_credentials_missing)?;
        Ok(Self {
            session: match prior {
                Some(old) => old.session.clone(),
                None => random()?,
            },
            access: text("access_token")
                .context(i18n::ui().chatgpt_credentials_missing)?
                .into(),
            refresh: text("refresh_token")
                .context(i18n::ui().chatgpt_credentials_missing)?
                .into(),
            identity: text("id_token")
                .or_else(|| prior.map(|c| c.identity.as_str()))
                .context(i18n::ui().chatgpt_credentials_missing)?
                .into(),
            scope: text("scope")
                .or_else(|| prior.map(|c| c.scope.as_str()))
                .unwrap_or_default()
                .into(),
            expires: now()?
                .checked_add(ttl)
                .context(i18n::ui().chatgpt_credentials_missing)?,
            earliest: v["earliest_refresh_at"].as_u64().unwrap_or_default(),
        })
    }
}
#[derive(Clone)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub signed_in: bool,
    pub enabled: bool,
}
impl Registration {
    fn info(&self) -> Account {
        Account {
            id: self.id.clone(),
            label: format!(
                "{} · {}",
                self.email,
                self.id.chars().take(6).collect::<String>()
            ),
            signed_in: self.credentials.is_some(),
            enabled: self.credentials.as_ref().is_some_and(Credentials::enabled),
        }
    }
}
fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
fn random_bytes<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!(i18n::ui().cannot_generate_login_nonce))?;
    Ok(bytes)
}
fn random() -> Result<String> {
    Ok(B64.encode(random_bytes::<32>()?))
}
fn host_id() -> Result<String> {
    let mut b = random_bytes::<16>()?;
    b[6] = (b[6] & 15) | 64;
    b[8] = (b[8] & 63) | 128;
    let h = format!("{:032x}", u128::from_be_bytes(b));
    Ok(format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}
impl Store {
    fn open(dir: &Path, stop: &Stop<'_>) -> Result<(Vault, Self)> {
        let vault = Vault::lock(dir, stop)?;
        let data = match vault.read()? {
            None => Self::default(),
            Some(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| anyhow::anyhow!(i18n::ui().invalid_chatgpt_credentials))?,
        };
        Ok((vault, data))
    }
    fn save(&self, vault: &Vault) -> Result<()> {
        vault.write(&Zeroizing::new(serde_json::to_vec(self)?))
    }
    fn account(&self, id: &str) -> Result<&Registration> {
        self.accounts
            .iter()
            .find(|a| a.id == id)
            .context(i18n::ui().sign_in_again_under_settings_ai)
    }
}
pub fn accounts(stop: &Stop<'_>) -> Result<Vec<Account>> {
    let dir = platform::user_data_dir().context(i18n::ui().sign_in_again_under_settings_ai)?;
    if !dir.join(platform::subscription::FILE).try_exists()? {
        return Ok(vec![]);
    }
    let (_, data) = Store::open(&dir, stop)?;
    Ok(data.accounts.iter().map(Registration::info).collect())
}
pub(super) fn session(dir: &Path, id: &str, stop: &Stop<'_>) -> Result<String> {
    let (_, data) = Store::open(dir, stop)?;
    let c = data
        .account(id)?
        .credentials
        .as_ref()
        .context(i18n::ui().sign_in_again_under_settings_ai)?;
    ensure!(c.enabled(), i18n::ui().plan_access_missing);
    Ok(c.session.clone())
}

fn decode(s: &str) -> Result<Vec<u8>> {
    B64.decode(s)
        .map_err(|_| anyhow::anyhow!(i18n::ui().chatgpt_auth_failed))
}
fn decode_json(s: &str) -> Result<Value> {
    serde_json::from_slice(&decode(s)?).map_err(|_| anyhow::anyhow!(i18n::ui().chatgpt_auth_failed))
}
fn identity(jwt: &str, keys: &Value, client: &str, nonce: &str) -> Result<(String, String)> {
    let (signed, sig) = jwt
        .rsplit_once('.')
        .context(i18n::ui().chatgpt_auth_failed)?;
    let (header, claims) = signed
        .split_once('.')
        .context(i18n::ui().chatgpt_auth_failed)?;
    let header = decode_json(header)?;
    ensure!(
        header["alg"] == "RS256" && header.get("crit").is_none(),
        i18n::ui().chatgpt_auth_failed
    );
    let kid = header["kid"]
        .as_str()
        .context(i18n::ui().chatgpt_auth_failed)?;
    let key = keys["keys"]
        .as_array()
        .context(i18n::ui().chatgpt_auth_failed)?
        .iter()
        .find(|k| {
            k["kid"] == kid
                && k["kty"] == "RSA"
                && k["alg"] == "RS256"
                && (k["use"].is_null() || k["use"] == "sig")
        })
        .context(i18n::ui().chatgpt_auth_failed)?;
    signature::RsaPublicKeyComponents {
        n: decode(key["n"].as_str().context(i18n::ui().chatgpt_auth_failed)?)?,
        e: decode(key["e"].as_str().context(i18n::ui().chatgpt_auth_failed)?)?,
    }
    .verify(
        &signature::RSA_PKCS1_2048_8192_SHA256,
        signed.as_bytes(),
        &decode(sig)?,
    )
    .map_err(|_| anyhow::anyhow!(i18n::ui().chatgpt_auth_failed))?;
    validate_claims(&decode_json(claims)?, client, nonce, now()?)
}
fn validate_claims(v: &Value, client: &str, nonce: &str, now: u64) -> Result<(String, String)> {
    let audience = &v["aud"];
    let matches = audience == client
        || audience
            .as_array()
            .is_some_and(|a| a.iter().any(|s| s == client) && (a.len() == 1 || v["azp"] == client));
    ensure!(
        v["iss"] == ISSUER
            && matches
            && (v["azp"].is_null() || v["azp"] == client)
            && v["nonce"] == nonce
            && v["exp"].as_u64().is_some_and(|s| s > now)
            && v["nbf"].as_u64().is_none_or(|s| s <= now + 60)
            && v["iat"].as_u64().is_none_or(|s| s <= now + 60),
        i18n::ui().chatgpt_auth_failed
    );
    let sub = v["sub"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context(i18n::ui().chatgpt_auth_failed)?;
    let email = v["email"]
        .as_str()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .unwrap_or("ChatGPT");
    Ok((sub.into(), email.into()))
}

pub fn login(
    existing: Option<&str>,
    open: impl FnOnce(String) -> Result<()>,
    stop: &Stop<'_>,
) -> Result<(Account, bool)> {
    let dir = platform::user_data_dir().context(i18n::ui().sign_in_again_under_settings_ai)?;
    login_in(dir, &Http::new()?, existing, open, stop)
}
fn login_in(
    dir: PathBuf,
    http: &Http,
    existing: Option<&str>,
    open: impl FnOnce(String) -> Result<()>,
    stop: &Stop<'_>,
) -> Result<(Account, bool)> {
    let (host, registration) = {
        let (vault, mut data) = Store::open(&dir, stop)?;
        if data.host.is_empty() {
            data.host = host_id()?;
            data.save(&vault)?
        }
        let prior = existing.map(|id| data.account(id)).transpose()?.map(|a| {
            (
                a.client.clone(),
                a.credentials.as_ref().map(|c| c.session.clone()),
                a.credentials.as_ref().is_some_and(|c| !c.enabled()),
            )
        });
        (data.host, prior)
    };
    let listener = browser::Listener::new()?;
    let state = random()?;
    let nonce = random()?;
    let verifier = Zeroizing::new(random()?);
    let challenge = B64.encode(digest::digest(&digest::SHA256, verifier.as_bytes()));
    let prior = registration.as_ref().map(|v| v.0.as_str());
    let mut url = Url::parse(AUTHORIZE)?;
    url.query_pairs_mut().extend_pairs([
        ("client_id", prior.unwrap_or("dynamic_agent_client")),
        ("ext_agent_host_id", &host),
        ("response_type", "code"),
        ("redirect_uri", &listener.redirect),
        ("scope", SCOPE),
        ("resource", API),
        ("state", &state),
        ("nonce", &nonce),
        ("code_challenge_method", "S256"),
        ("code_challenge", &challenge),
    ]);
    if prior.is_none() {
        url.query_pairs_mut()
            .append_pair("agent_name_hint", "GitFlux");
    }
    if registration.as_ref().is_some_and(|v| v.2) {
        url.query_pairs_mut().append_pair("prompt", "consent");
    }
    check(stop)?;
    open(url.into())?;
    let (client, code) = listener.wait(&state, prior, stop)?;
    let keys = http.json(
        http.client
            .get(http.endpoint(&format!("{ISSUER}/.well-known/jwks.json"))),
        stop,
    )?;
    let raw = http.json(
        http.client.post(http.endpoint(TOKEN)).form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &client),
            ("code", &code),
            ("code_verifier", verifier.as_str()),
            ("redirect_uri", &listener.redirect),
            ("resource", API),
        ]),
        stop,
    )?;
    let credentials = Credentials::from_response(&raw, None)?;
    let (subject, email) = identity(&credentials.identity, &keys, &client, &nonce)?;
    let (vault, mut data) = Store::open(&dir, stop)?;
    ensure!(
        data.host == host,
        i18n::ui().sign_in_again_under_settings_ai
    );
    let account = if let Some(id) = existing {
        let old = data
            .accounts
            .iter_mut()
            .find(|a| a.id == id)
            .context(i18n::ui().sign_in_again_under_settings_ai)?;
        ensure!(
            old.client == client
                && old.subject == subject
                && old.credentials.as_ref().map(|c| &c.session)
                    == registration.as_ref().and_then(|v| v.1.as_ref()),
            i18n::ui().chatgpt_auth_failed
        );
        old.email = email;
        old.credentials = Some(credentials);
        old
    } else {
        ensure!(
            !data.accounts.iter().any(|a| a.client == client),
            i18n::ui().chatgpt_account_exists
        );
        data.accounts.push(Registration {
            client,
            subject,
            email,
            id: random()?,
            credentials: Some(credentials),
            welcomed: false,
        });
        data.accounts.last_mut().unwrap()
    };
    let info = account.info();
    let welcome = info.enabled && !account.welcomed;
    account.welcomed |= welcome;
    check(stop)?;
    data.save(&vault)?;
    Ok((info, welcome))
}

fn revoked(v: &Value) -> bool {
    matches!(
        v["error"].as_str().or_else(|| v["error"]["code"].as_str()),
        Some(
            "invalid_grant"
                | "invalid_refresh_token"
                | "token_expired"
                | "refresh_token_expired"
                | "refresh_token_invalidated"
                | "refresh_token_reused"
        )
    )
}
pub(super) fn access_token(
    dir: &Path,
    id: &str,
    session: &str,
    http: &Http,
    stop: &Stop<'_>,
) -> Result<String> {
    let (vault, mut data) = Store::open(dir, stop)?;
    let entry = data
        .accounts
        .iter_mut()
        .find(|a| a.id == id)
        .context(i18n::ui().sign_in_again_under_settings_ai)?;
    let c = entry
        .credentials
        .as_ref()
        .context(i18n::ui().sign_in_again_under_settings_ai)?;
    ensure!(
        c.session == session,
        i18n::ui().sign_in_again_under_settings_ai
    );
    ensure!(c.enabled(), i18n::ui().plan_access_missing);
    let t = now()?;
    if c.expires > t + 90 || (t < c.earliest && t < c.expires) {
        return Ok(c.access.clone());
    }
    check(stop)?;
    // A refresh rotates credentials. Once dispatched, finish the bounded
    // exchange even if the caller cancels; never replay an old refresh token.
    let (status, raw) = run(&|| false, async {
        let res = http
            .client
            .post(http.endpoint(TOKEN))
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", &entry.client),
                ("refresh_token", &c.refresh),
                ("resource", API),
            ])
            .send()
            .await
            .map_err(http::network)?;
        Ok((res.status().as_u16(), http::read(res).await?))
    })?;
    if status != 200 {
        if revoked(&raw) {
            entry.credentials = None;
            data.save(&vault)?;
            bail!(i18n::ui().sign_in_again_under_settings_ai)
        }
        bail!(i18n::ui().chatgpt_renewal_failed_try_later)
    }
    let next = Credentials::from_response(&raw, Some(c))?;
    let token = next.access.clone();
    let enabled = next.enabled();
    entry.credentials = Some(next);
    data.save(&vault)?;
    ensure!(enabled, i18n::ui().plan_access_missing);
    Ok(token)
}

pub fn logout(id: &str, stop: &Stop<'_>) -> Result<bool> {
    let dir = platform::user_data_dir().context(i18n::ui().sign_in_again_under_settings_ai)?;
    logout_in(dir, Http::new().ok(), id, stop)
}
fn logout_in(dir: PathBuf, http: Option<Http>, id: &str, stop: &Stop<'_>) -> Result<bool> {
    let (vault, mut data) = Store::open(&dir, stop)?;
    let entry = data
        .accounts
        .iter_mut()
        .find(|a| a.id == id)
        .context(i18n::ui().sign_in_again_under_settings_ai)?;
    let Some(c) = entry.credentials.take() else {
        return Ok(true);
    };
    let client = entry.client.clone();
    data.save(&vault)?;
    drop(vault);
    let Some(http) = http else {
        return Ok(false);
    };
    let result = run(stop, async {
        for delay in [0, 450, 1200] {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let res = http
                .client
                .post(http.endpoint(&format!("{ISSUER}/api/accounts/oauth/revoke")))
                .timeout(Duration::from_secs(5))
                .form(&[
                    ("token", c.refresh.as_str()),
                    ("token_type_hint", "refresh_token"),
                    ("client_id", &client),
                ])
                .send()
                .await;
            if let Ok(r) = res
                && !r.status().is_server_error()
            {
                return Ok(r.status().as_u16() == 200);
            }
        }
        Ok(false)
    });
    Ok(result.unwrap_or(false))
}

#[cfg(all(windows, test))]
mod tests;

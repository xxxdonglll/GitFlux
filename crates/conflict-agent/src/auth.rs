//! Use only the selected provider's own login in a fresh, pinned tool.
//! Do not grant the sandbox access to either user's real home directory.
use super::*;
use serde::{Deserialize, Serialize};

fn local_login(kind: Kind) -> Option<PathBuf> {
    let (folder, file) = match kind {
        Kind::Codex => (".codex", "auth.json"),
        Kind::Dsh => (".dsh", ".credentials.yaml"),
    };
    let base = PathBuf::from(std::env::var_os("USERPROFILE")?).join(folder);
    if !base.is_absolute() || !local_chain(&base) || !base.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let path = base.join(file);
    let meta = path.symlink_metadata().ok()?;
    (meta.is_file() && meta.len() <= 2 * 1024 * 1024).then_some(path)
}

impl Program {
    /// Cheap invalidation for an open settings pane. Only observe the selected
    /// executable and the chosen credential source. Never read a token here.
    pub fn observed_files(&self) -> Option<ObservedFiles> {
        fn marker(p: &Path) -> Option<(u64, std::time::SystemTime)> {
            let m = p.metadata().ok()?;
            Some((m.len(), m.modified().ok()?))
        }
        let file = match (self.kind, self.kind.has_credential()) {
            (Kind::Codex, true) => Some(
                profile()
                    .ok()?
                    .join("codex")
                    .join(platform::subscription::FILE),
            ),
            (Kind::Dsh, true) => None,
            (_, false) => Some(local_login(self.kind)?),
        };
        let credential = match file {
            Some(p) => Some((marker(&p)?, p)),
            None => None,
        };
        Some(ObservedFiles {
            executable: marker(&self.path)?,
            credential,
        })
    }
    pub fn login_detected(&self) -> bool {
        self.kind.has_credential() || (self.official() && local_login(self.kind).is_some())
    }
    fn native(&self, missing: &'static str) -> Result<Zeroizing<Vec<u8>>> {
        ensure!(self.official(), missing);
        let path = local_login(self.kind).context(missing)?;
        let mut data = Zeroizing::new(Vec::new());
        fs::File::open(path)?
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut data)?;
        ensure!(data.len() <= 2 * 1024 * 1024, missing);
        Ok(data)
    }
    pub(super) fn credentials(&self, stop: &Stop<'_>) -> Result<Credentials> {
        #[cfg(test)]
        tests::trace("credential");
        check(stop)?;
        match self.kind {
            Kind::Codex => {
                let vault = Vault::lock(&profile()?.join("codex"), stop)?;
                if let Some(bytes) = vault.read()? {
                    return Ok(Credentials::Managed(vault, bytes));
                }
                let data = self.native(i18n::ui().agent_no_auth)?;
                let token = codex(&data)?;
                Ok(Credentials::Codex {
                    account: token.account_id.to_owned(),
                    token: Zeroizing::new(token.access_token.to_owned()),
                })
            }
            Kind::Dsh => {
                if let Ok(k) = std::env::var("DEEPSEEK_API_KEY")
                    && !k.is_empty()
                {
                    return Ok(Credentials::Key(ai_core::Secret::new(k)?));
                }
                let data = self.native(i18n::ui().agent_dsh_auth)?;
                Ok(Credentials::Dsh(dsh(&data)?))
            }
        }
    }
}
type FileMarker = (u64, std::time::SystemTime);
#[derive(PartialEq)]
pub struct ObservedFiles {
    executable: FileMarker,
    credential: Option<(FileMarker, PathBuf)>,
}
pub(super) enum Credentials {
    Managed(Vault, Zeroizing<Vec<u8>>),
    Codex {
        account: String,
        token: Zeroizing<String>,
    },
    Key(ai_core::Secret),
    Dsh(Zeroizing<Vec<u8>>),
}
impl Credentials {
    pub(super) fn identity(&self) -> Result<String> {
        match self {
            Self::Managed(_, bytes) => digest(codex(bytes)?.account_id.as_bytes()),
            Self::Codex { account, .. } => Ok(format!("native/{}", digest(account.as_bytes())?)),
            Self::Dsh(bytes) => Ok(format!("native/{}", digest(&bytes[..])?)),
            Self::Key(k) => digest(k.expose().as_bytes()),
        }
    }
}

#[derive(Deserialize)]
struct CodexToken<'a> {
    account_id: &'a str,
    access_token: &'a str,
}
fn codex(data: &[u8]) -> Result<CodexToken<'_>> {
    #[derive(Deserialize)]
    struct Login<'a> {
        #[serde(borrow)]
        tokens: CodexToken<'a>,
    }
    let error = i18n::ui().agent_no_auth;
    let parsed: Login = serde_json::from_slice(data).map_err(|_| anyhow!(error))?;
    ensure!(
        !parsed.tokens.account_id.is_empty() && !parsed.tokens.access_token.is_empty(),
        error
    );
    Ok(parsed.tokens)
}

// DSH credential document v1. Re-serialize the two allowlisted records,
// never the original document, environment references or other grants.
#[derive(Serialize, Deserialize)]
struct Document {
    version: u8,
    records: Records,
}
#[derive(Serialize, Deserialize)]
struct Records {
    #[serde(rename = "deepseek-account-platform/default")]
    account: Grant<Account>,
    #[serde(
        rename = "deepseek-account-platform/device",
        skip_serializing_if = "Option::is_none"
    )]
    device: Option<Grant<Device>>,
}
#[derive(Serialize, Deserialize)]
struct Grant<T> {
    kind: String,
    payload: T,
}
#[derive(Serialize, Deserialize)]
struct Account {
    version: u8,
    token: String,
    issuer: String,
}
impl Drop for Account {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.token);
    }
}
#[derive(Serialize, Deserialize)]
struct Device {
    id: String,
}
fn dsh(data: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let error = i18n::ui().agent_dsh_auth;
    let doc: Document = serde_yaml_ng::from_slice(data).map_err(|_| anyhow!(error))?;
    let account = &doc.records.account;
    ensure!(
        doc.version == 1
            && account.kind == "grant"
            && account.payload.version == 1
            && !account.payload.token.is_empty()
            && account.payload.issuer == "https://platform.deepseek.com"
            && doc
                .records
                .device
                .as_ref()
                .is_none_or(|d| d.kind == "grant" && !d.payload.id.is_empty()),
        error
    );
    Ok(Zeroizing::new(serde_json::to_vec(&doc)?))
}

#[test]
fn only_the_platform_grant_reaches_dsh() {
    let data = r#"version: 1
records:
  another/default:
    kind: grant
    payload: other-account-secret
  deepseek-account-platform/device:
    kind: grant
    payload: {id: test-device}
  deepseek-account-platform/default:
    kind: grant
    payload: {version: 1, issuer: https://platform.deepseek.com, token: synthetic, extra: other-account-secret}
refs:
  EXTRA: other-account-secret"#;
    let bytes = dsh(data.as_bytes()).unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(text.contains("synthetic") && !text.contains("other-account-secret"));
    let err = dsh(data
        .replace("platform.deepseek.com", "example.invalid")
        .as_bytes())
    .unwrap_err();
    assert!(!err.to_string().contains("synthetic"));
    assert!(dsh(b"records: [private").is_err());
}

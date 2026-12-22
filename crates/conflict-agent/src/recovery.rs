//! Rebuild the preview from the original repository, replaying exact, encrypted
//! replies through the normal validators. Never replay a Git action or command.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Serialize, Deserialize)]
struct Baseline {
    stamp: ai_core::ConflictStamp,
    program: String,
    scope: String,
    account: String,
}

#[derive(Default, Serialize, Deserialize)]
struct Record {
    // Old records have one opaque digest and cannot be checked by category.
    #[serde(default, rename = "baseline", skip_serializing_if = "String::is_empty")]
    legacy: String,
    source: Option<Baseline>,
    #[serde(default)]
    discarded: bool,
    applying: Option<(usize, bool)>,
    model: Option<String>,
    retried: bool,
    requests: Vec<String>,
    pending: Option<String>,
}
struct Journal {
    root: PathBuf,
    lock: Vault,
    data: Record,
    // In-memory binding only. A new session (including automatic reconnect)
    // must use the same credential source that passed the repository check.
    account: Option<String>,
    position: usize,
    preserve: bool,
}
impl Journal {
    fn save(&self) -> Result<()> {
        self.lock.write(&serde_json::to_vec(&self.data)?)
    }
    fn answer(&self, index: usize) -> Result<Vault> {
        Vault::lock(&self.root.join(index.to_string()), &|| false)
    }
    fn begin(&mut self, key: &str) -> Result<Option<Response>> {
        ensure!(
            self.account.is_some() && !self.data.discarded,
            i18n::ui().agent_stale
        );
        if let Some(expected) = self.data.requests.get(self.position) {
            ensure!(expected == key, i18n::ui().agent_changed_inputs);
            let bytes = self
                .answer(self.position)?
                .read()?
                .context(i18n::ui().agent_stale)?;
            let json = std::str::from_utf8(&bytes)?.to_owned();
            self.position += 1;
            return Ok(Some(Response { json, tokens: None }));
        }
        ensure!(
            self.data.pending.as_deref().is_none_or(|p| p == key),
            i18n::ui().agent_changed_inputs
        );
        self.data.pending = Some(key.into());
        self.save()?;
        Ok(None)
    }
    fn complete(&mut self, answer: &str) -> Result<()> {
        self.answer(self.position)?.write(answer.as_bytes())?;
        self.data
            .requests
            .push(self.data.pending.take().context(i18n::ui().agent_stale)?);
        self.position += 1;
        self.save()
    }
    fn clear(&self) -> Result<()> {
        // Never traverse a directory supplied by a persisted record.
        for index in 0..=self.data.requests.len().min(512) {
            let p = self.root.join(index.to_string());
            if p.try_exists()? {
                self.answer(index)?.clear()?;
                fs::remove_file(p.join(platform::subscription::LOCK))?;
                fs::remove_dir(p)?;
            }
        }
        self.lock.clear()
    }
}
impl Drop for Journal {
    fn drop(&mut self) {
        if !self.preserve {
            let _ = self.clear();
        }
    }
}
#[derive(Clone, Default)]
pub struct Recovery(Arc<Mutex<Option<Journal>>>);
impl Recovery {
    pub fn open(
        &self,
        repo: &Path,
        program: &Program,
        scope: &str,
        stamp: &ai_core::ConflictStamp,
        resume: bool,
        stop: &Stop<'_>,
    ) -> Result<()> {
        let name = digest(repo.canonicalize()?.as_os_str().as_encoded_bytes())?;
        let root = profile()?.join("previews").join(name);
        let mut guard = self.0.lock().unwrap();
        if guard.is_none() {
            let lock = Vault::lock(&root, stop)?;
            let prior = lock.read()?;
            let journal = guard.insert(Journal {
                lock,
                root: root.clone(),
                data: Record::default(),
                account: None,
                position: 0,
                preserve: false,
            });
            if let Some(bytes) = prior {
                journal.data =
                    serde_json::from_slice(&bytes).map_err(|_| anyhow!(i18n::ui().agent_stale))?;
                ensure!(journal.data.requests.len() <= 512, i18n::ui().agent_stale);
                if journal.data.discarded {
                    journal
                        .clear()
                        .with_context(|| journal.root.display().to_string())?;
                    journal.data = Record::default();
                } else if journal.data.applying.is_none() {
                    ensure!(resume, i18n::ui().agent_unfinished);
                }
            }
        }
        let j = guard.as_mut().unwrap();
        j.account = None;
        ensure!(!j.data.discarded, i18n::ui().agent_cleanup_failed);
        ensure!(j.root == root, i18n::ui().agent_stale);
        if let Some((round, done)) = j.data.applying {
            bail!(i18n::fmt!(
                agent_apply_interrupted,
                if done { round } else { round.saturating_sub(1) },
                round
            ))
        }
        ensure!(j.data.legacy.is_empty(), i18n::ui().agent_stale);
        let tool = format!("{:?}/{}", program.kind, program.fingerprint);
        let scope = digest(scope.as_bytes())?;
        if let Some(prior) = &j.data.source {
            ensure!(prior.program == tool, i18n::ui().agent_changed_tool);
            ensure!(prior.scope == scope, i18n::ui().agent_changed_scope);
            prior.stamp.verify(stamp)?;
        }
        let account = program.credentials(stop)?.identity()?;
        if let Some(prior) = &j.data.source {
            ensure!(prior.account == account, i18n::ui().agent_account_changed);
        } else {
            ensure!(
                j.data.requests.is_empty() && j.data.pending.is_none(),
                i18n::ui().agent_stale
            );
            j.data.source = Some(Baseline {
                stamp: stamp.clone(),
                program: tool,
                scope,
                account: account.clone(),
            });
        }
        j.position = 0;
        j.save()?;
        j.account = Some(account);
        Ok(())
    }
    pub(super) fn account(&self) -> Result<String> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|j| j.account.clone())
            .context(i18n::ui().agent_stale)
    }
    pub fn applying(&self, round: usize, done: bool) -> Result<()> {
        let mut guard = self.0.lock().unwrap();
        if let Some(j) = guard.as_mut() {
            j.data.applying = Some((round, done));
            j.save()?;
            j.preserve = true;
        }
        Ok(())
    }
    pub fn clear(&self) -> Result<()> {
        let mut guard = self.0.lock().unwrap();
        if let Some(j) = guard.as_mut() {
            // Keep this exact lease for a cleanup-only retry. A later process
            // must never resume a half-deleted preview after explicit discard.
            j.account = None;
            j.data.discarded = true;
            j.preserve = true;
            let _ = j.save();
            j.clear().with_context(|| j.root.display().to_string())?;
            *guard = None;
        }
        Ok(())
    }
    pub(super) fn begin(&self, req: &Request<'_>) -> Result<Option<Response>> {
        let key = digest(
            format!("{}:{}{}", req.instruction.len(), req.instruction, req.data).as_bytes(),
        )?;
        self.0
            .lock()
            .unwrap()
            .as_mut()
            .context(i18n::ui().agent_stale)?
            .begin(&key)
    }
    pub(super) fn complete(&self, result: &Response) -> Result<()> {
        self.0
            .lock()
            .unwrap()
            .as_mut()
            .context(i18n::ui().agent_stale)?
            .complete(&result.json)
    }
    pub(super) fn model(&self, name: &str) -> Result<()> {
        let mut guard = self.0.lock().unwrap();
        let j = guard.as_mut().context(i18n::ui().agent_stale)?;
        ensure!(
            j.data.model.as_deref().is_none_or(|v| v == name),
            i18n::ui().agent_stale
        );
        j.data.model = Some(name.into());
        j.save()
    }
    pub(super) fn retry(&self) -> Result<bool> {
        let mut guard = self.0.lock().unwrap();
        let j = guard.as_mut().context(i18n::ui().agent_stale)?;
        if j.data.retried {
            return Ok(false);
        }
        j.data.retried = true;
        j.save()?;
        Ok(true)
    }
}

#[cfg(all(test, windows))]
#[test]
fn encrypted_replay_requires_exact_inputs_and_limits_recovery() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let lock = Vault::lock(dir.path(), &|| false)?;
    let recovery = Recovery::default();
    *recovery.0.lock().unwrap() = Some(Journal {
        root: dir.path().to_owned(),
        lock,
        data: Record::default(),
        account: Some("test".into()),
        position: 0,
        preserve: false,
    });
    let req = |s| Request {
        instruction: "test",
        data: s,
    };
    assert!(recovery.begin(&req("file v1"))?.is_none());
    recovery.complete(&Response {
        json: "synthetic-private-answer".into(),
        tokens: None,
    })?;
    recovery.model("test-model")?;
    assert!(recovery.model("changed-model").is_err());
    assert!(recovery.retry()?);
    assert!(!recovery.retry()?);
    let mut guard = recovery.0.lock().unwrap();
    let j = guard.as_mut().unwrap();
    j.data = serde_json::from_slice(&j.lock.read()?.unwrap())?;
    j.position = 0;
    drop(guard);
    assert!(recovery.begin(&req("file v2")).is_err());
    assert_eq!(
        recovery.begin(&req("file v1"))?.unwrap().json,
        "synthetic-private-answer"
    );
    assert!(!recovery.retry()?);
    assert!(
        !fs::read(dir.path().join("0").join(platform::subscription::FILE))?
            .windows(9)
            .any(|w| w == b"synthetic")
    );
    recovery.applying(1, false)?;
    recovery.applying(1, true)?;
    recovery.applying(2, false)?;
    let saved: Record = serde_json::from_slice(
        &recovery
            .0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .lock
            .read()?
            .unwrap(),
    )?;
    assert_eq!(saved.applying, Some((2, false)));
    recovery.clear()?;
    assert!(!dir.path().join("0").exists());
    assert!(!dir.path().join(platform::subscription::FILE).exists());
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn failed_discard_is_identifiable_and_can_only_retry_cleanup() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir()?;
    let lock = Vault::lock(dir.path(), &|| false)?;
    let recovery = Recovery::default();
    *recovery.0.lock().unwrap() = Some(Journal {
        root: dir.path().to_owned(),
        lock,
        data: Record::default(),
        account: Some("test".into()),
        position: 0,
        preserve: false,
    });
    let req = Request {
        instruction: "fixed",
        data: "{}",
    };
    recovery.begin(&req)?;
    recovery.complete(&Response {
        json: "{}".into(),
        tokens: None,
    })?;
    let entry = dir.path().join("0");
    let guard = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(entry.join(platform::subscription::FILE))?;
    let error = recovery.clear().unwrap_err();
    assert!(
        error
            .to_string()
            .contains(&dir.path().display().to_string())
    );
    assert!(recovery.begin(&req).is_err() && recovery.account().is_err());
    let data = recovery
        .0
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .lock
        .read()?
        .unwrap();
    assert!(serde_json::from_slice::<Record>(&data)?.discarded);
    drop(guard);
    recovery.clear()?;
    recovery.clear()?;
    assert!(!entry.exists() && !dir.path().join(platform::subscription::FILE).exists());
    Ok(())
}

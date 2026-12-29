pub mod credentials;
pub mod limits;
mod preferences;
pub mod subscription;
use anyhow::{Context, Result, ensure};
pub use preferences::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub ai_recovery: bool,
    pub theme: ThemePreference,
    pub language: i18n::Language,
    pub ai_language: i18n::Language,
    pub ai: AiPreferences,
    pub ai_access: ai_core::RepoAccess,
    pub commit_rules: ai_core::rules::CommitRules,
    pub display: Display,
    pub projects: std::collections::BTreeMap<PathBuf, Project>,
    pub tools: Tools,
    pub tabs: Vec<PathBuf>,
    pub bookmarks: Vec<PathBuf>,
    pub views: std::collections::BTreeMap<PathBuf, HistoryView>,
    pub layout: Option<[f32; 3]>,
    pub recent: Vec<PathBuf>,
    pub git: PathBuf,
    pub last: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiService {
    DeepSeek,
    ChatGpt,
}

impl AiService {
    pub fn label(self) -> &'static str {
        match self {
            Self::DeepSeek => "DeepSeek",
            Self::ChatGpt => "ChatGPT",
        }
    }
}

/// Provider IDs only. Missing fields follow the adapter's defaults on upgrade.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiPreferences {
    /// One switch, scoped to repositories the user has explicitly trusted.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto_resolve: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub codex_direct: bool,
    /// Explicit selection only. Losing the desktop login must never change billing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub codex_use_dedicated: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dsh_use_key: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dsh_direct: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dsh_path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_trust: Option<String>,
    /// An ordering hint for automatic detection only. Never confers trust.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_last_verified: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dsh_last_verified: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dsh_trust: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description_service: Option<AiService>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict_service: Option<AiService>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chatgpt: Option<ChatPreferences>,
    // Keep the original DeepSeek keys intact for upgrades.
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ChatPreferences {
    pub active: bool,
    pub account: String,
    pub choices: std::collections::BTreeMap<String, ModelChoice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ModelChoice {
    pub model: String,
    pub effort: String,
}

impl AiPreferences {
    pub fn subscription(&self) -> Option<&ChatPreferences> {
        self.chatgpt.as_ref().filter(|p| p.active)
    }
}

#[test]
fn ai_settings_are_global_and_legacy_files_keep_their_preferences() {
    let mut prefs: Preferences =
        serde_json::from_str(r#"{"theme":"light","projects":{"example":{"trusted":true}}}"#)
            .unwrap();
    assert_eq!(prefs.ai, AiPreferences::default());
    prefs.ai = AiPreferences {
        model: Some("deepseek-v4-pro".into()),
        reasoning_effort: Some("max".into()),
        ..Default::default()
    };
    let json = serde_json::to_value(&prefs).unwrap();
    assert_eq!(
        json["ai"],
        serde_json::json!({"model":"deepseek-v4-pro","reasoning_effort":"max"})
    );
    assert!(json["projects"]["example"].get("ai").is_none());
    let restored: Preferences = serde_json::from_value(json).unwrap();
    assert_eq!(restored.ai, prefs.ai);
    assert!(restored.trusted(Path::new("example")));
    assert_eq!(restored.theme, ThemePreference::Light);
}

#[test]
fn commit_filter_migration_only_removes_identifiable_presets() {
    use ai_core::rules::{Action, CommitRules, Rule};
    assert!(CommitRules::default().rules.is_empty());
    for json in [
        "{}",
        r#"{"commit_rules":{}}"#,
        r#"{"commit_rules":{"rules":[]}}"#,
    ] {
        let prefs: Preferences = serde_json::from_str(json).unwrap();
        assert_eq!(prefs.commit_rules, CommitRules::default());
    }
    let rule = |pattern: &str, action| Rule {
        pattern: pattern.into(),
        action,
        enabled: true,
        content: false,
    };
    let mut presets = vec![
        rule("*.meta", Action::Stats),
        rule("*.prefab", Action::AutoCompact),
        rule("*.unity", Action::AutoCompact),
        rule("*.g.cs", Action::AutoCompact),
        rule("**/Generated/**", Action::AutoCompact),
    ];
    let load = |rules: Vec<Rule>| {
        let old = CommitRules {
            capacity_kb: 127,
            full_analysis: true,
            rules,
        };
        let json = serde_json::to_vec(&old).unwrap();
        let settings: CommitRules = serde_json::from_slice(&json).unwrap();
        assert!(settings.full_analysis);
        assert_eq!(settings.capacity_kb, 127);
        settings.rules
    };
    assert!(load(presets.clone()).is_empty());
    for r in &mut presets {
        r.enabled = false;
    }
    assert!(load(presets.clone()).is_empty());
    let mut custom = vec![
        rule("*.key", Action::Exclude),
        rule("*.meta", Action::Stats),
        rule("*.unity", Action::Compact),
        Rule {
            content: true,
            ..rule("private", Action::Exclude)
        },
    ];
    let saved = load([custom.clone(), presets.clone()].concat());
    assert_eq!(saved, custom);
    assert_eq!(load(saved), custom);
    presets[0] = rule("*.meta", Action::Exclude);
    presets[1] = rule("*.changed", Action::Compact);
    custom.extend_from_slice(&presets[..2]);
    assert_eq!(load(custom.clone()), custom);
    assert_eq!(load(presets), custom[4..]);
}

#[test]
fn commit_mode_does_not_widen_legacy_rules_or_reset_capacity() {
    use ai_core::rules::Action;
    let mut prefs: Preferences=serde_json::from_str(r#"{"commit_rules":{"capacity_kb":127,"rules":[{"enabled":true,"content":false,"pattern":"*.unity","action":"Compact"}]}}"#).unwrap();
    assert_eq!(prefs.ai_access, ai_core::RepoAccess::Git);
    prefs.ai_access = ai_core::RepoAccess::All;
    assert!(!prefs.commit_rules.full_analysis);
    prefs.commit_rules.full_analysis = true;
    let restored: Preferences =
        serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(restored.ai_access, ai_core::RepoAccess::All);
    assert!(restored.commit_rules.full_analysis);
    assert_eq!(restored.commit_rules.capacity_kb, 127);
    assert_eq!(restored.commit_rules.rules[0].action, Action::Compact);
}

#[test]
fn switching_providers_and_accounts_preserves_independent_model_choices() {
    let mut ai: AiPreferences =
        serde_json::from_str(r#"{"model":"deepseek-v4-pro","reasoning_effort":"high"}"#).unwrap();
    assert!(ai.subscription().is_none());
    let chat = ai.chatgpt.get_or_insert_default();
    chat.active = true;
    for (id, model, effort) in [("one", "first", "low"), ("two", "second", "medium")] {
        chat.account = id.into();
        chat.choices.insert(
            id.into(),
            ModelChoice {
                model: model.into(),
                effort: effort.into(),
            },
        );
    }
    ai.description_service = Some(AiService::DeepSeek);
    ai.conflict_service = Some(AiService::ChatGpt);
    let mut restored: AiPreferences =
        serde_json::from_slice(&serde_json::to_vec(&ai).unwrap()).unwrap();
    let selected = restored.subscription().unwrap();
    assert_eq!(restored.description_service, Some(AiService::DeepSeek));
    assert_eq!(restored.conflict_service, Some(AiService::ChatGpt));
    assert_eq!(selected.choices[&selected.account].effort, "medium");
    assert_eq!(selected.choices["one"].model, "first");
    restored.chatgpt.as_mut().unwrap().active = false;
    assert!(restored.subscription().is_none());
    assert_eq!(restored.model.as_deref(), Some("deepseek-v4-pro"));
    assert_eq!(restored.reasoning_effort.as_deref(), Some("high"));
}
#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryView {
    pub current: bool,
}

#[test]
fn legacy_history_filters_are_not_restored() {
    let view: HistoryView = serde_json::from_str(
        r#"{"current":true,"local_only":true,"first_parent":true,"topological":true}"#,
    )
    .unwrap();
    assert!(view.current);
    assert_eq!(
        serde_json::to_value(view).unwrap(),
        serde_json::json!({"current":true})
    );
}
/// Settings and update recovery data share this location, including portable copies.
pub fn user_data_dir() -> Option<PathBuf> {
    std::env::var_os("GITFLUX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("GitFlux")))
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".gitflux")))
}
fn data_file() -> Option<PathBuf> {
    user_data_dir().map(|p| p.join("settings.json"))
}
pub fn system_git() -> PathBuf {
    #[cfg(windows)]
    {
        let paths = std::env::var_os("PATH").unwrap_or_default();
        for path in std::env::split_paths(&paths).filter(|p| p.is_absolute()) {
            let file = path.join("git.exe");
            if file.is_file() {
                return file;
            }
        }
        std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
            .join(r"Git\cmd\git.exe")
    }
    #[cfg(not(windows))]
    PathBuf::from("git")
}
pub fn bundled_git() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let p = exe.parent()?.join("git/cmd/git.exe");
    p.is_file().then_some(p)
}
fn settings_write_error(error: std::io::Error) -> anyhow::Error {
    let text = i18n::ui();
    let reason = match error.kind() {
        std::io::ErrorKind::PermissionDenied => text.settings_access_denied,
        _ => text.settings_write_failed,
    };
    match error.raw_os_error() {
        Some(code) => anyhow::anyhow!(i18n::fmt!(settings_os_error, reason, code)),
        None => anyhow::Error::from(error).context(reason),
    }
}

impl Preferences {
    fn path() -> Result<PathBuf> {
        data_file().context(i18n::ui().cannot_locate_local_settings_folder)
    }
    fn read_settings(path: &Path) -> Result<serde_json::Value> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(serde_json::json!({})),
            Err(e) => return Err(e).context(i18n::ui().settings_read_failed),
        };
        let settings: serde_json::Value =
            serde_json::from_slice(&bytes).context(i18n::ui().settings_read_failed)?;
        anyhow::ensure!(settings.is_object(), i18n::ui().settings_read_failed);
        Ok(settings)
    }
    fn read_at(path: &Path) -> Result<Self> {
        Self::deserialize(&Self::read_settings(path)?).context(i18n::ui().settings_read_failed)
    }

    /// A missing field defaults off. An unreadable file is not consent to skip protection.
    pub fn saved_ai_recovery() -> Result<bool> {
        Ok(Self::read_at(&Self::path()?)?.ai_recovery)
    }
    /// An unsaved draft, changed checker, or unreadable preference file cannot grant access.
    pub fn conflict_authorized(&self, root: &Path) -> bool {
        self.ai.auto_resolve
            && self.trusted(root)
            && Self::path()
                .and_then(|p| Self::read_at(&p))
                .is_ok_and(|saved| self.same_authorization(&saved, root))
    }
    fn same_authorization(&self, saved: &Self, root: &Path) -> bool {
        saved.ai.auto_resolve
            && saved.trusted(root)
            && self.projects.get(root) == saved.projects.get(root)
            && self.ai == saved.ai
            && self.ai_access == saved.ai_access
    }
    pub fn save_ai_recovery(enabled: bool) -> Result<()> {
        Self::save_ai_recovery_at(&Self::path()?, enabled)
    }
    fn save_ai_recovery_at(path: &Path, enabled: bool) -> Result<()> {
        let mut latest = Self::read_settings(path)?;
        Self::deserialize(&latest).context(i18n::ui().settings_read_failed)?;
        latest["ai_recovery"] = enabled.into();
        Self::write_at(path, &latest)
    }
    pub fn load() -> Self {
        let mut conf = Self::path()
            .and_then(|p| Self::read_at(&p))
            .unwrap_or_default();
        if conf.display.validate().is_err() {
            conf.display = Display::default()
        }
        for r in conf.projects.values_mut() {
            if r.display.as_ref().is_some_and(|d| d.validate().is_err()) {
                r.display = None
            }
        }
        if !conf.git.is_file() {
            conf.git = bundled_git().unwrap_or_else(system_git)
        }
        conf
    }
    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        Self::read_at(&path)?;
        Self::write_at(&path, self)
    }
    /// Session/layout changes must not replace a repaired or externally updated switch.
    pub fn save_session(&mut self) -> Result<()> {
        self.save_session_at(&Self::path()?)
    }
    fn save_session_at(&mut self, path: &Path) -> Result<()> {
        let saved = Self::read_at(path)?;
        self.ai_recovery = saved.ai_recovery;
        // Service selection can change in the main window. Keep the saved
        // agent, credentials source, scope and consent together.
        self.ai = AiPreferences {
            conflict_service: self.ai.conflict_service,
            description_service: self.ai.description_service,
            ..saved.ai
        };
        self.ai_access = saved.ai_access;
        self.projects = saved.projects;
        Self::write_at(path, self)
    }
    fn write_at(p: &Path, value: &impl Serialize) -> Result<()> {
        fs::create_dir_all(p.parent().unwrap()).map_err(settings_write_error)?;
        let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
        let data = serde_json::to_vec_pretty(value)?;
        fs::write(&tmp, data).map_err(settings_write_error)?;
        fs::rename(&tmp, p)
            .inspect_err(|_| {
                let _ = fs::remove_file(&tmp);
            })
            .map_err(settings_write_error)
    }
    pub fn remember(&mut self, path: &Path) {
        if !self.tabs.iter().any(|p| p == path) {
            self.tabs.push(path.to_owned());
        }
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(limits::RECENT_REPOSITORIES);
        self.last = Some(path.to_owned());
    }
    pub fn toggle_bookmark(&mut self, path: &Path) -> bool {
        if let Some(i) = self.bookmarks.iter().position(|p| p == path) {
            self.bookmarks.remove(i);
            false
        } else {
            self.bookmarks.push(path.to_path_buf());
            true
        }
    }
    pub fn close(&mut self, path: &Path) -> Option<PathBuf> {
        let index = self.tabs.iter().position(|p| p == path)?;
        self.tabs.remove(index);
        if self.last.as_deref() != Some(path) {
            return None;
        }
        self.last = None;
        self.tabs.get(index).or_else(|| self.tabs.last()).cloned()
    }
}

#[test]
fn upgrades_preserve_repository_settings_with_missing_or_unknown_languages() {
    let legacy: Preferences = serde_json::from_str(r#"{"tabs":["repo"],"theme":"dark"}"#).unwrap();
    assert_eq!(legacy.language, i18n::Language::Chinese);
    assert_eq!(legacy.ai_language, i18n::Language::Chinese);
    let next: Preferences =
        serde_json::from_str(r#"{"tabs":["repo"],"language":"unknown","ai_language":"en"}"#)
            .unwrap();
    assert_eq!(next.tabs, legacy.tabs);
    assert_eq!(next.language, i18n::Language::Chinese);
    assert_eq!(next.ai_language, i18n::Language::English);
    let saved = serde_json::to_string(&next).unwrap();
    assert_eq!(
        serde_json::from_str::<Preferences>(&saved)
            .unwrap()
            .ai_language,
        next.ai_language
    );
}
#[test]
fn migrate_sessions_and_keep_bookmarks_separate() {
    let mut prefs: Preferences =
        serde_json::from_str(r#"{"last":"a/project","recent":["a/project"]}"#).unwrap();
    let (a, b, c) = (
        Path::new("a/project"),
        Path::new("b/project"),
        Path::new("c/project"),
    );
    prefs.remember(a);
    prefs.toggle_bookmark(b);
    prefs.remember(b);
    prefs.remember(c);
    prefs.remember(b);
    let mut prefs: Preferences =
        serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(prefs.tabs, [a, b, c]);
    assert_eq!(prefs.close(a), None);
    assert_eq!(prefs.last.as_deref(), Some(b));
    assert_eq!(prefs.close(b).as_deref(), Some(c));
    assert_eq!(prefs.bookmarks, [b]);
    assert!(!prefs.toggle_bookmark(b));
    assert_eq!(prefs.tabs, [c]);
    assert_eq!(prefs.recent, [b, c, a]);
}
pub fn terminal(path: &Path) -> Result<()> {
    ensure!(path.is_dir(), i18n::ui().directory_missing);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let dir = PathBuf::from(
            std::env::var_os("SystemRoot").context(i18n::ui().windows_system_folder_missing)?,
        );
        Command::new(dir.join("System32/cmd.exe"))
            .arg("/D")
            .creation_flags(0x10)
            .current_dir(path)
            .spawn()?;
    }
    #[cfg(not(windows))]
    Command::new("x-terminal-emulator")
        .current_dir(path)
        .spawn()?;
    Ok(())
}
pub fn reveal(path: &Path) -> Result<()> {
    // Git reports paths with forward slashes. Explorer expects native separators.
    #[cfg(windows)]
    let path = std::path::absolute(path)?;
    #[cfg(windows)]
    let exe =
        PathBuf::from(std::env::var_os("SystemRoot").context(i18n::ui().system_folder_missing)?)
            .join("explorer.exe");
    #[cfg(target_os = "macos")]
    let exe = "open";
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let exe = "xdg-open";
    Command::new(exe).arg(path).spawn()?;
    Ok(())
}
pub fn edit_file(root: &Path, relative: &str) -> Result<()> {
    let path = work_file(root, relative)?;
    let editor = if let Some(editor) = std::env::var_os("GITFLUX_EDITOR") {
        let exe = PathBuf::from(editor);
        executable(&exe)?;
        exe
    } else {
        #[cfg(windows)]
        let exe = PathBuf::from(
            std::env::var_os("SystemRoot").context(i18n::ui().windows_system_folder_missing)?,
        )
        .join("System32/notepad.exe");
        #[cfg(target_os = "macos")]
        let exe = PathBuf::from("open");
        #[cfg(not(any(target_os = "macos", windows)))]
        let exe = PathBuf::from("xdg-open");
        exe
    };
    Command::new(editor)
        .arg(path)
        .spawn()
        .context(i18n::ui().cannot_open_external_editor)?;
    Ok(())
}

#[test]
fn one_click_requires_saved_consent_and_current_repository_trust() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.json");
    fs::write(
        &path,
        br#"{"projects":{"A":{"trusted":true},"B":{},"C":{"trusted":true}}}"#,
    )?;
    let a = Path::new("A");
    let mut prefs = Preferences::read_at(&path)?;
    assert!(!prefs.same_authorization(&prefs, a));
    prefs.ai.auto_resolve = true;
    assert!(!prefs.same_authorization(&Preferences::read_at(&path)?, a));
    Preferences::write_at(&path, &prefs)?;
    let mut saved = Preferences::read_at(&path)?;
    assert!(prefs.same_authorization(&saved, a));
    assert!(prefs.same_authorization(&saved, Path::new("C")));
    assert!(!prefs.same_authorization(&saved, Path::new("B")));
    saved.projects.get_mut(a).unwrap().ai_check = "changed.exe".into();
    assert!(!prefs.same_authorization(&saved, a));
    saved.projects.get_mut(a).unwrap().trusted = false;
    saved.ai.auto_resolve = false;
    Preferences::write_at(&path, &saved)?;
    prefs.save_session_at(&path)?;
    assert!(!prefs.ai.auto_resolve && !prefs.trusted(a));
    Ok(())
}

#[test]
fn ai_recovery_preferences_are_global_opt_in_and_preserve_other_settings() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.json");
    assert!(!Preferences::read_at(&path)?.ai_recovery);
    fs::write(&path, br#"{"projects":{"A":{},"B":{}},"future":7}"#)?;
    let mut session = Preferences::read_at(&path)?;
    assert!(!session.ai_recovery);
    Preferences::save_ai_recovery_at(&path, true)?;
    assert_eq!(
        Preferences::read_settings(&path)?,
        serde_json::json!({"projects":{"A":{},"B":{}},"future":7,"ai_recovery":true})
    );
    session.remember(Path::new("A"));
    session.save_session_at(&path)?;
    assert!(session.ai_recovery);
    session.remember(Path::new("B"));
    session.save_session_at(&path)?;
    let mut draft = Preferences::read_at(&path)?;
    assert!(draft.ai_recovery);
    draft.ai_recovery = false;
    drop(draft);
    assert!(Preferences::read_at(&path)?.ai_recovery);
    Preferences::save_ai_recovery_at(&path, false)?;
    let prefs = Preferences::read_at(&path)?;
    assert!(!prefs.ai_recovery);
    assert_eq!(prefs.tabs.len(), 2);
    assert_eq!(prefs.projects.len(), 2);
    Ok(())
}

#[test]
fn broken_settings_survive_session_saves_and_failed_switch_writes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.json");
    let mut session = Preferences::default();
    for corrupt in [
        "{",
        "[]",
        r#"{"ai_recovery":null}"#,
        r#"{"ai_recovery":"false"}"#,
    ] {
        fs::write(&path, corrupt)?;
        assert!(Preferences::read_at(&path).is_err());
        assert!(session.save_session_at(&path).is_err());
        assert!(Preferences::save_ai_recovery_at(&path, false).is_err());
        assert_eq!(fs::read_to_string(&path)?, corrupt);
    }
    fs::write(&path, br#"{"ai_recovery":true}"#)?;
    fs::create_dir(path.with_extension(format!("{}.tmp", std::process::id())))?;
    assert!(Preferences::save_ai_recovery_at(&path, false).is_err());
    assert!(Preferences::read_at(&path)?.ai_recovery);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)?;
        assert!(Preferences::read_at(&path).is_err());
        assert!(session.save_session_at(&path).is_err());
        drop(lock);
        assert!(Preferences::read_at(&path)?.ai_recovery);
    }
    Ok(())
}

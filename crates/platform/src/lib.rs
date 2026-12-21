pub mod credentials;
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
    pub theme: ThemePreference,
    pub ai: AiPreferences,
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

/// Provider IDs only. Missing fields follow the adapter's defaults on upgrade.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiPreferences {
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
        chatgpt: None,
        model: Some("deepseek-v4-pro".into()),
        reasoning_effort: Some("max".into()),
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
    let mut restored: AiPreferences =
        serde_json::from_slice(&serde_json::to_vec(&ai).unwrap()).unwrap();
    let selected = restored.subscription().unwrap();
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
impl Preferences {
    pub fn load() -> Self {
        let mut conf: Self = data_file()
            .and_then(|p| fs::read(p).ok())
            .and_then(|v| serde_json::from_slice(&v).ok())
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
        let p = data_file().context("无法定位本地配置目录")?;
        fs::create_dir_all(p.parent().unwrap())?;
        let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(tmp, p)?;
        Ok(())
    }
    pub fn remember(&mut self, path: &Path) {
        if !self.tabs.iter().any(|p| p == path) {
            self.tabs.push(path.to_owned());
        }
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(30);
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
    ensure!(path.is_dir(), "目录不存在");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let dir = PathBuf::from(std::env::var_os("SystemRoot").context("找不到 Windows 系统目录")?);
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
    #[cfg(windows)]
    let exe = PathBuf::from(std::env::var_os("SystemRoot").context("找不到系统目录")?)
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
        let exe = PathBuf::from(std::env::var_os("SystemRoot").context("找不到 Windows 系统目录")?)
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
        .context("无法打开外部编辑器")?;
    Ok(())
}

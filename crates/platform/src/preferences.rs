use super::*;
use std::ffi::OsString;

/// A single application preference, independent of per-repository display settings.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Light,
    System,
    #[default]
    #[serde(other)]
    Dark,
}
impl ThemePreference {
    pub fn is_dark(self, system_dark: bool) -> bool {
        match self {
            Self::Dark => true,
            Self::Light => false,
            Self::System => system_dark,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Display {
    pub font: String,
    pub size: u8,
    pub split: bool,
    pub files: bool,
}
impl Default for Display {
    fn default() -> Self {
        Self {
            font: "Microsoft YaHei UI".into(),
            size: crate::limits::DEFAULT_FONT_SIZE,
            split: false,
            files: false,
        }
    }
}
impl Display {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (crate::limits::MIN_FONT_SIZE..=crate::limits::MAX_FONT_SIZE).contains(&self.size),
            i18n::fmt!(
                font_range,
                crate::limits::MIN_FONT_SIZE,
                crate::limits::MAX_FONT_SIZE
            )
        );
        ensure!(
            !self.font.trim().is_empty()
                && self.font.len() <= crate::limits::MAX_FONT_NAME_BYTES
                && !self.font.chars().any(char::is_control),
            i18n::ui().enter_a_valid_ui_font
        );
        Ok(())
    }
}
#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Project {
    pub display: Option<Display>,
    pub trusted: bool,
    pub ai_check: PathBuf,
    pub unity_merge: PathBuf,
    pub auto: Option<Fetch>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Fetch {
    pub remote: String,
    pub endpoint: String,
    pub minutes: u16,
}
impl Preferences {
    pub fn display_for(&self, root: Option<&Path>) -> &Display {
        root.and_then(|p| self.projects.get(p))
            .and_then(|r| r.display.as_ref())
            .unwrap_or(&self.display)
    }
    pub fn trusted(&self, root: &Path) -> bool {
        self.projects.get(root).is_some_and(|r| r.trusted)
    }
    pub fn scheduled(&self, root: &Path) -> Option<&Fetch> {
        self.projects
            .get(root)
            .filter(|r| r.trusted)?
            .auto
            .as_ref()
            .filter(|f| {
                (1..=crate::limits::MAX_FETCH_MINUTES).contains(&f.minutes)
                    && !f.remote.is_empty()
                    && !f.endpoint.is_empty()
            })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Tools {
    pub editor: PathBuf,
    pub diff: PathBuf,
    pub diff_args: String,
    pub merge: PathBuf,
    pub merge_args: String,
}
impl Default for Tools {
    fn default() -> Self {
        Self {
            editor: PathBuf::new(),
            diff: PathBuf::new(),
            merge: PathBuf::new(),
            diff_args: "{left} {right}".into(),
            merge_args: "{base} {local} {remote} {merged}".into(),
        }
    }
}
pub fn executable(p: &Path) -> Result<()> {
    ensure!(
        p.is_absolute() && p.is_file(),
        i18n::ui().select_the_full_path_to_a_trusted
    );
    #[cfg(windows)]
    ensure!(
        p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")),
        i18n::ui().choose_an_exe_file
    );
    Ok(())
}
pub fn work_file(root: &Path, relative: &str) -> Result<PathBuf> {
    use std::path::Component;
    ensure!(
        !relative.is_empty()
            && Path::new(relative)
                .components()
                .all(|x| matches!(x, Component::Normal(_))),
        i18n::ui().path_outside_working_tree
    );
    let path = root.join(relative);
    ensure!(
        path.symlink_metadata()?.is_file()
            && path.canonicalize()?.starts_with(root.canonicalize()?),
        i18n::ui().choose_a_regular_file_in_the_repository
    );
    Ok(path)
}

/// Each placeholder expands to exactly one native argument. No shell or string re-parse.
fn arguments(template: &str, files: &[(&str, &Path)]) -> Result<Vec<OsString>> {
    ensure!(
        template.len() <= 1024 && !template.chars().any(char::is_control),
        i18n::ui().invalid_tool_arguments
    );
    let mut seen = vec![false; files.len()];
    let mut args = vec![];
    for token in template.split_whitespace() {
        let mut value = OsString::new();
        if let Some(start) = token.find('{') {
            let (prefix, key) = token.split_at(start);
            ensure!(
                prefix.is_empty() || (prefix.ends_with('=') && !prefix.contains(['{', '}'])),
                i18n::ui().placeholder_position
            );
            let i = files
                .iter()
                .position(|(name, _)| *name == key)
                .context(i18n::ui().unsupported_argument_placeholder)?;
            seen[i] = true;
            value.push(prefix);
            value.push(files[i].1);
        } else {
            ensure!(
                !token.contains(['}', '"', '\'']),
                i18n::ui().tool_argument_syntax
            );
            value.push(token)
        }
        args.push(value);
    }
    ensure!(seen.iter().all(|v| *v), i18n::ui().missing_placeholders);
    Ok(args)
}
impl Tools {
    pub fn validate(&self) -> Result<()> {
        for exe in [&self.editor, &self.diff, &self.merge] {
            if !exe.as_os_str().is_empty() {
                executable(exe)?
            }
        }
        let p = Path::new("sample");
        if !self.diff.as_os_str().is_empty() {
            arguments(&self.diff_args, &[("{left}", p), ("{right}", p)])?;
        }
        if !self.merge.as_os_str().is_empty() {
            arguments(
                &self.merge_args,
                &[
                    ("{base}", p),
                    ("{local}", p),
                    ("{remote}", p),
                    ("{merged}", p),
                ],
            )?;
        }
        Ok(())
    }
    pub fn compare(&self, left: &Path, right: &Path) -> Result<()> {
        launch(
            &self.diff,
            &self.diff_args,
            &[("{left}", left), ("{right}", right)],
        )
    }
    pub fn merge(&self, base: &Path, local: &Path, remote: &Path, merged: &Path) -> Result<()> {
        launch(
            &self.merge,
            &self.merge_args,
            &[
                ("{base}", base),
                ("{local}", local),
                ("{remote}", remote),
                ("{merged}", merged),
            ],
        )
    }
    pub fn edit(&self, root: &Path, relative: &str) -> Result<()> {
        if self.editor.as_os_str().is_empty() {
            return edit_file(root, relative);
        }
        let mut child = tool_command(&self.editor)?
            .arg(work_file(root, relative)?)
            .spawn()
            .context(i18n::ui().cannot_start_external_editor)?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}
fn tool_command(exe: &Path) -> Result<Command> {
    ensure!(
        !exe.as_os_str().is_empty(),
        i18n::ui().set_a_program_in_tools_options_external
    );
    executable(exe)?;
    let mut command = Command::new(exe);
    command.current_dir(exe.parent().context(i18n::ui().invalid_program_directory)?);
    Ok(command)
}
fn launch(exe: &Path, template: &str, files: &[(&str, &Path)]) -> Result<()> {
    let status = tool_command(exe)?
        .args(arguments(template, files)?)
        .status()
        .context(i18n::ui().tool_start_failed)?;
    ensure!(status.success(), i18n::fmt!(tool_abnormal_exit, status));
    Ok(())
}
#[cfg(test)]
mod tests {
    #[test]
    fn themes_are_global_and_old_settings_default_to_dark() {
        use ThemePreference::*;
        let mut prefs: Preferences =
            serde_json::from_str(r#"{"projects":{"repo":{"display":{"font":"Test","size":15}}}}"#)
                .unwrap();
        assert_eq!(prefs.theme, Dark);
        for mode in [Light, Dark, System] {
            prefs.theme = mode;
            let saved: Preferences =
                serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
            assert_eq!(saved.theme, mode);
            assert_eq!(saved.display_for(Some(Path::new("repo"))).size, 15);
            assert_eq!(mode.is_dark(false), mode == Dark);
            assert_eq!(mode.is_dark(true), mode != Light);
        }
        let unknown: Preferences =
            serde_json::from_str(r#"{"theme":"future","bookmarks":["kept"]}"#).unwrap();
        assert_eq!(unknown.theme, Dark);
        assert_eq!(unknown.bookmarks.len(), 1);
    }

    use super::*;
    #[test]
    fn tool_parameters_keep_paths_literal() {
        let file = Path::new("目录 & 资源/合并 1.txt");
        let args = arguments(
            "--wait --output={merged} {left}",
            &[("{left}", file), ("{merged}", file)],
        )
        .unwrap();
        assert_eq!(
            args,
            [
                "--wait",
                "--output=目录 & 资源/合并 1.txt",
                "目录 & 资源/合并 1.txt"
            ]
        );
        assert!(arguments("{bad}", &[("{left}", file)]).is_err());
        assert!(arguments("--wait", &[("{left}", file)]).is_err());
    }
    #[test]
    fn old_settings_inherit_and_untrusted_repos_cannot_schedule() {
        let mut prefs: Preferences = serde_json::from_str(r#"{"recent":["old"]}"#).unwrap();
        let p = Path::new("新仓库");
        assert_eq!(prefs.display_for(Some(p)).size, 13);
        prefs.display.size = 15;
        prefs.projects.insert(
            p.into(),
            Project {
                display: Some(Display {
                    size: 12,
                    ..Default::default()
                }),
                trusted: false,
                ai_check: PathBuf::new(),
                unity_merge: PathBuf::new(),
                auto: Some(Fetch {
                    remote: "origin".into(),
                    endpoint: "example".into(),
                    minutes: 5,
                }),
            },
        );
        assert!(prefs.scheduled(p).is_none());
        assert_eq!(prefs.display_for(Some(p)).size, 12);
        assert_eq!(prefs.display_for(None).size, 15);
        let project = prefs.projects.get_mut(p).unwrap();
        project.trusted = true;
        project.display = None;
        let restored: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        assert_eq!(restored.scheduled(p).unwrap().minutes, 5);
        assert_eq!(restored.display_for(Some(p)).size, 15);
    }
}

#[cfg(windows)]
#[test]
fn windows_diff_program_receives_literal_paths_and_exit_status() {
    let tmp = tempfile::tempdir().unwrap();
    let left = tmp.path().join("旧 & 数据.txt");
    let right = tmp.path().join("新 & 数据.txt");
    std::fs::write(&left, "same").unwrap();
    std::fs::write(&right, "same").unwrap();
    let tools = Tools {
        diff: PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/fc.exe"),
        diff_args: "/B {left} {right}".into(),
        ..Default::default()
    };
    tools.validate().unwrap();
    tools.compare(&left, &right).unwrap();
    std::fs::write(&right, "different").unwrap();
    assert!(tools.compare(&left, &right).is_err());
}
